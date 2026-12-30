//! AI on Stage Push 型プロトコル（`personal_ai_stage/0.2`・Issue #160）クライアント。
//!
//! 境界原則＆Muse レビュー反映事項：
//! 1. 接続先解決を `StageConnectionTarget` として抽象化（現在は `127.0.0.1` ループバック限定検証）。
//! 2. チャット送信は既存の単一飛行排他（`mcp_server`）を通し、手動操作を優先して割り込まない。
//! 3. 単体マスコットの非表示は `board_upload_avatar` 成功後（または `avatar_needed == false` 確認後）に行い、
//!    送信失敗で両方消える事故を防ぐ。
//! 4. 切断・`SESSION_NOT_FOUND` 連続検知・退出操作時は確実に単体マスコット表示へ復帰する。

use crate::{mcp_server, provider, stage_bridge};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub const PUSH_STAGE_PROTOCOL_VERSION: &str = "0.2";
const HEARTBEAT_INTERVAL_APPROVED_SECS: u64 = 10;
const HEARTBEAT_INTERVAL_PENDING_MS: u64 = 500;
const APPROVAL_WAIT_TIMEOUT_SECS: u64 = 60;
const APPROVAL_LEASE_RENEW_INTERVAL_SECS: u64 = 10;
const WAIT_FOR_TURN_SECS: u64 = 35;
const MAX_PUSH_AUDIO_TOTAL_BYTES: usize = 9 * 1024 * 1024; // AI on Stage 上限 10MiB に対して余裕を持たせる
const MAX_PUSH_AUDIO_TOTAL_MS: u64 = 58_000; // 上限 60s に対して余裕を持たせる

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageConnectionTarget {
    pub endpoint_url: String,
    pub auth_token: String,
    pub host: String,
    pub port: u16,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StagePushStatus {
    pub running: bool,
    pub phase: String, // "idle" | "joining" | "awaiting_approval" | "participating" | "error"
    pub participant_id: Option<String>,
    pub session_id: Option<String>,
    pub last_message: Option<String>,
}

struct ActivePushHandle {
    cancel: Arc<AtomicBool>,
    status: StagePushStatus,
    target: Option<StageConnectionTarget>,
}

impl Default for ActivePushHandle {
    fn default() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            status: StagePushStatus {
                running: false,
                phase: "idle".to_string(),
                participant_id: None,
                session_id: None,
                last_message: None,
            },
            target: None,
        }
    }
}

fn push_state_mutex() -> &'static Mutex<ActivePushHandle> {
    static STATE: OnceLock<Mutex<ActivePushHandle>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ActivePushHandle::default()))
}

pub fn get_push_status() -> StagePushStatus {
    push_state_mutex()
        .lock()
        .map(|g| g.status.clone())
        .unwrap_or_default()
}

pub fn is_push_running() -> bool {
    push_state_mutex()
        .lock()
        .map(|g| g.status.running)
        .unwrap_or(false)
}

fn update_status(app: &AppHandle, f: impl FnOnce(&mut StagePushStatus)) {
    let snap = if let Ok(mut g) = push_state_mutex().lock() {
        f(&mut g.status);
        Some(g.status.clone())
    } else {
        None
    };
    if let Some(s) = snap {
        let _ = app.emit("stage:push_status", &s);
    }
}

/// ローカル AI on Stage の `mcp_server.json` パスを返す。
pub fn default_stage_mcp_info_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var("LOCALAPPDATA")
            .ok()
            .map(|d| PathBuf::from(d).join("AIonStage").join("mcp_server.json"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var("HOME")
            .ok()
            .map(|d| PathBuf::from(d).join(".aionstage").join("mcp_server.json"))
    }
}

/// ループバック限定（`http://127.0.0.1:<port>/mcp`）の URL を検証・分解する（SSRF 防止）。
pub fn parse_loopback_mcp_endpoint(url: &str) -> Result<(String, u16, String), String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("http://127.0.0.1:")
        .ok_or_else(|| "endpoint_url は http://127.0.0.1:<port>/... のみ許可されます".to_string())?;
    let (port_s, path_part) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/mcp"),
    };
    let port: u16 = port_s
        .parse()
        .map_err(|_| format!("endpoint_url のポート番号が不正です: {}", port_s))?;
    if port == 0 {
        return Err("ポート 0 は使用できません".to_string());
    }
    if !path_part.starts_with('/') || path_part.contains('\r') || path_part.contains('\n') {
        return Err("endpoint_url のパスが不正です".to_string());
    }
    Ok(("127.0.0.1".to_string(), port, path_part.to_string()))
}

/// `%LOCALAPPDATA%\AIonStage\mcp_server.json` から接続先を読み取る（将来のホスティング版差し替え口）。
pub fn discover_local_stage_target() -> Result<StageConnectionTarget, String> {
    let path = default_stage_mcp_info_path()
        .ok_or_else(|| "AI on Stage の接続情報パスを解決できませんでした".to_string())?;
    let raw = std::fs::read_to_string(&path).map_err(|_| {
        "AI on Stage が起動していないか、mcp_server.json が見つかりません".to_string()
    })?;
    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("mcp_server.json 解析失敗: {}", e))?;
    let endpoint_url = val
        .get("endpoint_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "mcp_server.json に endpoint_url がありません".to_string())?
        .trim()
        .to_string();
    let auth_token = val
        .get("auth_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "mcp_server.json に auth_token がありません".to_string())?
        .trim()
        .to_string();
    if auth_token.is_empty() {
        return Err("mcp_server.json の auth_token が空です".to_string());
    }
    let (host, port, path_str) = parse_loopback_mcp_endpoint(&endpoint_url)?;
    Ok(StageConnectionTarget {
        endpoint_url,
        auth_token,
        host,
        port,
        path: path_str,
    })
}

/// AI on Stage の `mcp_server.json` が存在し、Push 接続先として利用可能か判定する。
pub fn is_local_stage_available() -> bool {
    discover_local_stage_target().is_ok()
}

/// HTTP/1.1 レスポンス本体（Content-Length / chunked / SSE）から JSON-RPC 結果を取り出す。
pub fn parse_http_jsonrpc_response(raw: &[u8]) -> Result<(u16, Value), String> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "HTTP レスポンスヘッダが不正です".to_string())?;
    let head_str = std::str::from_utf8(&raw[..sep])
        .map_err(|_| "HTTP ヘッダが UTF-8 ではありません".to_string())?;
    let mut lines = head_str.lines();
    let status_line = lines.next().unwrap_or("");
    let status_code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let is_chunked = lines.any(|l| {
        let low = l.to_ascii_lowercase();
        low.starts_with("transfer-encoding:") && low.contains("chunked")
    });

    let body_raw = &raw[sep + 4..];
    let body_bytes = if is_chunked {
        decode_http_chunked(body_raw)?
    } else {
        body_raw.to_vec()
    };
    let body_str = String::from_utf8_lossy(&body_bytes);
    let trimmed = body_str.trim();

    // SSE (`data: {...}`) 形式にも対応
    if let Some(json_line) = trimmed
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("data:").map(|s| s.trim()))
    {
        if !json_line.is_empty() {
            let v: Value = serde_json::from_str(json_line)
                .map_err(|e| format!("SSE JSON 解析失敗: {}", e))?;
            return Ok((status_code, v));
        }
    }

    let v: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("JSON 解析失敗: {} (status={})", e, status_code))?;
    Ok((status_code, v))
}

fn decode_http_chunked(mut src: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(pos) = src.windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_line = std::str::from_utf8(&src[..pos])
            .map_err(|_| "chunked サイズ行が不正です".to_string())?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let sz = usize::from_str_radix(size_line, 16)
            .map_err(|_| format!("chunked サイズ解析失敗: {}", size_line))?;
        src = &src[pos + 2..];
        if sz == 0 {
            break;
        }
        if src.len() < sz {
            return Err("chunked データが途中で切れています".to_string());
        }
        out.extend_from_slice(&src[..sz]);
        src = &src[sz..];
        if src.starts_with(b"\r\n") {
            src = &src[2..];
        }
    }
    Ok(out)
}

async fn call_stage_mcp_tool(
    target: &StageConnectionTarget,
    tool_name: &str,
    arguments: Value,
    timeout_secs: u64,
) -> Result<Value, String> {
    let body_json = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": tool_name,
            "arguments": arguments
        }
    }))
    .map_err(|e| format!("JSON シリアライズ失敗: {}", e))?;

    let req_head = format!(
        "POST {} HTTP/1.1\r\nHost: {}:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json; charset=utf-8\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        target.path, target.host, target.port, target.auth_token, body_json.len()
    );

    let addr = format!("{}:{}", target.host, target.port);
    let fut = async {
        let mut stream = TcpStream::connect(&addr)
            .await
            .map_err(|e| format!("AI on Stage への接続失敗 ({}): {}", addr, e))?;
        stream
            .write_all(req_head.as_bytes())
            .await
            .map_err(|e| format!("送信失敗: {}", e))?;
        stream
            .write_all(&body_json)
            .await
            .map_err(|e| format!("本文送信失敗: {}", e))?;
        let mut resp_buf = Vec::new();
        stream
            .read_to_end(&mut resp_buf)
            .await
            .map_err(|e| format!("応答読込失敗: {}", e))?;
        Ok::<Vec<u8>, String>(resp_buf)
    };

    let raw = tokio::time::timeout(Duration::from_secs(timeout_secs), fut)
        .await
        .map_err(|_| format!("{} がタイムアウトしました（{}秒）", tool_name, timeout_secs))??;
    let (status, v) = parse_http_jsonrpc_response(&raw)?;
    if status >= 400 {
        return Err(format!("HTTP {} エラー ({})", status, tool_name));
    }
    if let Some(err_obj) = v.get("error") {
        let msg = err_obj
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("JSON-RPC error");
        return Err(msg.to_string());
    }
    let result = v
        .get("result")
        .ok_or_else(|| "JSON-RPC result がありません".to_string())?;
    if result.get("isError").and_then(|b| b.as_bool()) == Some(true) {
        let code = result
            .get("structuredContent")
            .and_then(|sc| sc.get("code"))
            .and_then(|c| c.as_str())
            .unwrap_or("TOOL_ERROR");
        let msg = result
            .get("structuredContent")
            .and_then(|sc| sc.get("message"))
            .and_then(|m| m.as_str())
            .or_else(|| {
                result
                    .get("content")
                    .and_then(|c| c.get(0))
                    .and_then(|i| i.get("text"))
                    .and_then(|t| t.as_str())
            })
            .unwrap_or("unknown tool error");
        return Err(format!("{}: {}", code, msg));
    }
    Ok(result
        .get("structuredContent")
        .cloned()
        .unwrap_or_else(|| result.clone()))
}

/// 発言本文から感情タグ付きセグメント（`(emotion, text)`）を抽出する。
pub fn split_reply_emotion_segments(raw_body: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut cur_emotion = "neutral".to_string();
    let mut cur_text = String::new();
    let bytes = raw_body.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(rel_end) = raw_body[i + 1..].find(']') {
                let candidate = &raw_body[i + 1..i + 1 + rel_end];
                let norm = stage_bridge::normalize_stage_emotion(candidate);
                let is_known = matches!(
                    candidate.trim().to_ascii_lowercase().as_str(),
                    "neutral"
                        | "happy"
                        | "joy"
                        | "laugh"
                        | "cheerful"
                        | "excited"
                        | "gentle"
                        | "warm"
                        | "calm"
                        | "kind"
                        | "surprised"
                        | "shock"
                        | "amazed"
                        | "sad"
                        | "cry"
                        | "down"
                        | "serious"
                        | "angry"
                        | "warning"
                        | "alert"
                        | "thinking"
                        | "tense"
                );
                if is_known {
                    let trimmed = cur_text.trim();
                    if !trimmed.is_empty() {
                        out.push((cur_emotion.clone(), trimmed.to_string()));
                    }
                    cur_text.clear();
                    cur_emotion = norm.to_string();
                    i += rel_end + 2;
                    continue;
                }
            }
        }
        let ch = raw_body[i..].chars().next().unwrap();
        cur_text.push(ch);
        i += ch.len_utf8();
    }

    let trimmed = cur_text.trim();
    if !trimmed.is_empty() {
        out.push((cur_emotion, trimmed.to_string()));
    }
    out
}

/// Push 型マスコット返答のルーティング結果（合図行を除去した本文＋`action` / `next_speaker`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPushTurnReply {
    pub clean_body: String,
    pub action: Option<String>,
    pub next_speaker: Option<String>,
}

/// 音声合成用に、行頭単独行の `[選択肢]`（または `【選択肢】`）ブロック以降のみを除外する。
/// 本文途中の引用（例: 「画面の[選択肢]を見て」）は削らず、本文中の自然な改行は維持する。
pub fn strip_trailing_choice_block_for_speech(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut kept: Vec<&str> = Vec::new();
    for line in normalized.split('\n') {
        let trimmed = line.trim();
        if trimmed == "[選択肢]" || trimmed == "【選択肢】" {
            break;
        }
        kept.push(line);
    }
    kept.join("\n").trim().to_string()
}

/// 単独行が `<相手名>に返信して` に完全一致するかを厳密検証し、一意に解決できる参加者 ID を返す。
/// - `Some(Ok(pid))`: 一意に一致
/// - `Some(Err(()))`: `〜に返信して` 形式だが候補に一致しない／同名衝突で曖昧
/// - `None`: 合図行ではない通常の本文行
fn match_exact_reply_cue_line(
    line: &str,
    available_targets: &[(String, String)],
) -> Option<Result<String, ()>> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let Some(target_name) = trimmed.strip_suffix("に返信して") else {
        return None;
    };
    if target_name.is_empty() {
        return Some(Err(()));
    }
    let matches: Vec<&str> = available_targets
        .iter()
        .filter(|(_, name)| !name.is_empty() && name == target_name)
        .map(|(pid, _)| pid.as_str())
        .collect();
    if matches.len() == 1 {
        Some(Ok(matches[0].to_string()))
    } else {
        Some(Err(()))
    }
}

/// 先頭行（または末尾単独行）の `<相手名>に返信して` 合図を厳密パースして本文から除去し、
/// 司会・一般参加者の `action` / `next_speaker` を決定する。
pub fn parse_push_turn_reply(
    reply_text: &str,
    is_moderator: bool,
    available_targets: &[(String, String)], // (participant_id, display_name)
) -> ParsedPushTurnReply {
    let normalized = reply_text.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed_all = normalized.trim();
    let lines: Vec<&str> = trimmed_all.split('\n').collect();

    // 1. 先頭行の単独合図を最優先で検査（本文が残る場合のみ採用）
    if lines.len() >= 2 {
        if let Some(cue_res) = match_exact_reply_cue_line(lines[0], available_targets) {
            let rest = lines[1..].join("\n").trim().to_string();
            if !rest.is_empty() {
                return match cue_res {
                    Ok(pid) => ParsedPushTurnReply {
                        clean_body: rest,
                        action: Some("continue".to_string()),
                        next_speaker: Some(pid),
                    },
                    Err(()) => {
                        // 曖昧／未解決の合図：閉会扱いにせず安全側へ（非司会は司会へ返却、司会は AI on Stage の fail-closed 判定へ委任）
                        if is_moderator {
                            ParsedPushTurnReply {
                                clean_body: trimmed_all.to_string(),
                                action: None,
                                next_speaker: None,
                            }
                        } else {
                            ParsedPushTurnReply {
                                clean_body: rest,
                                action: Some("continue".to_string()),
                                next_speaker: None,
                            }
                        }
                    }
                };
            }
        }
    }

    // 2. 末尾行の単独合図も検査（AI が末尾に「〇〇に返信して」を単独行で付けたケース）
    if lines.len() >= 2 {
        if let Some(cue_res) = match_exact_reply_cue_line(lines[lines.len() - 1], available_targets)
        {
            let rest = lines[..lines.len() - 1].join("\n").trim().to_string();
            if !rest.is_empty() {
                return match cue_res {
                    Ok(pid) => ParsedPushTurnReply {
                        clean_body: rest,
                        action: Some("continue".to_string()),
                        next_speaker: Some(pid),
                    },
                    Err(()) => {
                        if is_moderator {
                            ParsedPushTurnReply {
                                clean_body: trimmed_all.to_string(),
                                action: None,
                                next_speaker: None,
                            }
                        } else {
                            ParsedPushTurnReply {
                                clean_body: rest,
                                action: Some("continue".to_string()),
                                next_speaker: None,
                            }
                        }
                    }
                };
            }
        }
    }

    // 3. 単独合図行なし：司会なら正常閉会（action="close"）、一般参加者なら司会へ自動返却
    if is_moderator {
        ParsedPushTurnReply {
            clean_body: trimmed_all.to_string(),
            action: Some("close".to_string()),
            next_speaker: None,
        }
    } else {
        ParsedPushTurnReply {
            clean_body: trimmed_all.to_string(),
            action: Some("continue".to_string()),
            next_speaker: None,
        }
    }
}

/// 同一 `turn_id` に対する自動再送・高速リトライ暴走を防ぐ単一試行トラッカー（上限超過時は古い順に破棄）。
struct AttemptedTurnTracker {
    order: std::collections::VecDeque<String>,
    set: std::collections::HashSet<String>,
    capacity: usize,
}

impl AttemptedTurnTracker {
    fn new(capacity: usize) -> Self {
        Self {
            order: std::collections::VecDeque::with_capacity(capacity.min(256)),
            set: std::collections::HashSet::with_capacity(capacity.min(256)),
            capacity: capacity.max(1),
        }
    }

    /// 未試行の `turn_id` であれば記録して `true` を返す。既試行なら `false`（自動再送禁止）。
    fn try_mark(&mut self, turn_id: &str) -> bool {
        if self.set.contains(turn_id) {
            return false;
        }
        if self.order.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            }
        }
        let owned = turn_id.to_string();
        self.order.push_back(owned.clone());
        self.set.insert(owned);
        true
    }
}

/// Push 型プロトコルでの舞台参加を開始する（非同期バックグラウンドループを起動）。
pub async fn start_push_participation(app: AppHandle) -> Result<String, String> {
    start_push_participation_with_source(app, "tray_menu").await
}

/// 参加経路（`"drag_and_drop"` / `"tray_menu"`）を指定して Push 型舞台参加を開始する。
/// D&D 経路ではドロップ確定直後に楽観的に単体マスコットを非表示（吸い込み）にし、
/// 失敗・拒否・タイムアウト時は `board_leave`（ベストエフォート）＋単体マスコット即時復帰を保証する。
pub async fn start_push_participation_with_source(
    app: AppHandle,
    join_source: &str,
) -> Result<String, String> {
    if is_push_running() {
        return Ok("すでに AI on Stage へ Push 参加中です".to_string());
    }
    let target = discover_local_stage_target()?;
    // PNG 合成を行わない軽量メタ情報取得（1ms 以内）で、D&D 直後の非表示＆参加申請を即座に行う
    let meta = stage_bridge::collect_stage_push_metadata(&app);
    let spec = provider::current_provider();
    let display_name = if meta.display_name.trim().is_empty() {
        spec.display_name.to_string()
    } else {
        meta.display_name.clone()
    };
    let is_drag_and_drop = join_source == "drag_and_drop";

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut g = push_state_mutex()
            .lock()
            .map_err(|_| "push state lock poisoned".to_string())?;
        g.cancel = Arc::clone(&cancel);
        g.target = Some(target.clone());
        g.status = StagePushStatus {
            running: true,
            phase: "joining".to_string(),
            participant_id: None,
            session_id: None,
            last_message: Some("AI on Stage へ参加申請中…".to_string()),
        };
    }
    let _ = app.emit("stage:push_status", get_push_status());

    // D&D 時は離した瞬間に単体マスコットを舞台へ吸い込む（失敗時は必ず即時ロールバック）
    let mut initial_mascot_hidden = false;
    let mut initial_lease_id: Option<String> = None;
    if is_drag_and_drop {
        if let Ok(res) = stage_bridge::handle_stage_participation_action(
            &app,
            "enter",
            None,
            Some(60),
            Some("AI on Stage (Push D&D)"),
        ) {
            initial_mascot_hidden = res.mascot_hidden;
            initial_lease_id = res.lease_id;
        }
    }

    let join_cap = if is_drag_and_drop {
        "drag_and_drop_join"
    } else {
        "tray_menu_join"
    };

    // 1. board_join（軽量プレビュー 1 枚 close.png と avatar_revision を同梱し、承認直後から本物の立ち絵＋竜巻演出を可能にする）
    let preview_avatar_b64 = stage_bridge::collect_stage_preview_avatar_base64(&app);
    let mut join_args = json!({
        "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
        "display_name": display_name,
        "client_kind": "mascot",
        "owner_label": spec.display_name,
        "voice_hint": meta.voice_hint,
        "avatar_revision": meta.avatar_revision,
        "manifest": {
            "accent_color": meta.accent_color,
            "voice_engine": "pushed_audio",
            "voice_id": meta.voice_hint,
            "capabilities": ["push_v0_2", join_cap],
        }
    });
    if let Some(preview_b64) = preview_avatar_b64 {
        join_args["avatar_base64"] = json!(preview_b64);
    }
    let join_res = call_stage_mcp_tool(&target, "board_join", join_args, 10).await;

    let join_sc = match join_res {
        Ok(sc) => sc,
        Err(e) => {
            crate::append_recovery_log(
                &app,
                "stage_push",
                &format!("board_join failed (source={}): {}", join_source, e),
            );
            update_status(&app, |s| {
                s.running = false;
                s.phase = "error".to_string();
                s.last_message = Some(e.clone());
            });
            if initial_mascot_hidden {
                stage_bridge::force_exit_stage_participation(&app, "push_join_failed");
            }
            return Err(e);
        }
    };

    let session_id = join_sc
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let participant_id = join_sc
        .get("participant_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let avatar_needed = join_sc
        .get("avatar_needed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if session_id.is_empty() || participant_id.is_empty() {
        update_status(&app, |s| {
            s.running = false;
            s.phase = "error".to_string();
            s.last_message = Some("board_join 応答に session_id がありません".to_string());
        });
        if initial_mascot_hidden {
            stage_bridge::force_exit_stage_participation(&app, "push_join_invalid_response");
        }
        return Err("board_join 応答に session_id がありません".to_string());
    }

    crate::append_recovery_log(
        &app,
        "stage_push",
        &format!(
            "board_join ok: source={}, participant_id={}, avatar_needed={}, hidden={}",
            join_source, participant_id, avatar_needed, initial_mascot_hidden
        ),
    );
    update_status(&app, |s| {
        s.phase = "awaiting_approval".to_string();
        s.participant_id = Some(participant_id.clone());
        s.session_id = Some(session_id.clone());
        s.last_message = Some("AI on Stage 側で参加承認（投稿・リレー許可）を待っています…".to_string());
    });

    // 2. バックグラウンドで「承認待ち → 立ち絵送信 → ターン待機＆WAV付き返信」を実行
    let app_bg = app.clone();
    let target_bg = target.clone();
    let cancel_bg = Arc::clone(&cancel);
    let sid_bg = session_id.clone();
    let pid_bg = participant_id.clone();
    tauri::async_runtime::spawn(async move {
        run_push_session_loop(
            app_bg,
            target_bg,
            cancel_bg,
            sid_bg,
            pid_bg,
            meta,
            avatar_needed,
            initial_mascot_hidden,
            initial_lease_id,
        )
        .await;
    });

    Ok(format!(
        "「{}」が AI on Stage へ Push 参加申請しました（AI on Stage 側で承認すると舞台に登場します）",
        display_name
    ))
}

/// Push 参加を明示終了し、`board_leave` 送信＆単体マスコット復帰を行う。
pub async fn stop_push_participation(app: &AppHandle, reason: &str) {
    let (cancel, target_opt, sid_opt) = if let Ok(mut g) = push_state_mutex().lock() {
        g.cancel.store(true, Ordering::SeqCst);
        let t = g.target.clone();
        let sid = g.status.session_id.clone();
        g.status.running = false;
        g.status.phase = "idle".to_string();
        g.status.last_message = Some(format!("舞台から退出しました ({})", reason));
        (Arc::clone(&g.cancel), t, sid)
    } else {
        return;
    };
    cancel.store(true, Ordering::SeqCst);

    if let (Some(target), Some(sid)) = (target_opt, sid_opt) {
        let _ = call_stage_mcp_tool(
            &target,
            "board_leave",
            json!({
                "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                "session_id": sid,
                "reason": reason
            }),
            3,
        )
        .await;
    }

    stage_bridge::force_exit_stage_participation(app, reason);
    let _ = app.emit("stage:push_status", get_push_status());
}

async fn run_push_session_loop(
    app: AppHandle,
    target: StageConnectionTarget,
    cancel: Arc<AtomicBool>,
    session_id: String,
    participant_id: String,
    meta: stage_bridge::StagePushMetadata,
    mut avatar_needed: bool,
    initial_mascot_hidden: bool,
    initial_lease_id: Option<String>,
) {
    let mut approved = false;
    let mut mascot_hidden = initial_mascot_hidden;
    let mut active_lease_id: Option<String> = initial_lease_id;
    let mut consecutive_errors: u32 = 0;

    // フェーズ A: 人間承認待ち（0.5 秒間隔で heartbeat、最大 60 秒でタイムアウト確定）
    // D&D で楽観的非表示中の場合は 10 秒ごとにリース延長し、承認待ち中の意図しない二重表示を防ぐ。
    let approval_started = std::time::Instant::now();
    let mut last_lease_renew = std::time::Instant::now();
    let mut rejected_or_timeout_reason = "approval_ended_or_disconnected";
    while !cancel.load(Ordering::SeqCst) && !approved {
        if approval_started.elapsed() >= Duration::from_secs(APPROVAL_WAIT_TIMEOUT_SECS) {
            rejected_or_timeout_reason = "approval_timeout";
            break;
        }
        if mascot_hidden
            && last_lease_renew.elapsed() >= Duration::from_secs(APPROVAL_LEASE_RENEW_INTERVAL_SECS)
        {
            if let Some(ref lid) = active_lease_id {
                let _ = stage_bridge::handle_stage_participation_action(
                    &app,
                    "renew",
                    Some(lid.as_str()),
                    Some(60),
                    Some("AI on Stage (Push D&D)"),
                );
            }
            last_lease_renew = std::time::Instant::now();
        }
        match call_stage_mcp_tool(
            &target,
            "board_heartbeat",
            json!({
                "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                "session_id": session_id,
                "state": "online"
            }),
            8,
        )
        .await
        {
            Ok(hb) => {
                consecutive_errors = 0;
                let can_post = hb
                    .get("permissions")
                    .and_then(|p| p.get("can_post"))
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                let can_relay = hb
                    .get("permissions")
                    .and_then(|p| p.get("can_relay"))
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                if can_post || can_relay {
                    approved = true;
                    break;
                }
            }
            Err(e) => {
                consecutive_errors += 1;
                if e.contains("SESSION_NOT_FOUND") {
                    rejected_or_timeout_reason = "approval_rejected";
                    break;
                }
                if consecutive_errors >= 3 {
                    rejected_or_timeout_reason = "approval_disconnected";
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(HEARTBEAT_INTERVAL_PENDING_MS)).await;
    }

    if cancel.load(Ordering::SeqCst) || !approved {
        // ベストエフォートで board_leave を送信（失敗時は舞台側のプレゼンス TTL 失効に委ね、単体復帰は即時実施）
        if rejected_or_timeout_reason != "approval_rejected" {
            let _ = call_stage_mcp_tool(
                &target,
                "board_leave",
                json!({
                    "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                    "session_id": session_id,
                    "reason": rejected_or_timeout_reason
                }),
                2,
            )
            .await;
        }
        finalize_push_exit(&app, mascot_hidden, rejected_or_timeout_reason);
        return;
    }

    // フェーズ B: 承認後、未キャッシュならバックグラウンドスレッドで立ち絵を合成し board_upload_avatar を送信
    if avatar_needed && meta.has_avatar_files {
        let app_for_sprites = app.clone();
        let rev_for_sprites = meta.avatar_revision.clone();
        let sprites = tokio::task::spawn_blocking(move || {
            stage_bridge::collect_stage_avatar_sprites_cached(&app_for_sprites, &rev_for_sprites)
        })
        .await
        .unwrap_or_default();
        if !sprites.is_empty() {
            let up_res = call_stage_mcp_tool(
                &target,
                "board_upload_avatar",
                json!({
                    "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                    "session_id": session_id,
                    "revision": meta.avatar_revision,
                    "sprites": sprites,
                }),
                35,
            )
            .await;
            match up_res {
                Ok(_) => {
                    crate::append_recovery_log(
                        &app,
                        "stage_push",
                        &format!(
                            "board_upload_avatar ok: participant_id={}, sprites={}",
                            participant_id,
                            sprites.len()
                        ),
                    );
                    avatar_needed = false;
                }
                Err(e) => {
                    crate::append_recovery_log(
                        &app,
                        "stage_push",
                        &format!(
                            "board_upload_avatar failed: participant_id={}, err={}",
                            participant_id, e
                        ),
                    );
                    // 立ち絵送信失敗時はベストエフォートで board_leave を送信し、単体マスコットは必ず即時復帰する
                    // （board_leave 失敗時は舞台側のプレゼンス TTL 失効に委ねる）
                    let _ = call_stage_mcp_tool(
                        &target,
                        "board_leave",
                        json!({
                            "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                            "session_id": session_id,
                            "reason": "avatar_upload_failed"
                        }),
                        2,
                    )
                    .await;
                    update_status(&app, |s| {
                        s.last_message = Some(format!("立ち絵送信に失敗しました: {}", e));
                    });
                    finalize_push_exit(&app, mascot_hidden, "avatar_upload_failed");
                    return;
                }
            }
        } else {
            avatar_needed = false;
        }
    }

    // 立ち絵確認・送信完了後：未非表示（トレイ参加）なら非表示へ移行し、D&D で既に非表示ならリースを 120 秒へ延長
    if !avatar_needed {
        if !mascot_hidden {
            if let Ok(res) = stage_bridge::handle_stage_participation_action(
                &app,
                "enter",
                None,
                Some(120),
                Some("AI on Stage (Push)"),
            ) {
                mascot_hidden = res.mascot_hidden;
                active_lease_id = res.lease_id;
            }
        } else if let Some(ref lid) = active_lease_id {
            let _ = stage_bridge::handle_stage_participation_action(
                &app,
                "renew",
                Some(lid.as_str()),
                Some(120),
                Some("AI on Stage (Push)"),
            );
        }
    }

    update_status(&app, |s| {
        s.phase = "participating".to_string();
        s.last_message = Some("AI on Stage へ参加中（Push 型・ターン待機中）".to_string());
    });

    // フェーズ C: ハートビート維持タスクを起動（10 秒間隔＋単体非表示リース延長）
    let hb_cancel = Arc::clone(&cancel);
    let hb_target = target.clone();
    let hb_sid = session_id.clone();
    let hb_app = app.clone();
    let hb_lease = active_lease_id.clone();
    let hb_task = tauri::async_runtime::spawn(async move {
        let mut errs = 0u32;
        while !hb_cancel.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_secs(HEARTBEAT_INTERVAL_APPROVED_SECS)).await;
            if hb_cancel.load(Ordering::SeqCst) {
                break;
            }
            if let Some(ref lid) = hb_lease {
                let _ = stage_bridge::handle_stage_participation_action(
                    &hb_app,
                    "renew",
                    Some(lid.as_str()),
                    Some(120),
                    Some("AI on Stage (Push)"),
                );
            }
            match call_stage_mcp_tool(
                &hb_target,
                "board_heartbeat",
                json!({
                    "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                    "session_id": hb_sid,
                    "state": "online"
                }),
                8,
            )
            .await
            {
                Ok(_) => errs = 0,
                Err(e) => {
                    errs += 1;
                    if e.contains("SESSION_NOT_FOUND") || errs >= 3 {
                        hb_cancel.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        }
    });

    // フェーズ D: メインのターン待機＆返答＋WAV 送信ループ
    consecutive_errors = 0;
    let mut attempted_turns = AttemptedTurnTracker::new(256);
    while !cancel.load(Ordering::SeqCst) {
        match call_stage_mcp_tool(
            &target,
            "board_wait_for_turn",
            json!({
                "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                "session_id": session_id,
                "wait_seconds": WAIT_FOR_TURN_SECS
            }),
            WAIT_FOR_TURN_SECS + 15,
        )
        .await
        {
            Ok(turn_sc) => {
                consecutive_errors = 0;
                let status = turn_sc
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("idle");
                if status != "turn" {
                    continue;
                }
                let turn_id = turn_sc
                    .get("turn_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let thread_id = turn_sc
                    .get("thread_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let prompt = turn_sc
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let is_moderator = turn_sc
                    .get("is_moderator")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let available_targets: Vec<(String, String)> = turn_sc
                    .get("available_targets")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|t| {
                                let pid = t.get("participant_id")?.as_str()?.to_string();
                                let name = t.get("display_name")?.as_str()?.to_string();
                                Some((pid, name))
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                if turn_id.is_empty() || thread_id.is_empty() || prompt.is_empty() {
                    continue;
                }

                // 安全原則（単一試行・自動再送禁止）：一度送信を試みた turn_id は失敗後も二度と自動再送しない
                if !attempted_turns.try_mark(&turn_id) {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }

                // Muse 要件 #1: ユーザーの手動チャット送信と競合しないよう、ビジー時は最大 30 秒待機してから送信
                let mut wait_busy = 0u32;
                while mcp_server::has_pending_job() && wait_busy < 60 && !cancel.load(Ordering::SeqCst)
                {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    wait_busy += 1;
                }
                if cancel.load(Ordering::SeqCst) {
                    break;
                }

                let reply_text =
                    match mcp_server::send_message_and_wait_reply_for_stage(&app, &prompt, 120)
                        .await
                    {
                        Ok(txt) => txt,
                        Err(e) => {
                            crate::append_recovery_log(
                                &app,
                                "stage_push",
                                &format!(
                                    "turn_reply_failed (no_auto_retry): turn_id={}, err={}",
                                    turn_id, e
                                ),
                            );
                            update_status(&app, |s| {
                                s.last_message = Some(format!("返答取得失敗（自動再送なし）: {}", e));
                            });
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            continue;
                        }
                    };
                if cancel.load(Ordering::SeqCst) {
                    break;
                }

                // 先頭/末尾の単独合図行を厳密パースして剥がし、action / next_speaker を確定
                let parsed_reply =
                    parse_push_turn_reply(&reply_text, is_moderator, &available_targets);
                let speech_source =
                    strip_trailing_choice_block_for_speech(&parsed_reply.clean_body);

                // 感情タグ単位でローカル TTS 合成して audio_segments を構築（失敗時は音声なしでフォールバック）
                let segments = split_reply_emotion_segments(&speech_source);
                let mut audio_segments_json: Vec<Value> = Vec::new();
                let mut total_wav_bytes: usize = 0;
                let mut total_wav_ms: u64 = 0;
                for (emo, seg_txt) in &segments {
                    if cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(rendered) =
                        stage_bridge::render_stage_speech(&app, seg_txt, emo, 20).await
                    {
                        let approx_bytes = (rendered.audio_base64.len() * 3) / 4;
                        if total_wav_bytes + approx_bytes <= MAX_PUSH_AUDIO_TOTAL_BYTES
                            && total_wav_ms + rendered.duration_ms <= MAX_PUSH_AUDIO_TOTAL_MS
                        {
                            total_wav_bytes += approx_bytes;
                            total_wav_ms += rendered.duration_ms;
                            audio_segments_json.push(json!({
                                "emotion": emo,
                                "text": seg_txt,
                                "wav_base64": rendered.audio_base64,
                            }));
                        }
                    }
                }

                if cancel.load(Ordering::SeqCst) {
                    break;
                }

                let mut post_args = json!({
                    "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                    "session_id": session_id,
                    "thread_id": thread_id,
                    "turn_id": turn_id,
                    "body": parsed_reply.clean_body,
                });
                if let Some(act) = parsed_reply.action {
                    post_args["action"] = json!(act);
                }
                if let Some(ns) = parsed_reply.next_speaker {
                    post_args["next_speaker"] = json!(ns);
                }
                if !audio_segments_json.is_empty() {
                    post_args["audio_segments"] = json!(audio_segments_json);
                }

                let _ = call_stage_mcp_tool(&target, "board_post", post_args, 20).await;
                let _ = &participant_id;
            }
            Err(e) => {
                consecutive_errors += 1;
                if e.contains("SESSION_NOT_FOUND") || consecutive_errors >= 3 {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }

    cancel.store(true, Ordering::SeqCst);
    hb_task.abort();
    finalize_push_exit(&app, mascot_hidden, "push_session_ended");
}

fn finalize_push_exit(app: &AppHandle, was_hidden: bool, reason: &str) {
    crate::append_recovery_log(
        app,
        "stage_push",
        &format!("finalize_push_exit: was_hidden={}, reason={}", was_hidden, reason),
    );
    if let Ok(mut g) = push_state_mutex().lock() {
        g.status.running = false;
        g.status.phase = "idle".to_string();
        g.status.session_id = None;
        g.status.participant_id = None;
        g.status.last_message = Some(format!("舞台参加を終了しました ({})", reason));
    }
    if was_hidden || stage_bridge::is_stage_participating() {
        stage_bridge::force_exit_stage_participation(app, reason);
    }
    let _ = app.emit("stage:push_status", get_push_status());
}

#[tauri::command]
pub async fn start_stage_push_participation(app: AppHandle) -> Result<String, String> {
    start_push_participation(app).await
}

#[tauri::command]
pub async fn stop_stage_push_participation(app: AppHandle) -> Result<(), String> {
    stop_push_participation(&app, "user_requested").await;
    Ok(())
}

#[tauri::command]
pub fn get_stage_push_status() -> StagePushStatus {
    get_push_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_loopback_mcp_endpoint_and_rejects_remote_hosts() {
        let (h, p, path) = parse_loopback_mcp_endpoint("http://127.0.0.1:18870/mcp").unwrap();
        assert_eq!(h, "127.0.0.1");
        assert_eq!(p, 18870);
        assert_eq!(path, "/mcp");

        assert!(parse_loopback_mcp_endpoint("https://example.com/mcp").is_err());
        assert!(parse_loopback_mcp_endpoint("http://192.168.1.5:18870/mcp").is_err());
        assert!(parse_loopback_mcp_endpoint("http://127.0.0.1:0/mcp").is_err());
    }

    #[test]
    fn splits_emotion_segments_and_resolves_moderator_routing() {
        let segs = split_reply_emotion_segments("[happy] やっほー！[gentle] よろしくね。");
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0], ("happy".to_string(), "やっほー！".to_string()));
        assert_eq!(segs[1], ("gentle".to_string(), "よろしくね。".to_string()));

        let targets = vec![
            ("p_1".to_string(), "Codex".to_string()),
            ("p_2".to_string(), "メガネ秘書".to_string()),
        ];

        // 先頭行の単独合図 → 指名＆本文から合図を除去
        let p_head = parse_push_turn_reply("Codexに返信して\n[happy] どう思う？", true, &targets);
        assert_eq!(p_head.action.as_deref(), Some("continue"));
        assert_eq!(p_head.next_speaker.as_deref(), Some("p_1"));
        assert_eq!(p_head.clean_body, "[happy] どう思う？");

        // 末尾の単独合図 → 指名＆本文から合図を除去
        let p_tail = parse_push_turn_reply(
            "[happy] 聞こえ方はどうかな。\n\nメガネ秘書に返信して",
            true,
            &targets,
        );
        assert_eq!(p_tail.action.as_deref(), Some("continue"));
        assert_eq!(p_tail.next_speaker.as_deref(), Some("p_2"));
        assert_eq!(p_tail.clean_body, "[happy] 聞こえ方はどうかな。");

        // 司会＋合図行なし（「ここで締めよう」など自由表現でも確実に閉会）
        let p_close = parse_push_turn_reply(
            "[happy] 2ターン確認できたね、ここで締めよう。お疲れさま。",
            true,
            &targets,
        );
        assert_eq!(p_close.action.as_deref(), Some("close"));
        assert!(p_close.next_speaker.is_none());

        // 本文中に引用として「Codexに返信して」が含まれても単独行でなければ誤判定しない（司会なら閉会）
        let p_quote = parse_push_turn_reply(
            "「Codexに返信して」という合図の仕組みだね。ここで終わろう。",
            true,
            &targets,
        );
        assert_eq!(p_quote.action.as_deref(), Some("close"));
        assert!(p_quote.next_speaker.is_none());

        // 非司会＋合図行なし → 司会へ返却
        let p_member = parse_push_turn_reply("[happy] すごくクリアだよ！", false, &targets);
        assert_eq!(p_member.action.as_deref(), Some("continue"));
        assert!(p_member.next_speaker.is_none());

        // 解決できない合図（表記ゆれ・同名衝突）→ 閉会扱いにしない
        let dup_targets = vec![
            ("p_a".to_string(), "ラッキー".to_string()),
            ("p_b".to_string(), "ラッキー".to_string()),
        ];
        let p_dup_member =
            parse_push_turn_reply("ラッキーに返信して\nおつかれ！", false, &dup_targets);
        assert_eq!(p_dup_member.action.as_deref(), Some("continue"));
        assert!(p_dup_member.next_speaker.is_none());
        let p_dup_mod = parse_push_turn_reply("未知の人に返信して\nどう？", true, &targets);
        assert!(p_dup_mod.action.is_none());
        assert!(p_dup_mod.next_speaker.is_none());

        // 音声合成テキストからの [選択肢] ブロック除外（行頭単独行のみ除外、文中引用は維持）
        let with_choices = "[happy] 了解だよ！\nまた話そうね。\n\n[選択肢]\n- 案1\n- 案2";
        assert_eq!(
            strip_trailing_choice_block_for_speech(with_choices),
            "[happy] 了解だよ！\nまた話そうね。"
        );
        let inline_quote = "画面の[選択肢]から選ぶといいよ。\nよろしくね。";
        assert_eq!(
            strip_trailing_choice_block_for_speech(inline_quote),
            inline_quote
        );

        // 同一 turn_id の自動再送防止トラッカー
        let mut tracker = AttemptedTurnTracker::new(2);
        assert!(tracker.try_mark("turn_1"));
        assert!(!tracker.try_mark("turn_1"));
        assert!(tracker.try_mark("turn_2"));
        assert!(tracker.try_mark("turn_3"));
        assert!(!tracker.try_mark("turn_2"));
        assert!(!tracker.try_mark("turn_3"));
        assert!(tracker.try_mark("turn_1")); // capacity 2 で古い turn_1 は eviction 済み
    }

    #[test]
    fn parses_plain_and_sse_http_jsonrpc_responses() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}";
        let (st, v) = parse_http_jsonrpc_response(plain).unwrap();
        assert_eq!(st, 200);
        assert_eq!(v["result"]["ok"], true);

        let sse = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}\n\n";
        let (st2, v2) = parse_http_jsonrpc_response(sse).unwrap();
        assert_eq!(st2, 200);
        assert_eq!(v2["result"]["ok"], true);
    }
}
