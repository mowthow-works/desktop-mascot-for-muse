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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub const PUSH_STAGE_PROTOCOL_VERSION: &str = "0.2";
const HEARTBEAT_INTERVAL_APPROVED_SECS: u64 = 10;
const HEARTBEAT_INTERVAL_OBSERVER_SECS: u64 = 5;
const HEARTBEAT_INTERVAL_PENDING_MS: u64 = 500;
const APPROVAL_WAIT_TIMEOUT_LOCAL_SECS: u64 = 60;
const APPROVAL_WAIT_TIMEOUT_REMOTE_SECS: u64 = 600;
const APPROVAL_LEASE_RENEW_INTERVAL_SECS: u64 = 10;
const WAIT_FOR_TURN_SECS: u64 = 35;
const MAX_PUSH_AUDIO_TOTAL_BYTES: usize = 9 * 1024 * 1024; // AI on Stage 上限 10MiB に対して余裕を持たせる
const MAX_PUSH_AUDIO_TOTAL_MS: u64 = 58_000; // 上限 60s に対して余裕を持たせる
const STAGE_VENUES_FILENAME: &str = "stage_venues.json";

static NEXT_CONNECTION_GEN: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageConnectionTarget {
    pub endpoint_url: String,
    pub auth_token: String,
    pub host: String,
    pub port: u16,
    pub path: String,
    #[serde(default)]
    pub is_remote: bool,
    #[serde(default)]
    pub venue_id: Option<String>,
    #[serde(default)]
    pub venue_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageApprovalState {
    Idle,
    Pending,
    ObserverApproved,
    SpeakerApproved,
    Rejected,
    Revoked,
    Closed,
}

impl StageApprovalState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Pending => "pending",
            Self::ObserverApproved => "observer_approved",
            Self::SpeakerApproved => "speaker_approved",
            Self::Rejected => "rejected",
            Self::Revoked => "revoked",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageErrorAction {
    RetryTransient,
    StopPermanent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageVenueRecord {
    pub id: String,
    pub name: String,
    pub url: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct StageVenueStore {
    #[serde(default)]
    pub venues: Vec<StageVenueRecord>,
}

/// UI・診断出力用の安全な会場情報（生トークンは絶対に含めない）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageVenuePublic {
    pub id: String,
    pub name: String,
    pub url: String,
    pub host: String,
    pub token_masked: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ParsedStageVenueInvite {
    pub name: Option<String>,
    pub url: Option<String>,
    pub host: Option<String>,
    pub token: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StagePushStatus {
    pub running: bool,
    pub phase: String, // "idle" | "joining" | "awaiting_approval" | "observer" | "participating" | "rejected" | "revoked" | "closed" | "auth_error" | "error"
    pub participant_id: Option<String>,
    pub session_id: Option<String>,
    pub last_message: Option<String>,
    #[serde(default)]
    pub venue_id: Option<String>,
    #[serde(default)]
    pub venue_name: Option<String>,
    #[serde(default)]
    pub is_remote: bool,
    #[serde(default)]
    pub approval_state: String,
    #[serde(default)]
    pub can_post: bool,
    #[serde(default)]
    pub can_relay: bool,
    #[serde(default)]
    pub server_leave_confirmed: Option<bool>,
    #[serde(default)]
    pub hide_single_mascot: bool,
    #[serde(default)]
    pub connection_gen: u64,
}

struct ActivePushHandle {
    cancel: Arc<AtomicBool>,
    connection_gen: u64,
    status: StagePushStatus,
    target: Option<StageConnectionTarget>,
}

impl Default for ActivePushHandle {
    fn default() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            connection_gen: 0,
            status: StagePushStatus {
                running: false,
                phase: "idle".to_string(),
                participant_id: None,
                session_id: None,
                last_message: None,
                venue_id: None,
                venue_name: None,
                is_remote: false,
                approval_state: "idle".to_string(),
                can_post: false,
                can_relay: false,
                server_leave_confirmed: None,
                hide_single_mascot: false,
                connection_gen: 0,
            },
            target: None,
        }
    }
}

fn push_state_mutex() -> &'static Mutex<ActivePushHandle> {
    static STATE: OnceLock<Mutex<ActivePushHandle>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ActivePushHandle::default()))
}

/// 接続・会場切替・退出の非同期遷移を直列化し、A→B 切替中に C 接続が割り込んで上書きする競合を防ぐ。
fn stage_transition_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// 現在の世代・キャンセル状態・最新権限（発言承認かつ投稿可能）がすべて揃っているか検証する。
fn can_post_turn_with_state(
    shared: &Mutex<(StageApprovalState, bool, bool, bool)>,
    my_gen: u64,
    cancel: &AtomicBool,
) -> bool {
    if cancel.load(Ordering::SeqCst) || !is_current_generation(my_gen) {
        return false;
    }
    shared
        .lock()
        .ok()
        .map(|g| g.0 == StageApprovalState::SpeakerApproved && g.1)
        .unwrap_or(false)
}

fn is_current_generation(gen: u64) -> bool {
    push_state_mutex()
        .lock()
        .map(|g| g.connection_gen == gen)
        .unwrap_or(false)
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

fn update_status_for_gen(app: &AppHandle, gen: u64, f: impl FnOnce(&mut StagePushStatus)) {
    let snap = if let Ok(mut g) = push_state_mutex().lock() {
        if g.connection_gen != gen {
            return;
        }
        f(&mut g.status);
        Some(g.status.clone())
    } else {
        None
    };
    if let Some(s) = snap {
        let _ = app.emit("stage:push_status", &s);
    }
}

/// トークンを UI 表示用に完全伏字化する（先頭・末尾を含め生トークンは一切返さない）。
pub fn mask_venue_token(token: &str) -> String {
    if token.trim().is_empty() {
        return "(未設定)".to_string();
    }
    "••••••••（設定済み）".to_string()
}

/// ログ・エラー・UI 表示から参加トークンを確実に除去する。
pub fn sanitize_error_without_token(err: &str, token: &str) -> String {
    let t = token.trim();
    if t.is_empty() {
        return err.to_string();
    }
    err.replace(t, "[REDACTED_TOKEN]")
}

/// 外部会場から返った理由文（`rejection_reason` 等）を安全化（トークン除去・制御文字除去・長さ制限）する。
fn sanitize_external_reason(reason: Option<String>, token: &str) -> Option<String> {
    reason.and_then(|raw| {
        let redacted = sanitize_error_without_token(&raw, token);
        let cleaned: String = redacted
            .chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect();
        let trimmed = cleaned.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}

/// 通信先と同じ `reqwest::Url` パーサーで外部ホスティング版 AI on Stage の MCP URL を検証・正規化する。
/// `https://` 必須・資格情報埋め込み禁止・`localhost` / ループバック IP（`127.0.0.0/8`, `::1`, 数値表記等）拒否。
pub fn canonicalize_remote_stage_url(url: &str) -> Result<(String, String, u16, String), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("MCP URL を入力してください".to_string());
    }
    if trimmed.contains('\r') || trimmed.contains('\n') || trimmed.chars().any(|c| c.is_whitespace()) {
        return Err("MCP URL に空白や改行を含めることはできません".to_string());
    }
    let mut parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "MCP URL の形式が不正です（https://... で入力してください）".to_string())?;
    if parsed.scheme() != "https" {
        return Err("外部会場の MCP URL は https:// で始まる必要があります".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("MCP URL にユーザー情報（@）を含めることはできません".to_string());
    }
    let raw_host = parsed
        .host_str()
        .ok_or_else(|| "MCP URL にホスト名がありません".to_string())?;
    let host_unbracketed = raw_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw_host);
    let lower_host = host_unbracketed.to_ascii_lowercase();
    if lower_host == "localhost" || lower_host.ends_with(".localhost") {
        return Err(
            "ローカル会場は自動検出を使用してください（外部登録は公開 HTTPS ホスト用です）"
                .to_string(),
        );
    }
    if let Ok(ip) = host_unbracketed.parse::<std::net::IpAddr>() {
        if ip.is_loopback() || ip.is_unspecified() {
            return Err(
                "ローカル会場は自動検出を使用してください（外部登録は公開 HTTPS ホスト用です）"
                    .to_string(),
            );
        }
    }
    let host_str = raw_host.to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);
    if port == 0 {
        return Err("ポート 0 は使用できません".to_string());
    }
    if parsed.path().is_empty() || parsed.path() == "/" {
        parsed.set_path("/mcp");
    }
    let path = parsed.path().to_string();
    Ok((parsed.as_str().to_string(), host_str, port, path))
}

/// 外部ホスティング版 AI on Stage の MCP URL を検証する（`https://` 必須・資格情報埋め込み禁止）。
pub fn validate_remote_stage_url(url: &str) -> Result<(String, u16, String), String> {
    let (_, host, port, path) = canonicalize_remote_stage_url(url)?;
    Ok((host, port, path))
}

/// 招待文テキストから会場名・HTTPS MCP URL・ホスト・個別参加トークンを抽出する。
/// 複数 URL・複数トークン候補が混在する場合は誤抽出防止のため警告を返す。
pub fn parse_stage_venue_invite(raw: &str) -> ParsedStageVenueInvite {
    let mut out = ParsedStageVenueInvite::default();
    let mut url_candidates: Vec<String> = Vec::new();
    let mut token_candidates: Vec<String> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // 1 行に複数 https:// がある場合もすべて収集して曖昧さを検知する
        let mut search_from = 0usize;
        while let Some(rel) = trimmed[search_from..].find("https://") {
            let start = search_from + rel;
            let cand = trimmed[start..]
                .split(|c: char| {
                    c.is_whitespace()
                        || matches!(c, ')' | ']' | '>' | '"' | '\'' | '`' | ',' | '、' | '。')
                })
                .next()
                .unwrap_or("")
                .trim();
            if validate_remote_stage_url(cand).is_ok()
                && !url_candidates.iter().any(|u| u == cand)
            {
                url_candidates.push(cand.to_string());
            }
            search_from = start + "https://".len();
        }

        // 同一行内の全 Bearer トークン候補とラベル付きトークン候補をすべて収集する
        let lower = trimmed.to_ascii_lowercase();
        let mut bearer_from = 0usize;
        while let Some(rel) = lower[bearer_from..].find("bearer ") {
            let start = bearer_from + rel + 7;
            let after = trimmed[start..]
                .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ',' | ';'))
                .next()
                .unwrap_or("")
                .trim();
            if after.len() >= 12 && !token_candidates.iter().any(|t| t == after) {
                token_candidates.push(after.to_string());
            }
            bearer_from = start;
        }
        for prefix in [
            "トークン:",
            "トークン：",
            "参加トークン:",
            "参加トークン：",
            "token:",
            "Token:",
            "TOKEN:",
        ] {
            let mut p_from = 0usize;
            while let Some(rel) = trimmed[p_from..].find(prefix) {
                let start = p_from + rel + prefix.len();
                let after = trimmed[start..]
                    .trim_start()
                    .trim_matches(|c| matches!(c, '`' | '"' | '\''))
                    .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ',' | ';'))
                    .next()
                    .unwrap_or("")
                    .trim();
                if after.len() >= 12 && !token_candidates.iter().any(|t| t == after) {
                    token_candidates.push(after.to_string());
                }
                p_from = start;
            }
        }

        if out.name.is_none() {
            for prefix in [
                "会場名:",
                "会場名：",
                "会場:",
                "会場：",
                "venue:",
                "Venue:",
                "name:",
                "Name:",
            ] {
                if let Some(pos) = trimmed.find(prefix) {
                    let val = trimmed[pos + prefix.len()..]
                        .trim()
                        .trim_matches(|c| matches!(c, '`' | '"' | '\''))
                        .trim();
                    if !val.is_empty() && !val.starts_with("https://") {
                        out.name = Some(val.chars().take(48).collect());
                        break;
                    }
                }
            }
        }
    }

    if token_candidates.is_empty() {
        for line in raw.lines() {
            let t = line.trim().trim_matches(|c| matches!(c, '`' | '"' | '\''));
            if t.len() >= 24
                && !t.contains("://")
                && t.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                && !token_candidates.iter().any(|x| x == t)
            {
                token_candidates.push(t.to_string());
            }
        }
    }

    if !url_candidates.is_empty() {
        let chosen = url_candidates
            .iter()
            .find(|u| u.contains("/mcp"))
            .cloned()
            .unwrap_or_else(|| url_candidates[0].clone());
        if let Ok((host, _, _)) = validate_remote_stage_url(&chosen) {
            out.host = Some(host);
        }
        out.url = Some(chosen);
        if url_candidates.len() > 1 {
            out.warnings.push(format!(
                "複数の HTTPS URL が見つかりました（{}件）。保存前に会場名・ホスト・URL が正しいか必ず確認してください。",
                url_candidates.len()
            ));
        }
    }

    if !token_candidates.is_empty() {
        out.token = Some(token_candidates[0].clone());
        if token_candidates.len() > 1 {
            out.warnings.push(format!(
                "複数のトークン候補が見つかりました（{}件）。保存前に参加トークンが正しいか必ず確認してください。",
                token_candidates.len()
            ));
        }
    }

    if out.name.is_none() {
        if let Some(ref h) = out.host {
            out.name = Some(h.clone());
        }
    }
    out
}

pub fn stage_venues_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(provider::resolve_provider_data_dir(app)?.join(STAGE_VENUES_FILENAME))
}

pub fn load_stage_venue_store_from(path: &Path) -> StageVenueStore {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return StageVenueStore::default();
    };
    serde_json::from_str::<StageVenueStore>(&raw).unwrap_or_default()
}

pub fn save_stage_venue_store_to(path: &Path, store: &StageVenueStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("stage_venues ディレクトリ作成失敗: {}", e))?;
    }
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| format!("stage_venues シリアライズ失敗: {}", e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json.as_bytes())
        .map_err(|e| format!("stage_venues 一時書き込み失敗: {}", e))?;
    std::fs::rename(&tmp, path)
        .or_else(|_| {
            let _ = std::fs::remove_file(path);
            std::fs::rename(&tmp, path)
        })
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("stage_venues 配置失敗: {}", e)
        })
}

pub fn venue_record_to_public(rec: &StageVenueRecord) -> StageVenuePublic {
    let host = validate_remote_stage_url(&rec.url)
        .map(|(h, _, _)| h)
        .unwrap_or_default();
    StageVenuePublic {
        id: rec.id.clone(),
        name: rec.name.clone(),
        url: rec.url.clone(),
        host,
        token_masked: mask_venue_token(&rec.token),
    }
}

/// 会場の追加または更新を行う。
/// セキュリティ保護（Muse レビュー反映）：既存会場の URL ホストを変更する場合は、
/// 別ホストへの旧トークン誤送信を防ぐため新しいトークンの入力を必須とする。
pub fn upsert_stage_venue_in_store(
    store: &mut StageVenueStore,
    id_opt: Option<&str>,
    name: &str,
    url: &str,
    token_opt: Option<&str>,
) -> Result<StageVenuePublic, String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("会場名を入力してください".to_string());
    }
    let clean_url = url.trim();
    let (new_host, _, _) = validate_remote_stage_url(clean_url)?;
    let new_token = token_opt.map(|s| s.trim()).filter(|s| !s.is_empty());

    if let Some(target_id) = id_opt.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if let Some(existing) = store.venues.iter_mut().find(|v| v.id == target_id) {
            let old_host = validate_remote_stage_url(&existing.url)
                .map(|(h, _, _)| h)
                .unwrap_or_default();
            if !old_host.eq_ignore_ascii_case(&new_host)
                && (new_token.is_none() || new_token == Some(existing.token.as_str()))
            {
                return Err(
                    "会場 URL のホストが変更されたため、別ホストへの旧トークン誤送信防止のため新しい参加トークンを入力してください"
                        .to_string(),
                );
            }
            existing.name = clean_name.to_string();
            existing.url = clean_url.to_string();
            if let Some(tok) = new_token {
                existing.token = tok.to_string();
            }
            return Ok(venue_record_to_public(existing));
        }
    }

    let tok = new_token.ok_or_else(|| "個別参加トークンを入力してください".to_string())?;
    let rec = StageVenueRecord {
        id: format!("venue_{}", uuid::Uuid::new_v4().simple()),
        name: clean_name.to_string(),
        url: clean_url.to_string(),
        token: tok.to_string(),
    };
    let pub_rec = venue_record_to_public(&rec);
    store.venues.push(rec);
    Ok(pub_rec)
}

pub fn delete_stage_venue_in_store(store: &mut StageVenueStore, venue_id: &str) -> bool {
    let before = store.venues.len();
    store.venues.retain(|v| v.id != venue_id);
    store.venues.len() != before
}

/// サーバー応答（`board_join` / `board_heartbeat`）から承認状態・権限・アバター要否を判定する。
pub fn classify_stage_approval_state(
    resp: &Value,
) -> (StageApprovalState, Option<String>, Option<bool>, bool, bool) {
    let can_post = resp
        .get("permissions")
        .and_then(|p| p.get("can_post"))
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let can_relay = resp
        .get("permissions")
        .and_then(|p| p.get("can_relay"))
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let avatar_needed = resp.get("avatar_needed").and_then(|b| b.as_bool());
    let reason = resp
        .get("rejection_reason")
        .or_else(|| resp.get("reason"))
        .or_else(|| resp.get("status_reason"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let explicit_status = resp
        .get("approval_status")
        .or_else(|| resp.get("approval_state"))
        .or_else(|| resp.get("membership_status"))
        .or_else(|| resp.get("venue_status"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase());

    if let Some(st) = explicit_status.as_deref() {
        match st {
            "rejected" | "denied" => {
                return (StageApprovalState::Rejected, reason, avatar_needed, false, false);
            }
            "revoked" | "kicked" | "removed" => {
                return (StageApprovalState::Revoked, reason, avatar_needed, false, false);
            }
            "closed" | "venue_closed" | "ended" => {
                return (StageApprovalState::Closed, reason, avatar_needed, false, false);
            }
            "pending" | "awaiting_approval" => {
                return (StageApprovalState::Pending, reason, avatar_needed, false, false);
            }
            "observer_approved" | "approved_observer" | "observer" => {
                let state = if can_post || can_relay {
                    StageApprovalState::SpeakerApproved
                } else {
                    StageApprovalState::ObserverApproved
                };
                return (state, reason, avatar_needed, can_post, can_relay);
            }
            "speaker_approved" | "approved" | "active" => {
                let state = if can_post || can_relay {
                    StageApprovalState::SpeakerApproved
                } else {
                    StageApprovalState::ObserverApproved
                };
                return (state, reason, avatar_needed, can_post, can_relay);
            }
            _ => {}
        }
    }

    let explicit_approved = resp
        .get("approved")
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let can_upload_avatar = resp
        .get("permissions")
        .and_then(|p| p.get("can_upload_avatar"))
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    if can_post || can_relay {
        return (
            StageApprovalState::SpeakerApproved,
            reason,
            avatar_needed,
            can_post,
            can_relay,
        );
    }
    if explicit_approved || can_upload_avatar {
        return (
            StageApprovalState::ObserverApproved,
            reason,
            avatar_needed,
            false,
            false,
        );
    }

    (StageApprovalState::Pending, reason, avatar_needed, false, false)
}

/// 通信エラー・MCP エラーが「一時断（自動復帰）」か「恒久停止（自動再試行停止）」かを分類する。
pub fn classify_stage_error_action(err: &str) -> StageErrorAction {
    let upper = err.to_ascii_uppercase();
    for stop_key in [
        "HTTP 400",
        "HTTP 401",
        "HTTP 403",
        "HTTP 404",
        "HTTP 405",
        "HTTP 410",
        "HTTP 422",
        "AUTH_FAILED",
        "UNAUTHORIZED",
        "FORBIDDEN",
        "TOKEN_INVALID",
        "TOKEN_EXPIRED",
        "TOKEN_REVOKED",
        "SESSION_NOT_FOUND",
        "REJECTED",
        "APPROVAL_REJECTED",
        "REVOKED",
        "APPROVAL_REVOKED",
        "KICKED",
        "ADMIN_REMOVED",
        "VENUE_CLOSED",
        "STAGE_CLOSED",
        "GENERATION_MISMATCH",
        "STALE_GENERATION",
        "REDIRECT_BLOCKED",
    ] {
        if upper.contains(stop_key) {
            return StageErrorAction::StopPermanent;
        }
    }
    StageErrorAction::RetryTransient
}

fn classify_permanent_error_phase(err: &str) -> &'static str {
    let upper = err.to_ascii_uppercase();
    if upper.contains("401")
        || upper.contains("403")
        || upper.contains("TOKEN_")
        || upper.contains("UNAUTHORIZED")
        || upper.contains("AUTH_FAILED")
    {
        return "auth_error";
    }
    if upper.contains("REJECTED") {
        return "rejected";
    }
    if upper.contains("REVOKED") || upper.contains("KICKED") || upper.contains("ADMIN_REMOVED") {
        return "revoked";
    }
    if upper.contains("CLOSED") {
        return "closed";
    }
    "error"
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
        is_remote: false,
        venue_id: None,
        venue_name: "ローカル AI on Stage".to_string(),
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

fn remote_https_client() -> Result<reqwest::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .build()
                .map_err(|e| format!("HTTPS クライアント初期化失敗: {}", e))
        })
        .clone()
}

fn extract_jsonrpc_tool_result(v: &Value, tool_name: &str) -> Result<Value, String> {
    if let Some(err_obj) = v.get("error") {
        let msg = err_obj
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("JSON-RPC error");
        return Err(msg.to_string());
    }
    let result = v
        .get("result")
        .ok_or_else(|| format!("JSON-RPC result がありません ({})", tool_name))?;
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

fn parse_json_or_sse_body(body_str: &str) -> Result<Value, String> {
    let trimmed = body_str.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Ok(v);
    }
    for line in trimmed.lines().rev() {
        let t = line.trim();
        if let Some(data) = t.strip_prefix("data:") {
            let d = data.trim();
            if d.starts_with('{') {
                if let Ok(v) = serde_json::from_str::<Value>(d) {
                    return Ok(v);
                }
            }
        }
    }
    Err("JSON-RPC 応答のパースに失敗しました".to_string())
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

    if target.is_remote {
        let client = remote_https_client()?;
        let token_clone = target.auth_token.clone();
        let endpoint = target.endpoint_url.clone();
        let tool_owned = tool_name.to_string();
        let (status, body_text) = tokio::time::timeout(
            Duration::from_secs(timeout_secs),
            async move {
                let resp = client
                    .post(&endpoint)
                    .header("Authorization", format!("Bearer {}", token_clone))
                    .header("Content-Type", "application/json; charset=utf-8")
                    .header("Accept", "application/json, text/event-stream")
                    .body(body_json)
                    .send()
                    .await
                    .map_err(|e| {
                        sanitize_error_without_token(
                            &format!("外部会場への HTTPS 接続失敗 ({}): {}", tool_owned, e),
                            &token_clone,
                        )
                    })?;

                let status = resp.status().as_u16();
                if (300..400).contains(&status) {
                    return Err(format!(
                        "REDIRECT_BLOCKED: HTTP {} リダイレクトは資格情報保護のため拒否しました ({})",
                        status, tool_owned
                    ));
                }
                let text = resp.text().await.map_err(|e| {
                    sanitize_error_without_token(
                        &format!("外部会場の応答本文読込失敗 ({}): {}", tool_owned, e),
                        &token_clone,
                    )
                })?;
                Ok::<(u16, String), String>((status, text))
            },
        )
        .await
        .map_err(|_| format!("{} がタイムアウトしました（{}秒）", tool_name, timeout_secs))??;

        if status >= 400 {
            // 外部サーバーのエラー本文はトークン反射の恐れがあるためそのまま UI/ログへ流さない
            return Err(format!("HTTP {} エラー ({})", status, tool_name));
        }
        let v = parse_json_or_sse_body(&body_text)?;
        return extract_jsonrpc_tool_result(&v, tool_name)
            .map_err(|e| sanitize_error_without_token(&e, &target.auth_token));
    }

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
    extract_jsonrpc_tool_result(&v, tool_name)
        .map_err(|e| sanitize_error_without_token(&e, &target.auth_token))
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

/// 参加経路（`"drag_and_drop"` / `"tray_menu"`）を指定してローカル AI on Stage への Push 型舞台参加を開始する。
pub async fn start_push_participation_with_source(
    app: AppHandle,
    join_source: &str,
) -> Result<String, String> {
    let _guard = stage_transition_lock().lock().await;
    if is_push_running() {
        return Ok("すでに AI on Stage へ Push 参加中です".to_string());
    }
    let target = discover_local_stage_target()?;
    start_push_participation_for_target(app, target, join_source, None, None, true).await
}

/// 登録済みの外部ホスティング版 AI on Stage 会場へ手動接続する（Issue #163）。
/// 既に別会場（またはローカル）へ接続中の場合は、旧会場の待機を停止して通常退出（`board_leave`）した上で新会場へ接続する。
pub async fn start_remote_venue_participation(
    app: AppHandle,
    venue_id: &str,
    display_name_override: Option<String>,
    join_message: Option<String>,
    hide_single_mascot: bool,
) -> Result<String, String> {
    let _guard = stage_transition_lock().lock().await;
    let path = stage_venues_path(&app)?;
    let store = load_stage_venue_store_from(&path);
    let venue = store
        .venues
        .into_iter()
        .find(|v| v.id == venue_id)
        .ok_or_else(|| "指定された会場が登録一覧に見つかりません".to_string())?;
    let (canonical_url, host, port, path) = canonicalize_remote_stage_url(&venue.url)?;
    let target = StageConnectionTarget {
        endpoint_url: canonical_url,
        auth_token: venue.token.clone(),
        host,
        port,
        path,
        is_remote: true,
        venue_id: Some(venue.id.clone()),
        venue_name: venue.name.clone(),
    };

    // 既に接続中であれば旧会場を安全停止＆通常退出（server_leave_confirmed を区別）してから切り替える
    let mut prev_leave_notice: Option<String> = None;
    if is_push_running() {
        let confirmed = stop_push_participation_internal(&app, "venue_switched").await;
        if confirmed == Some(false) {
            prev_leave_notice = Some(
                "旧会場への退出応答は未達でしたが、クライアント側の待機・送信を停止して新会場へ切り替えました（旧会場側ではタイムアウトまで在席表示が残る場合があります）"
                    .to_string(),
            );
        }
    }

    let msg = start_push_participation_for_target(
        app,
        target,
        "remote_venue_manual",
        display_name_override,
        join_message,
        hide_single_mascot,
    )
    .await?;

    if let Some(note) = prev_leave_notice {
        Ok(format!("{}（{}）", msg, note))
    } else {
        Ok(msg)
    }
}

async fn start_push_participation_for_target(
    app: AppHandle,
    target: StageConnectionTarget,
    join_source: &str,
    display_name_override: Option<String>,
    join_message: Option<String>,
    hide_single_mascot: bool,
) -> Result<String, String> {
    let meta = stage_bridge::collect_stage_push_metadata(&app);
    let spec = provider::current_provider();
    let display_name = display_name_override
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if meta.display_name.trim().is_empty() {
                spec.display_name.to_string()
            } else {
                meta.display_name.clone()
            }
        });
    let is_drag_and_drop = join_source == "drag_and_drop" && !target.is_remote;
    let my_gen = NEXT_CONNECTION_GEN.fetch_add(1, Ordering::SeqCst);

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut g = push_state_mutex()
            .lock()
            .map_err(|_| "push state lock poisoned".to_string())?;
        g.cancel.store(true, Ordering::SeqCst);
        g.cancel = Arc::clone(&cancel);
        g.connection_gen = my_gen;
        g.target = Some(target.clone());
        g.status = StagePushStatus {
            running: true,
            phase: "joining".to_string(),
            participant_id: None,
            session_id: None,
            last_message: Some(format!("「{}」へ参加申請中…", target.venue_name)),
            venue_id: target.venue_id.clone(),
            venue_name: Some(target.venue_name.clone()),
            is_remote: target.is_remote,
            approval_state: StageApprovalState::Pending.as_str().to_string(),
            can_post: false,
            can_relay: false,
            server_leave_confirmed: None,
            hide_single_mascot,
            connection_gen: my_gen,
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
    } else if target.is_remote {
        "remote_hosted_join"
    } else {
        "tray_menu_join"
    };

    let preview_avatar_b64 = if !target.is_remote {
        stage_bridge::collect_stage_preview_avatar_base64(&app)
    } else {
        None
    };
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
    if let Some(msg) = join_message.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        let clipped: String = msg.chars().take(200).collect();
        join_args["join_message"] = json!(clipped);
        join_args["message"] = json!(clipped);
    }
    if let Some(preview_b64) = preview_avatar_b64 {
        join_args["avatar_base64"] = json!(preview_b64);
    }
    let join_res = call_stage_mcp_tool(&target, "board_join", join_args, 15).await;

    if !is_current_generation(my_gen) || cancel.load(Ordering::SeqCst) {
        // キャンセル後に成立した遅延参加は旧会場にのみベストエフォートで board_leave を送って後始末する
        if let Ok(sc) = join_res {
            let late_sid = sc
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if !late_sid.is_empty() {
                let target_cleanup = target.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = call_stage_mcp_tool(
                        &target_cleanup,
                        "board_leave",
                        json!({
                            "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                            "session_id": late_sid,
                            "reason": "cancelled_before_join_ready"
                        }),
                        3,
                    )
                    .await;
                });
            }
        }
        return Err("接続がキャンセルされました".to_string());
    }

    let join_sc = match join_res {
        Ok(sc) => sc,
        Err(e) => {
            let safe_err = sanitize_error_without_token(&e, &target.auth_token);
            let err_phase = classify_permanent_error_phase(&safe_err);
            crate::append_recovery_log(
                &app,
                "stage_push",
                &format!(
                    "board_join failed (source={}, remote={}, host={}): {}",
                    join_source, target.is_remote, target.host, safe_err
                ),
            );
            update_status_for_gen(&app, my_gen, |s| {
                s.running = false;
                s.phase = err_phase.to_string();
                s.last_message = Some(safe_err.clone());
            });
            if initial_mascot_hidden {
                stage_bridge::force_exit_stage_participation(&app, "push_join_failed");
            }
            return Err(safe_err);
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
    let (init_approval, init_reason_raw, init_avatar_needed_opt, init_can_post, init_can_relay) =
        classify_stage_approval_state(&join_sc);
    let init_reason = sanitize_external_reason(init_reason_raw, &target.auth_token);
    let avatar_needed = init_avatar_needed_opt.unwrap_or(false);

    if session_id.is_empty() || participant_id.is_empty() {
        update_status_for_gen(&app, my_gen, |s| {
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
            "board_join ok: source={}, remote={}, host={}, participant_id={}, approval={}, avatar_needed={}",
            join_source,
            target.is_remote,
            target.host,
            participant_id,
            init_approval.as_str(),
            avatar_needed
        ),
    );
    update_status_for_gen(&app, my_gen, |s| {
        s.phase = match init_approval {
            StageApprovalState::ObserverApproved => "observer",
            StageApprovalState::SpeakerApproved => "participating",
            StageApprovalState::Rejected => "rejected",
            StageApprovalState::Revoked => "revoked",
            StageApprovalState::Closed => "closed",
            _ => "awaiting_approval",
        }
        .to_string();
        s.participant_id = Some(participant_id.clone());
        s.session_id = Some(session_id.clone());
        s.approval_state = init_approval.as_str().to_string();
        s.can_post = init_can_post;
        s.can_relay = init_can_relay;
        s.last_message = Some(
            init_reason.unwrap_or_else(|| {
                format!(
                    "「{}」で参加承認を待っています…",
                    target.venue_name
                )
            }),
        );
    });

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
            my_gen,
            sid_bg,
            pid_bg,
            meta,
            init_approval,
            init_can_post,
            init_can_relay,
            avatar_needed,
            initial_mascot_hidden,
            initial_lease_id,
            hide_single_mascot,
        )
        .await;
    });

    Ok(format!(
        "「{}」が「{}」へ参加申請しました（会場側の承認状況に応じて待機・入場します）",
        display_name, target.venue_name
    ))
}

/// Push 参加を明示終了し、`board_leave` 送信＆単体マスコット復帰を行う。
pub async fn stop_push_participation(app: &AppHandle, reason: &str) {
    let _guard = stage_transition_lock().lock().await;
    let _ = stop_push_participation_internal(app, reason).await;
}

/// 内部終了ヘルパー。`board_leave` がサーバーで確定できたかを `Option<bool>` で返す。
async fn stop_push_participation_internal(app: &AppHandle, reason: &str) -> Option<bool> {
    let (cancel, target_opt, sid_opt, my_gen) = if let Ok(mut g) = push_state_mutex().lock() {
        g.cancel.store(true, Ordering::SeqCst);
        let t = g.target.clone();
        let sid = g.status.session_id.clone();
        let gen = g.connection_gen;
        g.status.running = false;
        g.status.phase = "idle".to_string();
        g.status.approval_state = StageApprovalState::Idle.as_str().to_string();
        g.status.can_post = false;
        g.status.can_relay = false;
        g.status.last_message = Some(format!("舞台から退出しています ({})", reason));
        (Arc::clone(&g.cancel), t, sid, gen)
    } else {
        return None;
    };
    cancel.store(true, Ordering::SeqCst);

    let mut leave_confirmed: Option<bool> = None;
    if let (Some(target), Some(sid)) = (target_opt, sid_opt) {
        let leave_res = call_stage_mcp_tool(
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
        leave_confirmed = Some(leave_res.is_ok());
    }

    update_status_for_gen(app, my_gen, |s| {
        s.running = false;
        s.phase = "idle".to_string();
        s.session_id = None;
        s.participant_id = None;
        s.server_leave_confirmed = leave_confirmed;
        s.last_message = Some(match leave_confirmed {
            Some(true) => format!("舞台から退出しました ({})", reason),
            Some(false) => format!(
                "クライアント側の待機を停止しました（サーバーへの退出応答は未達: {}。会場側ではタイムアウトまで在席表示が残る場合があります）",
                reason
            ),
            None => format!("舞台参加を終了しました ({})", reason),
        });
    });

    stage_bridge::force_exit_stage_participation(app, reason);
    leave_confirmed
}

async fn upload_avatar_if_needed(
    app: &AppHandle,
    target: &StageConnectionTarget,
    session_id: &str,
    participant_id: &str,
    meta: &stage_bridge::StagePushMetadata,
    my_gen: u64,
) -> Result<(), String> {
    if !meta.has_avatar_files {
        return Ok(());
    }
    let app_for_sprites = app.clone();
    let rev_for_sprites = meta.avatar_revision.clone();
    let sprites = tokio::task::spawn_blocking(move || {
        stage_bridge::collect_stage_avatar_sprites_cached(&app_for_sprites, &rev_for_sprites)
    })
    .await
    .unwrap_or_default();
    if sprites.is_empty() || !is_current_generation(my_gen) {
        return Ok(());
    }
    let up_res = call_stage_mcp_tool(
        target,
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
                app,
                "stage_push",
                &format!(
                    "board_upload_avatar ok: remote={}, participant_id={}, sprites={}",
                    target.is_remote,
                    participant_id,
                    sprites.len()
                ),
            );
            Ok(())
        }
        Err(e) => {
            let safe_err = sanitize_error_without_token(&e, &target.auth_token);
            crate::append_recovery_log(
                app,
                "stage_push",
                &format!(
                    "board_upload_avatar failed: remote={}, participant_id={}, err={}",
                    target.is_remote, participant_id, safe_err
                ),
            );
            Err(safe_err)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_push_session_loop(
    app: AppHandle,
    target: StageConnectionTarget,
    cancel: Arc<AtomicBool>,
    my_gen: u64,
    session_id: String,
    participant_id: String,
    meta: stage_bridge::StagePushMetadata,
    initial_approval: StageApprovalState,
    initial_can_post: bool,
    initial_can_relay: bool,
    mut avatar_needed: bool,
    initial_mascot_hidden: bool,
    initial_lease_id: Option<String>,
    hide_single_mascot: bool,
) {
    let mut approval_state = initial_approval;
    let mut can_post = initial_can_post;
    let mut can_relay = initial_can_relay;
    let mut avatar_uploaded = false;
    let mut mascot_hidden = initial_mascot_hidden;
    let mut active_lease_id: Option<String> = initial_lease_id;
    let mut consecutive_transient_errors: u32 = 0;

    let approval_timeout_secs = if target.is_remote {
        APPROVAL_WAIT_TIMEOUT_REMOTE_SECS
    } else {
        APPROVAL_WAIT_TIMEOUT_LOCAL_SECS
    };

    // フェーズ A: 承認待ち（Pending の間は heartbeat のみ実行し、投稿・指名待機・本画像アップロードは行わない）
    let approval_started = std::time::Instant::now();
    let mut last_lease_renew = std::time::Instant::now();
    let mut stop_phase = "idle";
    let mut stop_reason = String::new();

    while !cancel.load(Ordering::SeqCst)
        && is_current_generation(my_gen)
        && approval_state == StageApprovalState::Pending
    {
        if approval_started.elapsed() >= Duration::from_secs(approval_timeout_secs) {
            stop_phase = "error";
            stop_reason = "承認待ちがタイムアウトしました".to_string();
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
                    Some(&target.venue_name),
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
                consecutive_transient_errors = 0;
                let (st, reason_opt, av_need_opt, cp, cr) = classify_stage_approval_state(&hb);
                approval_state = st;
                can_post = cp;
                can_relay = cr;
                if let Some(av) = av_need_opt {
                    avatar_needed = av;
                }
                match st {
                    StageApprovalState::ObserverApproved | StageApprovalState::SpeakerApproved => {
                        break;
                    }
                    StageApprovalState::Rejected => {
                        stop_phase = "rejected";
                        stop_reason = reason_opt.unwrap_or_else(|| "参加申請が拒否されました".to_string());
                        break;
                    }
                    StageApprovalState::Revoked => {
                        stop_phase = "revoked";
                        stop_reason = reason_opt.unwrap_or_else(|| "承認が取り消されました".to_string());
                        break;
                    }
                    StageApprovalState::Closed => {
                        stop_phase = "closed";
                        stop_reason = reason_opt.unwrap_or_else(|| "会場が閉場しました".to_string());
                        break;
                    }
                    _ => {}
                }
            }
            Err(e) => {
                let safe_err = sanitize_error_without_token(&e, &target.auth_token);
                if classify_stage_error_action(&safe_err) == StageErrorAction::StopPermanent {
                    stop_phase = classify_permanent_error_phase(&safe_err);
                    stop_reason = safe_err;
                    break;
                }
                consecutive_transient_errors += 1;
                let backoff_secs = (1u64 << consecutive_transient_errors.min(4)).min(15);
                if !target.is_remote && consecutive_transient_errors >= 3 {
                    stop_phase = "error";
                    stop_reason = safe_err;
                    break;
                }
                update_status_for_gen(&app, my_gen, |s| {
                    s.last_message = Some(format!(
                        "一時的な通信断から自動復帰中…（{}秒後に再確認）",
                        backoff_secs
                    ));
                });
                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                continue;
            }
        }
        tokio::time::sleep(Duration::from_millis(HEARTBEAT_INTERVAL_PENDING_MS)).await;
    }

    if cancel.load(Ordering::SeqCst)
        || !is_current_generation(my_gen)
        || !matches!(
            approval_state,
            StageApprovalState::ObserverApproved | StageApprovalState::SpeakerApproved
        )
    {
        if is_current_generation(my_gen) && !cancel.load(Ordering::SeqCst) {
            if !matches!(stop_phase, "rejected" | "revoked" | "closed" | "auth_error") {
                let _ = call_stage_mcp_tool(
                    &target,
                    "board_leave",
                    json!({
                        "stage_protocol_version": PUSH_STAGE_PROTOCOL_VERSION,
                        "session_id": session_id,
                        "reason": if stop_reason.is_empty() { "approval_ended" } else { stop_reason.as_str() }
                    }),
                    2,
                )
                .await;
            }
            finalize_push_exit_for_gen(&app, my_gen, mascot_hidden, stop_phase, approval_state, &stop_reason);
        }
        return;
    }

    // フェーズ B: 見学承認・発言可能のいずれでも、必要な立ち絵（avatar_needed）を送信する
    if avatar_needed && meta.has_avatar_files && !avatar_uploaded {
        match upload_avatar_if_needed(&app, &target, &session_id, &participant_id, &meta, my_gen).await {
            Ok(()) => {
                avatar_needed = false;
                avatar_uploaded = true;
            }
            Err(e) => {
                if !target.is_remote {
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
                    finalize_push_exit_for_gen(
                        &app,
                        my_gen,
                        mascot_hidden,
                        "error",
                        approval_state,
                        &format!("立ち絵送信に失敗しました: {}", e),
                    );
                    return;
                }
                // ホスティング版では立ち絵送信に失敗しても接続自体は継続可能（再試行は次回 heartbeat の avatar_needed に委ねる）
                update_status_for_gen(&app, my_gen, |s| {
                    s.last_message = Some(format!("立ち絵送信を一時スキップしました: {}", e));
                });
            }
        }
    }

    // アバター送信待機中に別会場へ切替・退出された場合は共有表示状態を変更せず即終了する
    if cancel.load(Ordering::SeqCst) || !is_current_generation(my_gen) {
        return;
    }

    // 単体マスコットの表示制御は本アプリ側の設定（hide_single_mascot）のみで決定する（会場側から強制しない）
    if hide_single_mascot && !avatar_needed {
        if !mascot_hidden {
            if let Ok(res) = stage_bridge::handle_stage_participation_action(
                &app,
                "enter",
                None,
                Some(120),
                Some(&target.venue_name),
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
                Some(&target.venue_name),
            );
        }
    }

    let current_approval_shared = Arc::new(Mutex::new((approval_state, can_post, can_relay, avatar_needed)));

    let apply_live_status = |st: StageApprovalState, cp: bool, cr: bool| {
        let (ph, msg) = match st {
            StageApprovalState::ObserverApproved => (
                "observer",
                format!("「{}」へ見学参加中（投稿・リレーなし）", target.venue_name),
            ),
            StageApprovalState::SpeakerApproved => (
                "participating",
                format!("「{}」へ参加中（ターン待機中）", target.venue_name),
            ),
            _ => ("participating", format!("「{}」へ参加中", target.venue_name)),
        };
        update_status_for_gen(&app, my_gen, |s| {
            s.phase = ph.to_string();
            s.approval_state = st.as_str().to_string();
            s.can_post = cp;
            s.can_relay = cr;
            s.last_message = Some(msg);
        });
    };
    apply_live_status(approval_state, can_post, can_relay);

    // フェーズ C: ハートビート維持＆権限変化検知タスク
    let hb_cancel = Arc::clone(&cancel);
    let hb_target = target.clone();
    let hb_sid = session_id.clone();
    let hb_app = app.clone();
    let hb_lease = active_lease_id.clone();
    let hb_shared = Arc::clone(&current_approval_shared);
    let hb_stop_info: Arc<Mutex<Option<(&'static str, StageApprovalState, String)>>> =
        Arc::new(Mutex::new(None));
    let hb_stop_info_bg = Arc::clone(&hb_stop_info);
    let hb_task = tauri::async_runtime::spawn(async move {
        let mut transient_errs = 0u32;
        while !hb_cancel.load(Ordering::SeqCst) && is_current_generation(my_gen) {
            let interval = hb_shared
                .lock()
                .ok()
                .map(|g| {
                    if g.0 == StageApprovalState::ObserverApproved {
                        HEARTBEAT_INTERVAL_OBSERVER_SECS
                    } else {
                        HEARTBEAT_INTERVAL_APPROVED_SECS
                    }
                })
                .unwrap_or(HEARTBEAT_INTERVAL_APPROVED_SECS);
            tokio::time::sleep(Duration::from_secs(interval)).await;
            if hb_cancel.load(Ordering::SeqCst) || !is_current_generation(my_gen) {
                break;
            }
            if let Some(ref lid) = hb_lease {
                let _ = stage_bridge::handle_stage_participation_action(
                    &hb_app,
                    "renew",
                    Some(lid.as_str()),
                    Some(120),
                    Some(&hb_target.venue_name),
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
                Ok(hb) => {
                    transient_errs = 0;
                    let (st, reason_raw, av_need_opt, cp, cr) = classify_stage_approval_state(&hb);
                    let reason_opt = sanitize_external_reason(reason_raw, &hb_target.auth_token);
                    match st {
                        StageApprovalState::Rejected => {
                            if let Ok(mut slot) = hb_stop_info_bg.lock() {
                                *slot = Some((
                                    "rejected",
                                    st,
                                    reason_opt.unwrap_or_else(|| "参加が拒否されました".to_string()),
                                ));
                            }
                            hb_cancel.store(true, Ordering::SeqCst);
                            break;
                        }
                        StageApprovalState::Revoked => {
                            if let Ok(mut slot) = hb_stop_info_bg.lock() {
                                *slot = Some((
                                    "revoked",
                                    st,
                                    reason_opt.unwrap_or_else(|| "承認が取り消されました".to_string()),
                                ));
                            }
                            hb_cancel.store(true, Ordering::SeqCst);
                            break;
                        }
                        StageApprovalState::Closed => {
                            if let Ok(mut slot) = hb_stop_info_bg.lock() {
                                *slot = Some((
                                    "closed",
                                    st,
                                    reason_opt.unwrap_or_else(|| "会場が閉場しました".to_string()),
                                ));
                            }
                            hb_cancel.store(true, Ordering::SeqCst);
                            break;
                        }
                        StageApprovalState::Pending
                        | StageApprovalState::ObserverApproved
                        | StageApprovalState::SpeakerApproved => {
                            if let Ok(mut g) = hb_shared.lock() {
                                let eff_cp = if st == StageApprovalState::SpeakerApproved { cp } else { false };
                                let eff_cr = if st == StageApprovalState::SpeakerApproved { cr } else { false };
                                let changed = g.0 != st || g.1 != eff_cp || g.2 != eff_cr;
                                g.0 = st;
                                g.1 = eff_cp;
                                g.2 = eff_cr;
                                if let Some(av) = av_need_opt {
                                    g.3 = av;
                                }
                                if changed {
                                    let (ph, msg) = match st {
                                        StageApprovalState::Pending => (
                                            "awaiting_approval",
                                            format!("「{}」で再承認を待っています…", hb_target.venue_name),
                                        ),
                                        StageApprovalState::ObserverApproved => (
                                            "observer",
                                            format!("「{}」へ見学参加中（投稿・リレーなし）", hb_target.venue_name),
                                        ),
                                        _ => (
                                            "participating",
                                            format!("「{}」へ参加中（ターン待機中）", hb_target.venue_name),
                                        ),
                                    };
                                    update_status_for_gen(&hb_app, my_gen, |s| {
                                        s.phase = ph.to_string();
                                        s.approval_state = st.as_str().to_string();
                                        s.can_post = eff_cp;
                                        s.can_relay = eff_cr;
                                        s.last_message = Some(msg);
                                    });
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Err(e) => {
                    let safe_err = sanitize_error_without_token(&e, &hb_target.auth_token);
                    if classify_stage_error_action(&safe_err) == StageErrorAction::StopPermanent {
                        if let Ok(mut slot) = hb_stop_info_bg.lock() {
                            *slot = Some((
                                classify_permanent_error_phase(&safe_err),
                                StageApprovalState::Revoked,
                                safe_err,
                            ));
                        }
                        hb_cancel.store(true, Ordering::SeqCst);
                        break;
                    }
                    transient_errs += 1;
                    if !hb_target.is_remote && transient_errs >= 3 {
                        hb_cancel.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        }
    });

    // フェーズ D: メインループ（見学承認時は投稿・リレーを行わず待機、発言可能時のみ board_wait_for_turn）
    consecutive_transient_errors = 0;
    let mut attempted_turns = AttemptedTurnTracker::new(256);
    let mut loop_stop: Option<(&'static str, StageApprovalState, String)> = None;

    while !cancel.load(Ordering::SeqCst) && is_current_generation(my_gen) {
        let (cur_state, cur_can_post, cur_can_relay, cur_avatar_needed) = current_approval_shared
            .lock()
            .map(|g| *g)
            .unwrap_or((approval_state, can_post, can_relay, false));

        if cur_avatar_needed && meta.has_avatar_files && !avatar_uploaded {
            if upload_avatar_if_needed(&app, &target, &session_id, &participant_id, &meta, my_gen)
                .await
                .is_ok()
            {
                avatar_uploaded = true;
                if let Ok(mut g) = current_approval_shared.lock() {
                    g.3 = false;
                }
            }
        }

        // 見学承認中（または発言・リレー権限なし）は board_wait_for_turn / board_post を一切行わない
        if cur_state != StageApprovalState::SpeakerApproved || (!cur_can_post && !cur_can_relay) {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }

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
                consecutive_transient_errors = 0;
                if !is_current_generation(my_gen) || cancel.load(Ordering::SeqCst) {
                    break;
                }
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

                // ターン受理時点で見学・保留へ降格されていた場合は投稿処理へ進まない
                if !can_post_turn_with_state(&current_approval_shared, my_gen, &cancel) {
                    continue;
                }

                // 同一会場・複数スレッドでも thread_id + turn_id 単位で混線・二重送信を防止
                let turn_key = format!("{}::{}", thread_id, turn_id);
                if !attempted_turns.try_mark(&turn_key) {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }

                let mut wait_busy = 0u32;
                while mcp_server::has_pending_job()
                    && wait_busy < 60
                    && !cancel.load(Ordering::SeqCst)
                    && is_current_generation(my_gen)
                {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    wait_busy += 1;
                }
                if cancel.load(Ordering::SeqCst) || !is_current_generation(my_gen) {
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
                                    "turn_reply_failed (no_auto_retry): thread_id={}, turn_id={}, err={}",
                                    thread_id, turn_id, e
                                ),
                            );
                            update_status_for_gen(&app, my_gen, |s| {
                                s.last_message = Some(format!("返答取得失敗（自動再送なし）: {}", e));
                            });
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            continue;
                        }
                    };
                if cancel.load(Ordering::SeqCst) || !is_current_generation(my_gen) {
                    break;
                }

                let parsed_reply =
                    parse_push_turn_reply(&reply_text, is_moderator, &available_targets);
                let speech_source =
                    strip_trailing_choice_block_for_speech(&parsed_reply.clean_body);

                let segments = split_reply_emotion_segments(&speech_source);
                let mut audio_segments_json: Vec<Value> = Vec::new();
                let mut total_wav_bytes: usize = 0;
                let mut total_wav_ms: u64 = 0;
                for (emo, seg_txt) in &segments {
                    if cancel.load(Ordering::SeqCst) || !is_current_generation(my_gen) {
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

                // 会場切替・退出後または発言権限の降格後は旧会場・無権限の遅延応答や音声を絶対に送信しない
                if !can_post_turn_with_state(&current_approval_shared, my_gen, &cancel) {
                    if cancel.load(Ordering::SeqCst) || !is_current_generation(my_gen) {
                        break;
                    }
                    continue;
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

                if let Err(e) = call_stage_mcp_tool(&target, "board_post", post_args, 20).await {
                    let safe_err = sanitize_error_without_token(&e, &target.auth_token);
                    crate::append_recovery_log(
                        &app,
                        "stage_push",
                        &format!(
                            "board_post failed (no_auto_retry): thread_id={}, turn_id={}, err={}",
                            thread_id, turn_id, safe_err
                        ),
                    );
                    if classify_stage_error_action(&safe_err) == StageErrorAction::StopPermanent {
                        loop_stop = Some((
                            classify_permanent_error_phase(&safe_err),
                            StageApprovalState::Revoked,
                            safe_err,
                        ));
                        break;
                    }
                }
            }
            Err(e) => {
                let safe_err = sanitize_error_without_token(&e, &target.auth_token);
                if classify_stage_error_action(&safe_err) == StageErrorAction::StopPermanent {
                    loop_stop = Some((
                        classify_permanent_error_phase(&safe_err),
                        StageApprovalState::Revoked,
                        safe_err,
                    ));
                    break;
                }
                consecutive_transient_errors += 1;
                if !target.is_remote && consecutive_transient_errors >= 3 {
                    loop_stop = Some(("error", approval_state, safe_err));
                    break;
                }
                let backoff_secs = (1u64 << consecutive_transient_errors.min(4)).min(15);
                update_status_for_gen(&app, my_gen, |s| {
                    s.last_message = Some(format!(
                        "一時的な通信断を検知。{}秒後に自動復帰を試みます…",
                        backoff_secs
                    ));
                });
                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
            }
        }
    }

    cancel.store(true, Ordering::SeqCst);
    hb_task.abort();

    if is_current_generation(my_gen) {
        let stop_from_hb = hb_stop_info.lock().ok().and_then(|mut g| g.take());
        if let Some((ph, st, msg)) = loop_stop.or(stop_from_hb) {
            finalize_push_exit_for_gen(&app, my_gen, mascot_hidden, ph, st, &msg);
        } else {
            finalize_push_exit_for_gen(
                &app,
                my_gen,
                mascot_hidden,
                "idle",
                StageApprovalState::Idle,
                "push_session_ended",
            );
        }
    }
}

fn finalize_push_exit_for_gen(
    app: &AppHandle,
    my_gen: u64,
    was_hidden: bool,
    phase: &str,
    approval_state: StageApprovalState,
    reason: &str,
) {
    if !is_current_generation(my_gen) {
        return;
    }
    crate::append_recovery_log(
        app,
        "stage_push",
        &format!(
            "finalize_push_exit: gen={}, was_hidden={}, phase={}, reason={}",
            my_gen, was_hidden, phase, reason
        ),
    );
    update_status_for_gen(app, my_gen, |s| {
        s.running = false;
        s.phase = phase.to_string();
        s.approval_state = approval_state.as_str().to_string();
        s.can_post = false;
        s.can_relay = false;
        s.session_id = None;
        s.participant_id = None;
        s.last_message = Some(if phase == "idle" {
            format!("舞台参加を終了しました ({})", reason)
        } else {
            reason.to_string()
        });
    });
    if was_hidden || stage_bridge::is_stage_participating() {
        stage_bridge::force_exit_stage_participation(app, reason);
    }
}

#[tauri::command]
pub async fn start_stage_push_participation(app: AppHandle) -> Result<String, String> {
    start_push_participation(app).await
}

#[tauri::command]
pub async fn stop_stage_push_participation(app: AppHandle) -> Result<Option<bool>, String> {
    let _guard = stage_transition_lock().lock().await;
    Ok(stop_push_participation_internal(&app, "user_requested").await)
}

#[tauri::command]
pub fn get_stage_push_status() -> StagePushStatus {
    get_push_status()
}

#[tauri::command]
pub fn list_stage_venues(app: AppHandle) -> Vec<StageVenuePublic> {
    let Ok(path) = stage_venues_path(&app) else {
        return Vec::new();
    };
    let store = load_stage_venue_store_from(&path);
    store.venues.iter().map(venue_record_to_public).collect()
}

#[tauri::command]
pub fn parse_stage_venue_invite_cmd(raw_text: String) -> ParsedStageVenueInvite {
    parse_stage_venue_invite(&raw_text)
}

#[tauri::command]
pub fn upsert_stage_venue(
    app: AppHandle,
    id: Option<String>,
    name: String,
    url: String,
    token: Option<String>,
) -> Result<StageVenuePublic, String> {
    let path = stage_venues_path(&app)?;
    let mut store = load_stage_venue_store_from(&path);
    let pub_rec = upsert_stage_venue_in_store(
        &mut store,
        id.as_deref(),
        &name,
        &url,
        token.as_deref(),
    )?;
    save_stage_venue_store_to(&path, &store)?;
    Ok(pub_rec)
}

#[tauri::command]
pub fn delete_stage_venue(app: AppHandle, venue_id: String) -> Result<bool, String> {
    let path = stage_venues_path(&app)?;
    let mut store = load_stage_venue_store_from(&path);
    let removed = delete_stage_venue_in_store(&mut store, &venue_id);
    if removed {
        save_stage_venue_store_to(&path, &store)?;
    }
    Ok(removed)
}

#[tauri::command]
pub async fn connect_remote_stage_venue(
    app: AppHandle,
    venue_id: String,
    display_name: Option<String>,
    join_message: Option<String>,
    hide_single_mascot: Option<bool>,
) -> Result<String, String> {
    start_remote_venue_participation(
        app,
        &venue_id,
        display_name,
        join_message,
        hide_single_mascot.unwrap_or(false),
    )
    .await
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

    #[test]
    fn issue163_validates_remote_https_url_and_parses_invite() {
        let (h, p, path) = validate_remote_stage_url("https://stage.example.com/mcp").unwrap();
        assert_eq!(h, "stage.example.com");
        assert_eq!(p, 443);
        assert_eq!(path, "/mcp");

        let (h2, p2, path2) =
            validate_remote_stage_url("https://stage.example.com:8443/v1/mcp").unwrap();
        assert_eq!(h2, "stage.example.com");
        assert_eq!(p2, 8443);
        assert_eq!(path2, "/v1/mcp");

        // http・ユーザー情報埋め込み・ループバックは拒否
        assert!(validate_remote_stage_url("http://stage.example.com/mcp").is_err());
        assert!(validate_remote_stage_url("https://user:pass@stage.example.com/mcp").is_err());
        assert!(validate_remote_stage_url("https://127.0.0.1/mcp").is_err());
        assert!(validate_remote_stage_url("https://localhost/mcp").is_err());

        // 招待文からの自動抽出
        let invite = "会場名: 友人の会場\n接続先: https://stage.example.com/mcp\nAuthorization: Bearer secret_token_1234567890abcdef";
        let parsed = parse_stage_venue_invite(invite);
        assert_eq!(parsed.name.as_deref(), Some("友人の会場"));
        assert_eq!(parsed.url.as_deref(), Some("https://stage.example.com/mcp"));
        assert_eq!(parsed.host.as_deref(), Some("stage.example.com"));
        assert_eq!(
            parsed.token.as_deref(),
            Some("secret_token_1234567890abcdef")
        );
        assert!(parsed.warnings.is_empty());

        // 複数 URL・複数トークンが混在する招待文では /mcp 優先＋誤抽出警告を返す
        let ambiguous = "案内ページ: https://docs.example.com/guide\n接続先: https://stage.example.com/mcp\nBearer token_first_12345678\nBearer token_second_98765432";
        let parsed_amb = parse_stage_venue_invite(ambiguous);
        assert_eq!(parsed_amb.url.as_deref(), Some("https://stage.example.com/mcp"));
        assert_eq!(parsed_amb.host.as_deref(), Some("stage.example.com"));
        assert_eq!(parsed_amb.warnings.len(), 2);
    }

    #[test]
    fn issue163_venue_store_roundtrip_host_change_guard_and_token_masking() {
        let mut store = StageVenueStore::default();
        let pub1 = upsert_stage_venue_in_store(
            &mut store,
            None,
            "友人の会場A",
            "https://venue-a.example.com/mcp",
            Some("tok_alpha_1234567890"),
        )
        .unwrap();
        assert_eq!(pub1.token_masked, "••••••••（設定済み）");
        assert!(!pub1.token_masked.contains("tok_"));
        assert!(!pub1.token_masked.contains("7890"));

        // 同一ホストでの名前変更はトークン空でも許可（既存トークン維持）
        let pub1_renamed = upsert_stage_venue_in_store(
            &mut store,
            Some(&pub1.id),
            "友人の会場A（改）",
            "https://venue-a.example.com/mcp",
            None,
        )
        .unwrap();
        assert_eq!(pub1_renamed.name, "友人の会場A（改）");
        assert_eq!(pub1_renamed.token_masked, "••••••••（設定済み）");

        // 別ホストへ URL を変更する際に新トークン未入力なら拒否（旧トークンの別ホスト漏洩防止）
        let host_change_err = upsert_stage_venue_in_store(
            &mut store,
            Some(&pub1.id),
            "別会場",
            "https://venue-b.example.com/mcp",
            None,
        );
        assert!(host_change_err.is_err());

        // 新トークンを明示すれば別ホスト変更も許可
        let pub1_new = upsert_stage_venue_in_store(
            &mut store,
            Some(&pub1.id),
            "別会場",
            "https://venue-b.example.com/mcp",
            Some("tok_beta_9876543210"),
        )
        .unwrap();
        assert_eq!(pub1_new.host, "venue-b.example.com");
        assert_eq!(pub1_new.token_masked, "••••••••（設定済み）");

        // ファイル保存・読込ラウンドトリップ＆トークンサニタイズ
        let tmp_dir = std::env::temp_dir().join(format!(
            "muse_issue163_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let path = tmp_dir.join("stage_venues.json");
        save_stage_venue_store_to(&path, &store).unwrap();
        let loaded = load_stage_venue_store_from(&path);
        assert_eq!(loaded, store);
        let _ = std::fs::remove_dir_all(&tmp_dir);

        let sanitized = sanitize_error_without_token(
            "failed with Bearer tok_beta_9876543210",
            "tok_beta_9876543210",
        );
        assert!(!sanitized.contains("tok_beta_9876543210"));
        assert!(sanitized.contains("[REDACTED_TOKEN]"));
    }

    #[test]
    fn issue163_classifies_approval_states_and_error_retry_boundaries() {
        // 1. 見学承認（can_post=false, can_relay=false でも observer_approved を検出）
        let (st_obs, _, av_obs, cp_obs, cr_obs) = classify_stage_approval_state(&json!({
            "approval_status": "observer_approved",
            "avatar_needed": true,
            "permissions": { "can_post": false, "can_relay": false, "can_upload_avatar": true }
        }));
        assert_eq!(st_obs, StageApprovalState::ObserverApproved);
        assert_eq!(av_obs, Some(true));
        assert!(!cp_obs && !cr_obs);

        // 2. 発言可能承認
        let (st_spk, _, _, cp_spk, cr_spk) = classify_stage_approval_state(&json!({
            "approval_status": "approved",
            "permissions": { "can_post": true, "can_relay": true }
        }));
        assert_eq!(st_spk, StageApprovalState::SpeakerApproved);
        assert!(cp_spk && cr_spk);

        // 3. 拒否・取消・閉場
        let (st_rej, reason_rej, _, _, _) = classify_stage_approval_state(&json!({
            "approval_status": "rejected",
            "rejection_reason": "定員超過"
        }));
        assert_eq!(st_rej, StageApprovalState::Rejected);
        assert_eq!(reason_rej.as_deref(), Some("定員超過"));

        let (st_rev, _, _, _, _) = classify_stage_approval_state(&json!({
            "approval_status": "revoked"
        }));
        assert_eq!(st_rev, StageApprovalState::Revoked);

        let (st_cls, _, _, _, _) = classify_stage_approval_state(&json!({
            "venue_status": "closed"
        }));
        assert_eq!(st_cls, StageApprovalState::Closed);

        // 4. 既存ローカル版 v0.2 後方互換（approval_status なし）
        let (st_legacy_pending, _, _, _, _) = classify_stage_approval_state(&json!({
            "permissions": { "can_post": false, "can_relay": false }
        }));
        assert_eq!(st_legacy_pending, StageApprovalState::Pending);
        let (st_legacy_ok, _, _, _, _) = classify_stage_approval_state(&json!({
            "permissions": { "can_post": true, "can_relay": false }
        }));
        assert_eq!(st_legacy_ok, StageApprovalState::SpeakerApproved);

        // 5. 再試行境界：一時断は RetryTransient、認証/404/拒否/取消/閉場/世代不一致は StopPermanent
        assert_eq!(
            classify_stage_error_action("外部会場への HTTPS 接続失敗: timed out"),
            StageErrorAction::RetryTransient
        );
        assert_eq!(
            classify_stage_error_action("HTTP 429 エラー (board_wait_for_turn)"),
            StageErrorAction::RetryTransient
        );
        assert_eq!(
            classify_stage_error_action("HTTP 503 エラー (board_heartbeat)"),
            StageErrorAction::RetryTransient
        );
        for perm in [
            "HTTP 400 エラー (board_join)",
            "HTTP 401 エラー (board_join)",
            "HTTP 403 エラー (board_heartbeat)",
            "HTTP 404 エラー (board_wait_for_turn)",
            "HTTP 410 エラー (board_heartbeat)",
            "TOKEN_REVOKED: token expired",
            "GENERATION_MISMATCH: stale generation",
            "VENUE_CLOSED: stage closed",
            "ADMIN_REMOVED: kicked",
            "REDIRECT_BLOCKED: HTTP 302",
        ] {
            assert_eq!(
                classify_stage_error_action(perm),
                StageErrorAction::StopPermanent,
                "expected StopPermanent for {}",
                perm
            );
        }
    }

    #[test]
    fn issue163_codex_hardening_loopback_same_line_tokens_reuse_and_demotion() {
        // 1. reqwest::Url ベースで 127.0.0.0/8・::1・数値ループバック・*.localhost を拒否
        for bad in [
            "https://127.0.0.2/mcp",
            "https://[::1]/mcp",
            "https://2130706433/mcp",
            "https://sub.localhost/mcp",
            "https://0.0.0.0/mcp",
        ] {
            assert!(
                validate_remote_stage_url(bad).is_err(),
                "expected loopback/unspecified URL to be rejected: {}",
                bad
            );
        }

        // 2. 同一行の複数トークン（Bearer + token: 混在）をすべて収集して警告する
        let same_line = "https://stage.example.com/mcp Bearer tok_first_12345678 token: tok_second_98765432";
        let parsed = parse_stage_venue_invite(same_line);
        assert_eq!(parsed.token.as_deref(), Some("tok_first_12345678"));
        assert!(
            parsed.warnings.iter().any(|w| w.contains("複数のトークン候補")),
            "expected multi-token warning, got: {:?}",
            parsed.warnings
        );

        // 3. ホスト変更時は既存トークンと同じ値の再入力も拒否する
        let mut store = StageVenueStore::default();
        let pub1 = upsert_stage_venue_in_store(
            &mut store,
            None,
            "会場A",
            "https://venue-a.example.com/mcp",
            Some("tok_shared_old_123456"),
        )
        .unwrap();
        let reuse_err = upsert_stage_venue_in_store(
            &mut store,
            Some(&pub1.id),
            "会場B",
            "https://venue-b.example.com/mcp",
            Some("tok_shared_old_123456"),
        );
        assert!(reuse_err.is_err());

        // 4. 承認降格（SpeakerApproved -> ObserverApproved / Pending）で投稿ゲートが即座に閉じる
        let gen = NEXT_CONNECTION_GEN.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = push_state_mutex().lock() {
            g.connection_gen = gen;
        }
        let cancel = AtomicBool::new(false);
        let shared = Mutex::new((StageApprovalState::SpeakerApproved, true, true, false));
        assert!(can_post_turn_with_state(&shared, gen, &cancel));

        // 見学へ降格
        if let Ok(mut s) = shared.lock() {
            s.0 = StageApprovalState::ObserverApproved;
            s.1 = false;
            s.2 = false;
        }
        assert!(!can_post_turn_with_state(&shared, gen, &cancel));

        // 保留へ降格
        if let Ok(mut s) = shared.lock() {
            s.0 = StageApprovalState::Pending;
            s.1 = false;
        }
        assert!(!can_post_turn_with_state(&shared, gen, &cancel));

        // 外部理由文のトークン除去
        let safe_reason = sanitize_external_reason(
            Some("rejected for tok_shared_old_123456\nline2".to_string()),
            "tok_shared_old_123456",
        );
        let safe_txt = safe_reason.unwrap_or_default();
        assert!(!safe_txt.contains("tok_shared_old_123456"));
        assert!(safe_txt.contains("[REDACTED_TOKEN]"));
    }
}
