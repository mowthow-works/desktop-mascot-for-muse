//! `conversation_host` — Desktop Mascot 会話モード調停役（`--conversation-host`）＋ 2ch風掲示板 HTTP/SSE サーバー (Issue #110)
//!
//! 設計要点:
//! - 既存 `--speech-host` と同一の単一バイナリ内ヘッドレス共有ホスト方式（Named Mutex 排他・共有ディレクトリ情報ファイル・127.0.0.1 限定・両マスコット不在時自動終了）。
//! - Issue #110（2体伝言リレー）と将来の Issue #89（人間⇔1体音声通話）を「すべての会話は調停役を介する」モデルで統一できるよう、`mode` / `participants` / イベント種別分離 JSONL / SSE＋ビュー分離の最小の器を備える。
//! - Phase 1 スコープ厳守：人間書き込み・音声常時待機・アバター口パク配信・外部公開・自動チャット作成・Prefix なし推測継続・送信不明時自動再送は一切行わない（fail-closed）。

use crate::ipc_sync;
use crate::provider::{self, GEMINI_PROVIDER, MUSE_PROVIDER, ProviderSpec};
use crate::speech_core::shared_speech_data_root;
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch, Notify};
use uuid::Uuid;

pub const PREFIX_TO_GEMINI: &str = "Geminiに返信して";
pub const PREFIX_TO_MUSE: &str = "Museに返信して";
pub const DEFAULT_MAX_ROUNDS: u32 = 5;
pub const MIN_MAX_ROUNDS: u32 = 1;
pub const MAX_MAX_ROUNDS: u32 = 10;

// Phase 2a: 終了理由 8 分類（正本 JSONL・掲示板共通コード）
pub const STOP_REASON_HUMAN_STOP: &str = "human_stop";
pub const STOP_REASON_NO_PREFIX: &str = "no_prefix";
pub const STOP_REASON_MAX_ROUNDS: &str = "max_rounds";
pub const STOP_REASON_SEND_UNCERTAIN: &str = "send_uncertain";
pub const STOP_REASON_RATE_LIMITED: &str = "rate_limited";
pub const STOP_REASON_TIMEOUT: &str = "timeout";
pub const STOP_REASON_LOGIN_REQUIRED: &str = "login_required";
pub const STOP_REASON_HOST_ERROR: &str = "host_error";

const DEFAULT_PACER_MIN_INTERVAL_SECS: u64 = 12;
const DEFAULT_PACER_WINDOW_SECS: u64 = 62;
const DEFAULT_PACER_MAX_PER_WINDOW: usize = 3;
const DEFAULT_SPEECH_TIMEOUT_SECS: u64 = 45;
const DEFAULT_SPEECH_SYNTH_START_SECS: u64 = 15;
const DEFAULT_SPEECH_FIRST_AUDIO_SECS: u64 = 30;
const DEFAULT_SPEECH_PLAYBACK_STALL_SECS: u64 = 12;
const DEFAULT_SPEECH_QUEUE_WAIT_SECS: u64 = 180;
const MASCOT_CONTROL_TIMEOUT_SECS: u64 = 5;

/// 文字数からレス全体の読み上げ安全上限秒数を見積もる（再生が進んでいる間はタイムアウトしない設計と併用）。
pub fn estimate_speech_overall_timeout_secs(char_count: usize) -> u64 {
    (35 + (char_count as u64 + 2) / 3).clamp(45, 360)
}

/// 本文に含まれる `[happy]` 等の感情タグを出現順（重複除去）で抽出する（振り返り再生用 JSONL メタ）。
pub fn extract_emotion_tags(text: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(rel_end) = text[i + 1..].find(']') {
                let candidate = &text[i + 1..i + 1 + rel_end];
                if !candidate.is_empty()
                    && candidate.len() <= 24
                    && candidate
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-')
                {
                    let tag = candidate.to_string();
                    if !tags.contains(&tag) {
                        tags.push(tag);
                    }
                    i += rel_end + 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    tags
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ConversationSpeechConfig {
    #[serde(default = "default_true_bool")]
    pub enabled: bool,
    #[serde(default)]
    pub participants: HashMap<String, bool>,
}

fn default_true_bool() -> bool {
    true
}

impl ConversationSpeechConfig {
    pub fn from_provider_defaults(muse: &ProviderMcpProfile, gemini: &ProviderMcpProfile) -> Self {
        let mut participants = HashMap::new();
        participants.insert("muse".to_string(), muse.default_tts_enabled);
        participants.insert("gemini".to_string(), gemini.default_tts_enabled);
        Self {
            enabled: muse.default_tts_enabled || gemini.default_tts_enabled,
            participants,
        }
    }

    pub fn is_enabled_for(&self, speaker: &str, default_enabled: bool) -> bool {
        if !self.enabled {
            return false;
        }
        self.participants.get(speaker).copied().unwrap_or(default_enabled)
    }
}

const HOST_STARTUP_GRACE_SEC: u64 = 15;
const HOST_IDLE_SHUTDOWN_GRACE_SEC: u64 = 10;
const HOST_WATCHDOG_POLL_MS: u64 = 2000;
const MAX_HTTP_HEADER_BYTES: usize = 32 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 256 * 1024;
const MCP_SEND_TIMEOUT_SECS: u64 = 25;
const MCP_REPLY_POLL_WAIT_SECS: u64 = 15;
const MCP_REPLY_TOTAL_TIMEOUT_SECS: u64 = 300;
const CSRF_PLACEHOLDER: &str = "__CONVERSATION_CSRF_TOKEN__";

static BOARD_HTML_TEMPLATE: &str = include_str!("conversation_ui/index.html");
static BOARD_CSS: &str = include_str!("conversation_ui/style.css");
static BOARD_JS: &str = include_str!("conversation_ui/app.js");

// ==========================================
// 1. 共有パス & ログ
// ==========================================

pub fn conversation_host_info_file_path() -> PathBuf {
    shared_speech_data_root().join("conversation_host.json")
}

pub fn conversations_dir_path() -> PathBuf {
    shared_speech_data_root().join("conversations")
}

pub fn conversation_host_log_path() -> PathBuf {
    shared_speech_data_root()
        .join("logs")
        .join("conversation_host.log")
}

pub fn append_conversation_log(event: &str, detail: &str) {
    let path = conversation_host_log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 512 * 1024 {
            let backup = path.with_extension("log.old");
            let _ = fs::rename(&path, &backup);
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "[{}] [{}] {}", now, event, detail);
        let _ = f.flush();
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ConversationHostInfo {
    pub pid: u32,
    pub port: u16,
    pub csrf_token: String,
    #[serde(default)]
    pub app_version: String,
}

fn generate_random_hex_token() -> String {
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        let fallback = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        return fallback;
    }
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn write_json_atomic<T: Serialize>(path: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create_dir_all error: {}", e))?;
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let body = serde_json::to_string_pretty(val).map_err(|e| format!("serialize error: {}", e))?;
    fs::write(&tmp, body).map_err(|e| format!("write tmp error: {}", e))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename error: {}", e)
    })
}

// ==========================================
// 2. 純粋ロジック：厳密 Prefix パーサー (fail-closed)
// ==========================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayParseOutcome {
    Relay {
        target: String,
        body: String,
        decision: &'static str,
        detected_first_line: String,
    },
    Stop {
        decision: &'static str,
        detail: String,
        detected_first_line: String,
        body: String,
    },
}

/// 1 行目の完全一致だけを合図とし、前後空白・句読点・装飾・引用符・自己宛て・本文空・旧形式はすべて fail-closed で停止する。
pub fn parse_relay_reply(raw_text: &str, speaker: &str) -> RelayParseOutcome {
    let normalized = raw_text.replace("\r\n", "\n").replace('\r', "\n");
    let (first_line, rest) = match normalized.split_once('\n') {
        Some((l1, r)) => (l1, r),
        None => (normalized.as_str(), ""),
    };

    let matched_target = if first_line == PREFIX_TO_GEMINI {
        Some("gemini")
    } else if first_line == PREFIX_TO_MUSE {
        Some("muse")
    } else {
        None
    };

    if let Some(target) = matched_target {
        if target == speaker {
            return RelayParseOutcome::Stop {
                decision: "stop_self_addressed",
                detail: format!(
                    "発言者（{}）と宛先（{}）が同一の自己宛て Prefix のため停止しました",
                    speaker, target
                ),
                detected_first_line: first_line.to_string(),
                body: rest.trim().to_string(),
            };
        }
        let body = rest.trim().to_string();
        if body.is_empty() {
            return RelayParseOutcome::Stop {
                decision: "stop_empty_body",
                detail: "Prefix 行のみで 2 行目以降の本文が空のため停止しました".to_string(),
                detected_first_line: first_line.to_string(),
                body: String::new(),
            };
        }
        let decision = if target == "gemini" {
            "relay_to_gemini"
        } else {
            "relay_to_muse"
        };
        return RelayParseOutcome::Relay {
            target: target.to_string(),
            body,
            decision,
            detected_first_line: first_line.to_string(),
        };
    }

    // 完全一致しなかった場合、曖昧な Prefix 類似文字列かどうかを分類（いずれも必ず停止 = fail-closed）
    let looks_ambiguous = first_line.contains(PREFIX_TO_GEMINI)
        || first_line.contains(PREFIX_TO_MUSE)
        || first_line.to_ascii_lowercase().contains("[[relay:");
    if looks_ambiguous {
        return RelayParseOutcome::Stop {
            decision: "stop_ambiguous_prefix",
            detail: "1行目に空白・句読点・装飾・引用符等を含む曖昧な Prefix のため停止しました"
                .to_string(),
            detected_first_line: first_line.to_string(),
            body: normalized.trim().to_string(),
        };
    }

    RelayParseOutcome::Stop {
        decision: "stop_no_prefix",
        detail: "1行目に有効な返信 Prefix が無いため会話を終了しました".to_string(),
        detected_first_line: first_line.to_string(),
        body: normalized.trim().to_string(),
    }
}

/// 方式 B：各 AI への初回送信時のみ手順説明を同梱し、2 ターン目以降は話者見出し＋本文のみを渡す。
pub fn build_relay_prompt(
    _recipient: &str,
    recipient_name: &str,
    partner: &str,
    partner_name: &str,
    topic: &str,
    incoming_body: Option<&str>,
    is_first_for_recipient: bool,
    round: u32,
    max_rounds: u32,
) -> String {
    let required_prefix = if partner == "gemini" {
        PREFIX_TO_GEMINI
    } else {
        PREFIX_TO_MUSE
    };

    if is_first_for_recipient {
        let mut s = format!(
            "【会話モード開始（{} ⇄ {}・最大{}往復）】\n\
これから {} とお題について会話します。以下のルールを厳守してください。\n\
- 相手（{}）へ続けて返してほしい時だけ、返信の1行目に「{}」とだけ書いてください。\n\
- 1行目は完全一致のみ有効です（前後の空白・句読点・装飾・引用符は付けないでください）。\n\
- 2行目以降に相手へ伝えたい本文を書いてください（感情タグを使う場合も2行目以降に書いてください）。\n\
- 会話を終えたい時は、1行目に Prefix を付けずに締めくくってください（Prefix が無ければ自動終了します）。\n\
\n\
【お題】\n{}",
            recipient_name, partner_name, max_rounds, partner_name, partner_name, required_prefix, topic
        );
        if let Some(body) = incoming_body {
            s.push_str(&format!(
                "\n\n【{}（{}）からの発言（{}/{}往復）】\n{}",
                partner_name, partner, round, max_rounds, body
            ));
        } else {
            s.push_str(&format!(
                "\n\nあなたは先攻です（1/{}往復）。まずはお題について話し始めてください。",
                max_rounds
            ));
        }
        s
    } else {
        let body = incoming_body.unwrap_or(topic);
        format!(
            "【{}（{}）からの返信（{}/{}往復）】\n{}",
            partner_name, partner, round, max_rounds, body
        )
    }
}

// ==========================================
// 3. JSONL 正本ストレージ（イベント種別分離）
// ==========================================

pub fn is_valid_thread_id(id: &str) -> bool {
    let len = id.len();
    (4..=80).contains(&len)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ThreadMeta {
    pub thread_id: String,
    pub mode: String,
    pub participants: Vec<String>,
    pub title: String,
    pub topic: String,
    pub first_speaker: String,
    pub max_rounds: u32,
    pub display_names: HashMap<String, String>,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PostRecord {
    pub seq: u64,
    pub thread_id: String,
    #[serde(default)]
    pub post_id: String,
    pub res_no: u32,
    pub speaker: String,
    pub speaker_name: String,
    pub target: Option<String>,
    #[serde(default)]
    pub reply_to_post_id: Option<String>,
    pub body: String,
    pub raw_text: String,
    #[serde(default)]
    pub emotion_tags: Vec<String>,
    #[serde(default)]
    pub voice_snapshot: Value,
    #[serde(default)]
    pub speech_enabled: bool,
    #[serde(default)]
    pub reply_received_at: String,
    #[serde(default)]
    pub speech_started_at: Option<String>,
    #[serde(default)]
    pub speech_ended_at: Option<String>,
    #[serde(default)]
    pub speech_status: Option<String>,
    #[serde(default)]
    pub speech_reason: Option<String>,
    pub prefix_decision: String,
    pub detected_first_line: String,
    pub round: u32,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StoppedRecord {
    pub reason: String,
    #[serde(default)]
    pub sub_reason: Option<String>,
    #[serde(default)]
    pub possible_sent: bool,
    pub detail: String,
    pub round: u32,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RestoreWarningRecord {
    pub provider: String,
    pub detail: String,
    pub created_at: String,
}

/// Phase 1 の旧終了理由コードも含め、Phase 2a の終了理由 8 分類へ正規化する。
pub fn normalize_stop_reason(raw: &str) -> (&'static str, Option<&'static str>, bool) {
    match raw {
        STOP_REASON_HUMAN_STOP => (STOP_REASON_HUMAN_STOP, None, false),
        STOP_REASON_NO_PREFIX => (STOP_REASON_NO_PREFIX, None, false),
        STOP_REASON_MAX_ROUNDS => (STOP_REASON_MAX_ROUNDS, None, false),
        STOP_REASON_SEND_UNCERTAIN => (STOP_REASON_SEND_UNCERTAIN, None, true),
        STOP_REASON_RATE_LIMITED => (STOP_REASON_RATE_LIMITED, None, false),
        STOP_REASON_TIMEOUT => (STOP_REASON_TIMEOUT, None, true),
        STOP_REASON_LOGIN_REQUIRED => (STOP_REASON_LOGIN_REQUIRED, None, false),
        STOP_REASON_HOST_ERROR => (STOP_REASON_HOST_ERROR, None, false),
        // Phase 1 後方互換マップ
        "user_stopped" => (STOP_REASON_HUMAN_STOP, Some("user_stopped"), false),
        "user_stopped_during_send" => (STOP_REASON_HUMAN_STOP, Some("stopped_during_send"), true),
        "stop_no_prefix" => (STOP_REASON_NO_PREFIX, Some("stop_no_prefix"), false),
        "stop_ambiguous_prefix" => (STOP_REASON_NO_PREFIX, Some("stop_ambiguous_prefix"), false),
        "stop_self_addressed" => (STOP_REASON_NO_PREFIX, Some("stop_self_addressed"), false),
        "stop_empty_body" => (STOP_REASON_NO_PREFIX, Some("stop_empty_body"), false),
        "max_rounds_reached" => (STOP_REASON_MAX_ROUNDS, Some("max_rounds_reached"), false),
        "challenge_blocked" => (STOP_REASON_LOGIN_REQUIRED, Some("challenge_blocked"), false),
        "reply_timeout" => (STOP_REASON_TIMEOUT, Some("reply_timeout"), true),
        "reply_error" => (STOP_REASON_SEND_UNCERTAIN, Some("reply_error"), true),
        "storage_write_failed" => (STOP_REASON_HOST_ERROR, Some("storage_write_failed"), false),
        "host_shutdown" => (STOP_REASON_HOST_ERROR, Some("host_shutdown"), false),
        _ => (STOP_REASON_HOST_ERROR, None, false),
    }
}

/// MCP `*_send_message` のエラー文面から終了理由 8 分類と `possible_sent` を判定する。
pub fn classify_mcp_send_error_text(text: &str) -> (&'static str, bool, Option<&'static str>) {
    let lower = text.to_ascii_lowercase();
    if text.contains("MCP 送信レート上限")
        || text.contains("送信レート上限")
        || text.contains("1分あたり")
        || text.contains("1時間あたり")
        || text.contains("送信間隔")
        || lower.contains("rate_limit")
        || lower.contains("rate limit")
    {
        return (STOP_REASON_RATE_LIMITED, false, Some("mcp_rate_limit"));
    }
    if text.contains("未ログイン")
        || text.contains("ログイン")
        || text.contains("確認画面")
        || text.contains("CAPTCHA")
        || text.contains("チャレンジ")
        || lower.contains("challenge_blocked")
        || lower.contains("login_required")
    {
        return (STOP_REASON_LOGIN_REQUIRED, false, Some("login_or_challenge"));
    }
    if text.contains("タイムアウト") || lower.contains("timeout") {
        return (STOP_REASON_TIMEOUT, true, Some("send_timeout"));
    }
    (STOP_REASON_SEND_UNCERTAIN, true, Some("send_uncertain"))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ThreadSummary {
    pub thread_id: String,
    pub mode: String,
    pub title: String,
    pub topic: String,
    pub max_rounds: u32,
    pub post_count: usize,
    pub completed_rounds: u32,
    pub running: bool,
    pub stop_reason: Option<String>,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ThreadDetail {
    pub meta: ThreadMeta,
    pub posts: Vec<PostRecord>,
    pub stopped: Option<StoppedRecord>,
    #[serde(default)]
    pub restore_warnings: Vec<RestoreWarningRecord>,
}

#[derive(Clone)]
pub struct ConversationStore {
    root_dir: PathBuf,
    write_lock: Arc<Mutex<()>>,
}

impl ConversationStore {
    pub fn new(root_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&root_dir);
        Self {
            root_dir,
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn thread_file_path(&self, thread_id: &str) -> Result<PathBuf, String> {
        if !is_valid_thread_id(thread_id) {
            return Err("invalid thread_id".to_string());
        }
        Ok(self.root_dir.join(format!("{}.jsonl", thread_id)))
    }

    pub fn append_event(&self, thread_id: &str, event: &Value) -> Result<(), String> {
        let path = self.thread_file_path(thread_id)?;
        let _g = self
            .write_lock
            .lock()
            .map_err(|_| "store mutex poisoned".to_string())?;
        fs::create_dir_all(&self.root_dir).map_err(|e| format!("create dir error: {}", e))?;
        let line = serde_json::to_string(event).map_err(|e| format!("json error: {}", e))?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("open jsonl error: {}", e))?;
        writeln!(f, "{}", line).map_err(|e| format!("write jsonl error: {}", e))?;
        f.flush().map_err(|e| format!("flush jsonl error: {}", e))?;
        Ok(())
    }

    pub fn load_thread(&self, thread_id: &str) -> Result<ThreadDetail, String> {
        let path = self.thread_file_path(thread_id)?;
        if !path.is_file() {
            return Err("thread not found".to_string());
        }
        let file = fs::File::open(&path).map_err(|e| format!("open error: {}", e))?;
        let reader = BufReader::new(file);

        let mut meta: Option<ThreadMeta> = None;
        let mut posts: Vec<PostRecord> = Vec::new();
        let mut stopped: Option<StoppedRecord> = None;
        let mut restore_warnings: Vec<RestoreWarningRecord> = Vec::new();

        for (line_idx, line_res) in reader.lines().enumerate() {
            let Ok(line) = line_res else { continue };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                append_conversation_log(
                    "jsonl_corrupt_line",
                    &format!("thread_id={}, line={}", thread_id, line_idx + 1),
                );
                continue;
            };
            let ev_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
            match ev_type {
                "thread_started" => {
                    if let Ok(m) = serde_json::from_value::<ThreadMeta>(val.clone()) {
                        meta = Some(m);
                    }
                }
                "post" => {
                    if let Ok(mut p) = serde_json::from_value::<PostRecord>(val.clone()) {
                        if p.post_id.is_empty() {
                            p.post_id = format!("post_{}_{}", p.thread_id, p.res_no);
                        }
                        if p.reply_received_at.is_empty() {
                            p.reply_received_at = p.created_at.clone();
                        }
                        posts.push(p);
                    }
                }
                "speech_result" => {
                    let target_pid = val.get("post_id").and_then(|v| v.as_str()).unwrap_or("");
                    let target_res = val.get("res_no").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if let Some(post) = posts.iter_mut().find(|p| {
                        (!target_pid.is_empty() && p.post_id == target_pid)
                            || (target_res > 0 && p.res_no == target_res)
                    }) {
                        post.speech_started_at = val
                            .get("speech_started_at")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        post.speech_ended_at = val
                            .get("speech_ended_at")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        post.speech_status = val
                            .get("status")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        post.speech_reason = val
                            .get("reason")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string());
                    }
                }
                "stopped" => {
                    let raw_reason = val
                        .get("reason")
                        .and_then(|v| v.as_str())
                        .unwrap_or(STOP_REASON_HOST_ERROR);
                    let (norm_reason, norm_sub, default_possible) = normalize_stop_reason(raw_reason);
                    let sub_reason = val
                        .get("sub_reason")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| norm_sub.map(|s| s.to_string()));
                    let possible_sent = val
                        .get("possible_sent")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(default_possible);
                    stopped = Some(StoppedRecord {
                        reason: norm_reason.to_string(),
                        sub_reason,
                        possible_sent,
                        detail: val
                            .get("detail")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        round: val.get("round").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                        created_at: val
                            .get("created_at")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    });
                }
                "restore_failed" => {
                    restore_warnings.push(RestoreWarningRecord {
                        provider: val
                            .get("provider")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown")
                            .to_string(),
                        detail: val
                            .get("detail")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        created_at: val
                            .get("created_at")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    });
                }
                _ => {}
            }
        }

        let Some(meta) = meta else {
            return Err("thread_started record missing".to_string());
        };
        Ok(ThreadDetail {
            meta,
            posts,
            stopped,
            restore_warnings,
        })
    }

    pub fn list_threads(&self, active_running_thread_id: Option<&str>) -> Vec<ThreadSummary> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(&self.root_dir) else {
            return out;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_valid_thread_id(stem) {
                continue;
            }
            if let Ok(detail) = self.load_thread(stem) {
                let completed_rounds = detail.posts.iter().map(|p| p.round).max().unwrap_or(0);
                let running = active_running_thread_id == Some(detail.meta.thread_id.as_str());
                out.push(ThreadSummary {
                    thread_id: detail.meta.thread_id,
                    mode: detail.meta.mode,
                    title: detail.meta.title,
                    topic: detail.meta.topic,
                    max_rounds: detail.meta.max_rounds,
                    post_count: detail.posts.len(),
                    completed_rounds,
                    running,
                    stop_reason: detail.stopped.map(|s| s.reason),
                    created_at: detail.meta.created_at,
                });
            }
        }
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        out
    }
}

// ==========================================
// 4. 既存 MCP クライアント層（Transport 抽象）
// ==========================================

#[derive(Clone, Debug, Serialize)]
pub struct ProviderMcpProfile {
    pub provider_key: String,
    pub display_name: String,
    pub avatar_name: String,
    pub tool_prefix: String,
    pub mcp_enabled: bool,
    pub mcp_port: u16,
    #[serde(skip_serializing)]
    pub mcp_auth_token: String,
    pub process_running: bool,
    pub ready: bool,
    pub reason: Option<String>,
    pub default_tts_enabled: bool,
    pub voice_snapshot: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpSendFailure {
    Classified {
        reason: &'static str,
        sub_reason: Option<&'static str>,
        possible_sent: bool,
        detail: String,
    },
    UserStopped,
    UserStoppedDuringSend { target_name: String },
}

async fn wait_for_stop_signal(stop_rx: &mut watch::Receiver<bool>) {
    while !*stop_rx.borrow() {
        if stop_rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpReplyClass {
    Pending,
    Completed(String),
    Error { reason: &'static str, detail: String },
}

/// `*_send_message` の戻りテキストから `job_id: <uuid>` を抽出する。
pub fn extract_mcp_job_id(text: &str) -> Option<String> {
    let idx = text.find("job_id:")?;
    let rest = text[idx + "job_id:".len()..].trim_start();
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if token.len() >= 8 {
        Some(token)
    } else {
        None
    }
}

pub fn classify_mcp_reply_response(text: &str, is_error: bool) -> McpReplyClass {
    if is_error {
        let lower = text.to_ascii_lowercase();
        let reason = if text.contains("[DELIVERY_UNCONFIRMED]")
            || text.contains("[SEND_STALLED_IDLE]")
        {
            STOP_REASON_SEND_UNCERTAIN
        } else if text.contains("確認画面")
            || text.contains("CAPTCHA")
            || text.contains("チャレンジ")
            || text.contains("未ログイン")
            || text.contains("ログイン")
            || lower.contains("challenge")
        {
            STOP_REASON_LOGIN_REQUIRED
        } else if text.contains("タイムアウト") || lower.contains("timeout") {
            STOP_REASON_TIMEOUT
        } else if text.contains("レート上限") || lower.contains("rate_limit") {
            STOP_REASON_RATE_LIMITED
        } else {
            STOP_REASON_SEND_UNCERTAIN
        };
        return McpReplyClass::Error {
            reason,
            detail: text.trim().to_string(),
        };
    }
    let trimmed = text.trim();
    if trimmed.starts_with("status: pending") {
        return McpReplyClass::Pending;
    }
    McpReplyClass::Completed(text.to_string())
}

fn read_provider_profile_from_local_root(
    local_root: &Path,
    exe_dir: Option<&Path>,
    spec: &ProviderSpec,
    process_running: bool,
) -> ProviderMcpProfile {
    let data_dir = provider::resolve_provider_data_dir_from_base(local_root, exe_dir, spec);
    let cfg_path = data_dir.join("gadget_config.json");
    let raw = fs::read_to_string(&cfg_path).ok();
    let parsed: Value = raw
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| json!({}));

    let avatar_name = parsed
        .get("avatar_name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(spec.default_avatar_name)
        .to_string();
    let mcp_enabled = parsed
        .get("mcp_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mcp_port = parsed
        .get("mcp_port")
        .and_then(|v| v.as_u64())
        .map(|p| p as u16)
        .filter(|p| *p >= 1024)
        .unwrap_or(spec.default_mcp_port);
    let mcp_auth_token = parsed
        .get("mcp_auth_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let (ready, reason) = if !process_running {
        (false, Some("マスコット未起動".to_string()))
    } else if !mcp_enabled {
        (false, Some("設定画面で MCP サーバーを有効にしてください".to_string()))
    } else if mcp_auth_token.is_empty() {
        (false, Some("MCP 認証トークン未設定".to_string()))
    } else {
        (true, None)
    };

    let (default_tts_enabled, voice_snapshot) = {
        let setting_path = data_dir.join("avatars").join("setting.json");
        let s_raw = fs::read_to_string(&setting_path).ok();
        let s_val: Value = s_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| json!({}));
        let tts = s_val.get("tts").cloned().unwrap_or_else(|| json!({}));
        let enabled = tts.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
        let snap = json!({
            "enabled": enabled,
            "engine": tts.get("engine").and_then(|v| v.as_str()).unwrap_or("speech_cpp"),
            "voice": tts.get("voice").cloned().unwrap_or(Value::Null),
            "speaker": tts.get("speaker").cloned().unwrap_or(Value::Null),
            "volume": tts.get("volume").and_then(|v| v.as_u64()).unwrap_or(80),
            "speech_model": tts.get("speech_model").cloned().unwrap_or(Value::Null),
            "emotion_marks_enabled": tts.get("emotion_marks_enabled").and_then(|v| v.as_bool()).unwrap_or(true),
            "emotion_expression_intensity": tts.get("emotion_expression_intensity").and_then(|v| v.as_u64()).unwrap_or(100),
            "caption": tts.get("caption").and_then(|v| v.as_str()).unwrap_or(""),
        });
        (enabled, snap)
    };

    ProviderMcpProfile {
        provider_key: spec.key.to_string(),
        display_name: spec.display_name.to_string(),
        avatar_name,
        tool_prefix: spec.mcp_tool_prefix.to_string(),
        mcp_enabled,
        mcp_port,
        mcp_auth_token,
        process_running,
        ready,
        reason,
        default_tts_enabled,
        voice_snapshot,
    }
}

pub fn load_live_provider_profile(spec: &ProviderSpec) -> ProviderMcpProfile {
    let local_root = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let running = ipc_sync::is_provider_instance_running(spec.key);
    read_provider_profile_from_local_root(&local_root, exe_dir.as_deref(), spec, running)
}

async fn read_http_response_raw(stream: &mut TcpStream) -> Result<(u16, HashMap<String, String>, Vec<u8>), String> {
    let mut reader = TokioBufReader::new(stream);
    let mut status_line = String::new();
    let n = reader
        .read_line(&mut status_line)
        .await
        .map_err(|e| format!("read status error: {}", e))?;
    if n == 0 {
        return Err("connection closed before status line".to_string());
    }
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("invalid HTTP status line: {}", status_line.trim()))?;

    let mut headers = HashMap::new();
    let mut total_head = status_line.len();
    loop {
        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .await
            .map_err(|e| format!("read header error: {}", e))?;
        if bytes == 0 {
            break;
        }
        total_head += bytes;
        if total_head > MAX_HTTP_HEADER_BYTES {
            return Err("response headers too large".to_string());
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let mut body = Vec::new();
    if headers
        .get("transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
    {
        loop {
            let mut size_line = String::new();
            let b = reader
                .read_line(&mut size_line)
                .await
                .map_err(|e| format!("chunk size read error: {}", e))?;
            if b == 0 {
                break;
            }
            let size_hex = size_line.trim().split(';').next().unwrap_or("0");
            let chunk_len = usize::from_str_radix(size_hex, 16)
                .map_err(|_| format!("invalid chunk size: {}", size_hex))?;
            if chunk_len == 0 {
                break;
            }
            let mut chunk = vec![0u8; chunk_len];
            reader
                .read_exact(&mut chunk)
                .await
                .map_err(|e| format!("chunk body read error: {}", e))?;
            body.extend_from_slice(&chunk);
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf).await;
        }
    } else if let Some(cl_str) = headers.get("content-length") {
        let cl = cl_str
            .trim()
            .parse::<usize>()
            .map_err(|_| "invalid content-length".to_string())?;
        if cl > 0 {
            body.resize(cl, 0);
            reader
                .read_exact(&mut body)
                .await
                .map_err(|e| format!("body read error: {}", e))?;
        }
    } else {
        let _ = reader.read_to_end(&mut body).await;
    }

    Ok((status_code, headers, body))
}

async fn post_mcp_jsonrpc(
    port: u16,
    token: &str,
    session_id: Option<&str>,
    payload: &Value,
    timeout: Duration,
) -> Result<(u16, HashMap<String, String>, Value), String> {
    let addr = format!("127.0.0.1:{}", port);
    let body_bytes = serde_json::to_vec(payload).map_err(|e| format!("json error: {}", e))?;
    let mut req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        port,
        token,
        body_bytes.len()
    );
    if let Some(sid) = session_id {
        req.push_str(&format!("Mcp-Session-Id: {}\r\n", sid));
    }
    req.push_str("\r\n");

    let fut = async {
        let mut stream = TcpStream::connect(&addr)
            .await
            .map_err(|e| format!("MCP connect {} failed: {}", addr, e))?;
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("write head error: {}", e))?;
        stream
            .write_all(&body_bytes)
            .await
            .map_err(|e| format!("write body error: {}", e))?;
        stream
            .flush()
            .await
            .map_err(|e| format!("flush error: {}", e))?;
        let (code, headers, resp_body) = read_http_response_raw(&mut stream).await?;
        let json_val: Value = serde_json::from_slice(&resp_body).map_err(|e| {
            format!(
                "invalid MCP JSON (status {}): {} ({})",
                code,
                e,
                String::from_utf8_lossy(&resp_body).chars().take(160).collect::<String>()
            )
        })?;
        Ok((code, headers, json_val))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("MCP request timeout ({}s)", timeout.as_secs()))?
}

fn parse_mcp_tool_result(rpc_val: &Value) -> Result<(String, bool), String> {
    if let Some(err) = rpc_val.get("error") {
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("JSON-RPC error");
        return Err(msg.to_string());
    }
    let result = rpc_val
        .get("result")
        .ok_or_else(|| "MCP response missing result".to_string())?;
    let is_error = result
        .get("isError")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let text = result
        .get("content")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("text"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok((text, is_error))
}

/// 各マスコットプロセスの認証済み内部エンドポイント（`/internal/conversation/*`）へ JSON POST する。
async fn post_internal_conversation(
    profile: &ProviderMcpProfile,
    path: &str,
    payload: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    let addr = format!("127.0.0.1:{}", profile.mcp_port);
    let body_bytes = serde_json::to_vec(payload).map_err(|e| format!("json error: {}", e))?;
    let req = format!(
        "POST {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        path,
        profile.mcp_port,
        profile.mcp_auth_token,
        body_bytes.len()
    );

    let fut = async {
        let mut stream = TcpStream::connect(&addr)
            .await
            .map_err(|e| format!("connect {} failed: {}", addr, e))?;
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("write head error: {}", e))?;
        stream
            .write_all(&body_bytes)
            .await
            .map_err(|e| format!("write body error: {}", e))?;
        stream
            .flush()
            .await
            .map_err(|e| format!("flush error: {}", e))?;
        let (code, _, resp_body) = read_http_response_raw(&mut stream).await?;
        let val: Value = serde_json::from_slice(&resp_body).unwrap_or_else(|_| {
            json!({
                "ok": code == 200,
                "error": String::from_utf8_lossy(&resp_body).trim().to_string()
            })
        });
        if code != 200 || !val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
            let err_msg = val
                .get("error")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("HTTP {}", code));
            return Err(err_msg);
        }
        Ok(val)
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("{} timeout ({}s)", path, timeout.as_secs()))?
}

/// 既存 MCP（`*_send_message` / `*_get_reply`）経由で 1 ターン分の送信と返信取得を行う。
/// 送信結果が不明・失敗した場合は絶対に自動再送せず 8 分類で即エラーを返す。
pub async fn send_and_get_reply_via_mcp(
    profile: &ProviderMcpProfile,
    prompt_text: &str,
    mut stop_rx: watch::Receiver<bool>,
) -> Result<String, McpSendFailure> {
    if *stop_rx.borrow() {
        return Err(McpSendFailure::UserStopped);
    }

    let send_tool = format!("{}_send_message", profile.tool_prefix);
    let reply_tool = format!("{}_get_reply", profile.tool_prefix);

    // 1. initialize（軽量・セッションID取得。待機中も停止信号を即座に反映）
    let init_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "desktop-mascot-conversation-host", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    let init_fut = post_mcp_jsonrpc(
        profile.mcp_port,
        &profile.mcp_auth_token,
        None,
        &init_payload,
        Duration::from_secs(10),
    );
    let init_res = tokio::select! {
        biased;
        _ = wait_for_stop_signal(&mut stop_rx) => {
            return Err(McpSendFailure::UserStopped);
        }
        res = init_fut => res,
    };
    let (init_code, init_headers, _) = init_res.map_err(|e| {
        let is_timeout = e.to_ascii_lowercase().contains("timeout");
        McpSendFailure::Classified {
            reason: if is_timeout { STOP_REASON_TIMEOUT } else { STOP_REASON_HOST_ERROR },
            sub_reason: Some("mcp_init_failed"),
            possible_sent: false,
            detail: format!("MCP 初期化失敗（未送信）: {}", e),
        }
    })?;
    if init_code != 200 {
        return Err(McpSendFailure::Classified {
            reason: STOP_REASON_HOST_ERROR,
            sub_reason: Some("mcp_init_http_error"),
            possible_sent: false,
            detail: format!("MCP 初期化エラー HTTP {}（未送信）", init_code),
        });
    }
    let session_id = init_headers.get("mcp-session-id").cloned();

    if *stop_rx.borrow() {
        return Err(McpSendFailure::UserStopped);
    }

    // 2. 送信実行（1回のみ。タイムアウトや不明エラーでも絶対に再送しない。送信中の停止は「送信済みの可能性あり」と区別）
    let send_payload = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": send_tool,
            "arguments": { "text": prompt_text }
        }
    });
    let send_fut = post_mcp_jsonrpc(
        profile.mcp_port,
        &profile.mcp_auth_token,
        session_id.as_deref(),
        &send_payload,
        Duration::from_secs(MCP_SEND_TIMEOUT_SECS),
    );
    let send_res = tokio::select! {
        biased;
        _ = wait_for_stop_signal(&mut stop_rx) => {
            return Err(McpSendFailure::UserStoppedDuringSend {
                target_name: profile.display_name.clone(),
            });
        }
        res = send_fut => res,
    };
    let (send_code, _, send_rpc) = send_res.map_err(|e| {
        let is_timeout = e.to_ascii_lowercase().contains("timeout");
        McpSendFailure::Classified {
            reason: if is_timeout {
                STOP_REASON_TIMEOUT
            } else {
                STOP_REASON_SEND_UNCERTAIN
            },
            sub_reason: Some(if is_timeout { "send_timeout" } else { "send_io_error" }),
            possible_sent: true,
            detail: format!("送信結果不明のため自動再送せず停止しました: {}", e),
        }
    })?;

    if send_code != 200 {
        return Err(McpSendFailure::Classified {
            reason: STOP_REASON_SEND_UNCERTAIN,
            sub_reason: Some("send_http_error"),
            possible_sent: true,
            detail: format!(
                "送信応答異常（HTTP {}）のため自動再送せず停止しました",
                send_code
            ),
        });
    }

    let (send_text, send_is_err) = parse_mcp_tool_result(&send_rpc).map_err(|e| {
        McpSendFailure::Classified {
            reason: STOP_REASON_SEND_UNCERTAIN,
            sub_reason: Some("send_parse_error"),
            possible_sent: true,
            detail: format!("送信結果解析不能のため自動再送せず停止しました: {}", e),
        }
    })?;
    if send_is_err {
        let (reason, possible_sent, sub_reason) = classify_mcp_send_error_text(&send_text);
        let prefix = if reason == STOP_REASON_RATE_LIMITED {
            "MCP 送信レート上限に達したため自動再送せず停止しました: "
        } else if reason == STOP_REASON_LOGIN_REQUIRED {
            "ログインまたは確認画面が必要なため停止しました: "
        } else {
            "送信エラーのため自動再送せず停止しました: "
        };
        return Err(McpSendFailure::Classified {
            reason,
            sub_reason,
            possible_sent,
            detail: format!("{}{}", prefix, send_text.trim()),
        });
    }

    let Some(job_id) = extract_mcp_job_id(&send_text) else {
        return Err(McpSendFailure::Classified {
            reason: STOP_REASON_SEND_UNCERTAIN,
            sub_reason: Some("missing_job_id"),
            possible_sent: true,
            detail: format!(
                "送信応答から job_id を確認できないため自動再送せず停止しました: {}",
                send_text.chars().take(120).collect::<String>()
            ),
        });
    };

    // 3. 返信取得ループ（同一 job_id のみ参照。*_send_message は絶対に再実行しない）
    let started = Instant::now();
    let mut rpc_id: u64 = 3;
    loop {
        if *stop_rx.borrow() {
            return Err(McpSendFailure::UserStopped);
        }
        if started.elapsed() >= Duration::from_secs(MCP_REPLY_TOTAL_TIMEOUT_SECS) {
            return Err(McpSendFailure::Classified {
                reason: STOP_REASON_TIMEOUT,
                sub_reason: Some("reply_timeout"),
                possible_sent: true,
                detail: format!(
                    "{} からの返信待ちが {} 秒を超過したため停止しました",
                    profile.display_name, MCP_REPLY_TOTAL_TIMEOUT_SECS
                ),
            });
        }

        let remaining = Duration::from_secs(MCP_REPLY_TOTAL_TIMEOUT_SECS)
            .saturating_sub(started.elapsed());
        let wait_sec = remaining.as_secs().clamp(1, MCP_REPLY_POLL_WAIT_SECS);
        let reply_payload = json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "method": "tools/call",
            "params": {
                "name": reply_tool,
                "arguments": {
                    "job_id": job_id,
                    "wait_seconds": wait_sec
                }
            }
        });
        rpc_id += 1;

        let req_fut = post_mcp_jsonrpc(
            profile.mcp_port,
            &profile.mcp_auth_token,
            session_id.as_deref(),
            &reply_payload,
            Duration::from_secs(wait_sec + 15),
        );

        let reply_res = tokio::select! {
            biased;
            _ = wait_for_stop_signal(&mut stop_rx) => {
                return Err(McpSendFailure::UserStopped);
            }
            res = req_fut => res,
        };

        let (code, _, rpc_val) = reply_res.map_err(|e| {
            let is_timeout = e.to_ascii_lowercase().contains("timeout");
            McpSendFailure::Classified {
                reason: if is_timeout {
                    STOP_REASON_TIMEOUT
                } else {
                    STOP_REASON_SEND_UNCERTAIN
                },
                sub_reason: Some("reply_io_error"),
                possible_sent: true,
                detail: format!("返信取得中の通信エラーのため停止しました: {}", e),
            }
        })?;
        if code != 200 {
            return Err(McpSendFailure::Classified {
                reason: STOP_REASON_SEND_UNCERTAIN,
                sub_reason: Some("reply_http_error"),
                possible_sent: true,
                detail: format!("返信取得 HTTP {}", code),
            });
        }

        let (reply_text, is_err) = parse_mcp_tool_result(&rpc_val).map_err(|e| {
            McpSendFailure::Classified {
                reason: STOP_REASON_SEND_UNCERTAIN,
                sub_reason: Some("reply_parse_error"),
                possible_sent: true,
                detail: e,
            }
        })?;

        match classify_mcp_reply_response(&reply_text, is_err) {
            McpReplyClass::Pending => continue,
            McpReplyClass::Completed(text) => return Ok(text),
            McpReplyClass::Error { reason, detail } => {
                // send_message 成功後の返信取得フェーズのため、エラー種別によらず送信済み（possible_sent: true）として記録する
                return Err(McpSendFailure::Classified {
                    reason,
                    sub_reason: Some("reply_tool_error"),
                    possible_sent: true,
                    detail,
                });
            }
        }
    }
}

// ==========================================
// 5. リレー調停オーケストレーター（直列化・レート制御・復元・音声キュー）
// ==========================================

#[derive(Clone, Copy, Debug)]
pub struct RatePacerConfig {
    pub min_interval: Duration,
    pub window: Duration,
    pub max_per_window: usize,
}

impl RatePacerConfig {
    pub fn production() -> Self {
        Self {
            min_interval: Duration::from_secs(DEFAULT_PACER_MIN_INTERVAL_SECS),
            window: Duration::from_secs(DEFAULT_PACER_WINDOW_SECS),
            max_per_window: DEFAULT_PACER_MAX_PER_WINDOW,
        }
    }

    pub fn disabled_for_test() -> Self {
        Self {
            min_interval: Duration::from_millis(0),
            window: Duration::from_millis(0),
            max_per_window: 1000,
        }
    }
}

#[derive(Default)]
struct ProviderRatePacer {
    history: HashMap<String, VecDeque<Instant>>,
}

impl ProviderRatePacer {
    fn compute_wait(&mut self, provider: &str, now: Instant, cfg: RatePacerConfig) -> Duration {
        let queue = self.history.entry(provider.to_string()).or_default();
        if !cfg.window.is_zero() {
            while let Some(&front) = queue.front() {
                if now.saturating_duration_since(front) >= cfg.window {
                    queue.pop_front();
                } else {
                    break;
                }
            }
        }
        let mut wait = Duration::ZERO;
        if !cfg.min_interval.is_zero() {
            if let Some(&last) = queue.back() {
                let elapsed = now.saturating_duration_since(last);
                if elapsed < cfg.min_interval {
                    wait = wait.max(cfg.min_interval - elapsed);
                }
            }
        }
        if !cfg.window.is_zero() && cfg.max_per_window > 0 && queue.len() >= cfg.max_per_window {
            let idx = queue.len() - cfg.max_per_window;
            if let Some(&anchor) = queue.get(idx) {
                let elapsed = now.saturating_duration_since(anchor);
                if elapsed < cfg.window {
                    wait = wait.max(cfg.window - elapsed);
                }
            }
        }
        wait
    }

    fn record_send(&mut self, provider: &str, now: Instant) {
        let queue = self.history.entry(provider.to_string()).or_default();
        queue.push_back(now);
        while queue.len() > 16 {
            queue.pop_front();
        }
    }
}

#[derive(Clone, Debug)]
struct SpeechQueueItem {
    speech_id: String,
    post_id: String,
    res_no: u32,
    speaker: String,
    profile: ProviderMcpProfile,
    body: String,
    enqueued_at: Instant,
}

#[derive(Default)]
struct SpeechQueueState {
    queue: VecDeque<SpeechQueueItem>,
    in_flight: Option<(u32, String, ProviderMcpProfile)>,
    closed: bool,
    cancelled: bool,
}

impl SpeechQueueState {
    fn pending_count(&self) -> usize {
        self.queue.len() + if self.in_flight.is_some() { 1 } else { 0 }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct RuntimeSnapshot {
    pub running: bool,
    pub thread_id: Option<String>,
    pub active_speaker: Option<String>,
    pub phase: String,
    pub current_round: u32,
    pub max_rounds: u32,
    pub last_stop_reason: Option<String>,
    pub cooldown_remaining_secs: Option<u64>,
    pub speaking_res_no: Option<u32>,
    pub speaking_speaker: Option<String>,
    pub speech_queue_len: usize,
    pub restore_warnings: Vec<RestoreWarningRecord>,
}

impl Default for RuntimeSnapshot {
    fn default() -> Self {
        Self {
            running: false,
            thread_id: None,
            active_speaker: None,
            phase: "idle".to_string(),
            current_round: 0,
            max_rounds: DEFAULT_MAX_ROUNDS,
            last_stop_reason: None,
            cooldown_remaining_secs: None,
            speaking_res_no: None,
            speaking_speaker: None,
            speech_queue_len: 0,
            restore_warnings: Vec::new(),
        }
    }
}

const HOST_HEALTH_SERVICE_ID: &str = "desktop-mascot-conversation-host";

#[derive(Clone)]
pub struct ConversationCoordinator {
    pub store: ConversationStore,
    runtime: Arc<Mutex<RuntimeSnapshot>>,
    stop_tx: Arc<Mutex<Option<watch::Sender<bool>>>>,
    stop_reason_override: Arc<Mutex<Option<(String, Option<String>, String)>>>,
    active_task: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
    active_profiles: Arc<Mutex<Option<(ProviderMcpProfile, ProviderMcpProfile)>>>,
    pacer: Arc<Mutex<ProviderRatePacer>>,
    pacer_config: RatePacerConfig,
    enable_mascot_hooks: bool,
    board_mode_active: Arc<AtomicBool>,
    speech_timeout: Duration,
    sse_tx: broadcast::Sender<String>,
    active_thread_seq: Arc<AtomicU64>,
    profile_loader: Arc<dyn Fn() -> (ProviderMcpProfile, ProviderMcpProfile) + Send + Sync>,
}

impl ConversationCoordinator {
    pub fn new_live(store: ConversationStore) -> Arc<Self> {
        let loader = Arc::new(|| {
            (
                load_live_provider_profile(&MUSE_PROVIDER),
                load_live_provider_profile(&GEMINI_PROVIDER),
            )
        });
        Self::with_options(
            store,
            loader,
            RatePacerConfig::production(),
            true,
            Duration::from_secs(DEFAULT_SPEECH_TIMEOUT_SECS),
        )
    }

    pub fn with_profile_loader(
        store: ConversationStore,
        profile_loader: Arc<dyn Fn() -> (ProviderMcpProfile, ProviderMcpProfile) + Send + Sync>,
    ) -> Arc<Self> {
        Self::with_options(
            store,
            profile_loader,
            RatePacerConfig::disabled_for_test(),
            false,
            Duration::from_secs(DEFAULT_SPEECH_TIMEOUT_SECS),
        )
    }

    pub fn with_options(
        store: ConversationStore,
        profile_loader: Arc<dyn Fn() -> (ProviderMcpProfile, ProviderMcpProfile) + Send + Sync>,
        pacer_config: RatePacerConfig,
        enable_mascot_hooks: bool,
        speech_timeout: Duration,
    ) -> Arc<Self> {
        let (sse_tx, _) = broadcast::channel(128);
        Arc::new(Self {
            store,
            runtime: Arc::new(Mutex::new(RuntimeSnapshot::default())),
            stop_tx: Arc::new(Mutex::new(None)),
            stop_reason_override: Arc::new(Mutex::new(None)),
            active_task: Arc::new(Mutex::new(None)),
            active_profiles: Arc::new(Mutex::new(None)),
            pacer: Arc::new(Mutex::new(ProviderRatePacer::default())),
            pacer_config,
            enable_mascot_hooks,
            board_mode_active: Arc::new(AtomicBool::new(false)),
            speech_timeout,
            sse_tx,
            active_thread_seq: Arc::new(AtomicU64::new(0)),
            profile_loader,
        })
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<String> {
        self.sse_tx.subscribe()
    }

    fn emit_sse(&self, payload: &Value) {
        if let Ok(s) = serde_json::to_string(payload) {
            let _ = self.sse_tx.send(s);
        }
    }

    fn next_seq(&self) -> u64 {
        self.active_thread_seq.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn append_event_logged(&self, thread_id: &str, ev: &Value, context: &str) -> Result<(), String> {
        self.store.append_event(thread_id, ev).map_err(|e| {
            append_conversation_log(
                "jsonl_write_error",
                &format!("thread_id={}, context={}, error={}", thread_id, context, e),
            );
            e
        })
    }

    fn resolve_stop_reason(
        &self,
        default_reason: &str,
        default_sub_reason: Option<&str>,
        default_detail: &str,
        during_send_note: Option<&str>,
    ) -> (String, Option<String>, String) {
        let override_tuple = self
            .stop_reason_override
            .lock()
            .ok()
            .and_then(|g| g.clone());
        match override_tuple {
            Some((r, sub, mut d)) => {
                if let Some(note) = during_send_note {
                    d.push_str("（");
                    d.push_str(note);
                    d.push_str("）");
                }
                (r, sub, d)
            }
            None => (
                default_reason.to_string(),
                default_sub_reason.map(|s| s.to_string()),
                default_detail.to_string(),
            ),
        }
    }

    pub fn is_running(&self) -> bool {
        self.runtime.lock().map(|r| r.running).unwrap_or(false)
    }

    pub fn status_json(&self) -> Value {
        let (muse, gemini) = (self.profile_loader)();
        let snap = self
            .runtime
            .lock()
            .map(|r| r.clone())
            .unwrap_or_default();
        json!({
            "running": snap.running,
            "thread_id": snap.thread_id,
            "active_speaker": snap.active_speaker,
            "phase": snap.phase,
            "current_round": snap.current_round,
            "max_rounds": snap.max_rounds,
            "last_stop_reason": snap.last_stop_reason,
            "cooldown_remaining_secs": snap.cooldown_remaining_secs,
            "speaking_res_no": snap.speaking_res_no,
            "speaking_speaker": snap.speaking_speaker,
            "speech_queue_len": snap.speech_queue_len,
            "restore_warnings": snap.restore_warnings,
            "board_mode_active": self.board_mode_active.load(Ordering::Acquire),
            "providers": {
                "muse": muse,
                "gemini": gemini,
            }
        })
    }

    pub fn list_threads(&self) -> Vec<ThreadSummary> {
        let active_tid = self.runtime.lock().ok().and_then(|r| {
            if r.running {
                r.thread_id.clone()
            } else {
                None
            }
        });
        self.store.list_threads(active_tid.as_deref())
    }

    pub fn request_stop(&self, reason_tag: &str) -> bool {
        append_conversation_log("stop_requested", &format!("reason={}", reason_tag));
        if reason_tag == "host_shutdown" {
            if let Ok(mut ov) = self.stop_reason_override.lock() {
                *ov = Some((
                    STOP_REASON_HOST_ERROR.to_string(),
                    Some("host_shutdown".to_string()),
                    "両マスコット終了に伴い会話ホストを終了しました".to_string(),
                ));
            }
        }
        if let Ok(guard) = self.stop_tx.lock() {
            if let Some(ref tx) = *guard {
                let _ = tx.send(true);
                return true;
            }
        }
        false
    }

    async fn enter_mascot_conversation_mode(
        &self,
        thread_id: &str,
        muse_prof: &ProviderMcpProfile,
        gemini_prof: &ProviderMcpProfile,
    ) {
        if !self.enable_mascot_hooks {
            return;
        }
        for prof in [muse_prof, gemini_prof] {
            if let Err(e) = post_internal_conversation(
                prof,
                "/internal/conversation/enter",
                &json!({ "thread_id": thread_id }),
                Duration::from_secs(MASCOT_CONTROL_TIMEOUT_SECS),
            )
            .await
            {
                append_conversation_log(
                    "mascot_enter_failed",
                    &format!("thread_id={}, provider={}, error={}", thread_id, prof.provider_key, e),
                );
            }
        }
    }

    async fn exit_mascot_conversation_mode(
        &self,
        thread_id: &str,
        reason: &str,
        muse_prof: &ProviderMcpProfile,
        gemini_prof: &ProviderMcpProfile,
    ) {
        if !self.enable_mascot_hooks {
            return;
        }
        for prof in [muse_prof, gemini_prof] {
            if let Err(e) = post_internal_conversation(
                prof,
                "/internal/conversation/exit",
                &json!({ "thread_id": thread_id, "reason": reason }),
                Duration::from_secs(MASCOT_CONTROL_TIMEOUT_SECS),
            )
            .await
            {
                let detail = format!(
                    "{}（{}）の単体マスコット表示復元に失敗しました: {}",
                    prof.display_name, prof.avatar_name, e
                );
                let now_str = Local::now().to_rfc3339();
                append_conversation_log(
                    "mascot_restore_failed",
                    &format!("thread_id={}, provider={}, detail={}", thread_id, prof.provider_key, detail),
                );
                let warn_rec = RestoreWarningRecord {
                    provider: prof.provider_key.clone(),
                    detail: detail.clone(),
                    created_at: now_str.clone(),
                };
                if let Ok(mut rt) = self.runtime.lock() {
                    rt.restore_warnings.push(warn_rec);
                }
                let warn_ev = json!({
                    "type": "restore_failed",
                    "seq": self.next_seq(),
                    "thread_id": thread_id,
                    "provider": prof.provider_key,
                    "detail": detail,
                    "created_at": now_str,
                });
                let _ = self.append_event_logged(thread_id, &warn_ev, "restore_failed");
                self.emit_sse(&warn_ev);
            }
        }
    }

    /// 会話モード開始（掲示板を開いた時点）：両マスコットを単体非表示（格納）にする。
    pub async fn enter_board_mode(&self) {
        self.board_mode_active.store(true, Ordering::Release);
        let (muse_prof, gemini_prof) = (self.profile_loader)();
        if let Ok(mut profs) = self.active_profiles.lock() {
            if profs.is_none() {
                *profs = Some((muse_prof.clone(), gemini_prof.clone()));
            }
        }
        self.enter_mascot_conversation_mode("board_mode", &muse_prof, &gemini_prof)
            .await;
        append_conversation_log("board_mode_entered", "stowed_single_mascots=true");
        self.emit_sse(&json!({
            "type": "mode_changed",
            "board_mode_active": true,
            "created_at": Local::now().to_rfc3339(),
        }));
    }

    /// 会話モード終了（マスコットを戻すボタン等）：進行中リレーがあれば停止し、両マスコットを単体表示へ確実に復元する。
    pub async fn exit_board_mode(&self, reason: &str) {
        self.exit_board_mode_with_timeout(reason, Duration::from_secs(3))
            .await;
    }

    pub async fn exit_board_mode_with_timeout(&self, reason: &str, wait_timeout: Duration) {
        self.board_mode_active.store(false, Ordering::Release);
        if self.is_running() {
            if let Ok(mut ov) = self.stop_reason_override.lock() {
                *ov = Some((
                    STOP_REASON_HUMAN_STOP.to_string(),
                    Some("board_mode_exit".to_string()),
                    "会話モード終了により会話を停止しました".to_string(),
                ));
            }
            self.request_stop("board_mode_exit");
            let handle_opt = self.active_task.lock().ok().and_then(|mut g| g.take());
            if let Some(handle) = handle_opt {
                let abort_h = handle.abort_handle();
                if tokio::time::timeout(wait_timeout, handle).await.is_err() {
                    abort_h.abort();
                    append_conversation_log(
                        "board_mode_exit_flush_timeout",
                        &format!("timeout_ms={}", wait_timeout.as_millis()),
                    );
                }
            }
        }

        // リレータスクが最終イベントを書き切る前に abort された場合は同期的に stopped / thread_ended を補完する
        let leftover = self.runtime.lock().ok().and_then(|mut rt| {
            if rt.running {
                let tid = rt.thread_id.clone();
                let round = rt.current_round;
                rt.running = false;
                rt.active_speaker = None;
                rt.phase = "idle".to_string();
                rt.cooldown_remaining_secs = None;
                rt.speaking_res_no = None;
                rt.speaking_speaker = None;
                rt.speech_queue_len = 0;
                rt.last_stop_reason = Some(STOP_REASON_HUMAN_STOP.to_string());
                tid.map(|t| (t, round))
            } else {
                None
            }
        });
        if let Ok(mut stx) = self.stop_tx.lock() {
            *stx = None;
        }
        if let Ok(mut ov) = self.stop_reason_override.lock() {
            *ov = None;
        }

        let (muse_prof, gemini_prof) = (self.profile_loader)();
        let tid_for_exit = leftover
            .as_ref()
            .map(|(t, _)| t.clone())
            .or_else(|| self.runtime.lock().ok().and_then(|r| r.thread_id.clone()))
            .unwrap_or_else(|| "board_mode".to_string());
        self.exit_mascot_conversation_mode(&tid_for_exit, reason, &muse_prof, &gemini_prof)
            .await;

        if let Some((tid, round)) = leftover {
            let detail = "会話モード終了により会話を強制停止しました（最終イベント補完）";
            let stop_ev = json!({
                "type": "stopped",
                "seq": self.next_seq(),
                "thread_id": tid,
                "reason": STOP_REASON_HUMAN_STOP,
                "sub_reason": "board_mode_exit",
                "possible_sent": true,
                "detail": detail,
                "round": round,
                "created_at": Local::now().to_rfc3339(),
            });
            let _ = self.append_event_logged(&tid, &stop_ev, "board_mode_exit_flush_stopped");
            self.emit_sse(&stop_ev);

            let end_ev = json!({
                "type": "thread_ended",
                "seq": self.next_seq(),
                "thread_id": tid,
                "final_reason": STOP_REASON_HUMAN_STOP,
                "sub_reason": "board_mode_exit",
                "possible_sent": true,
                "total_posts": 0,
                "completed_rounds": round,
                "created_at": Local::now().to_rfc3339(),
            });
            let _ = self.append_event_logged(&tid, &end_ev, "board_mode_exit_flush_thread_ended");
            self.emit_sse(&end_ev);
        }

        if let Ok(mut profs) = self.active_profiles.lock() {
            *profs = None;
        }
        append_conversation_log("board_mode_exited", &format!("reason={}", reason));
        self.emit_sse(&json!({
            "type": "mode_changed",
            "board_mode_active": false,
            "reason": reason,
            "created_at": Local::now().to_rfc3339(),
        }));
    }

    /// ホスト終了時に進行中のリレーを停止させ、有界時間内に最終イベント（stopped / thread_ended）が
    /// JSONL へ確実に記録されるまで待機する。タイムアウト時はホスト側で同期的に最終イベントを追記し、
    /// 単体マスコット表示の復元も必ず試行する。
    pub async fn shutdown_and_flush(&self, wait_timeout: Duration) {
        let was_board_mode = self.board_mode_active.swap(false, Ordering::AcqRel);
        self.request_stop("host_shutdown");
        let handle_opt = self.active_task.lock().ok().and_then(|mut g| g.take());
        if let Some(handle) = handle_opt {
            let abort_handle = handle.abort_handle();
            if tokio::time::timeout(wait_timeout, handle).await.is_err() {
                abort_handle.abort();
                append_conversation_log(
                    "host_shutdown_flush_timeout",
                    &format!("timeout_ms={}", wait_timeout.as_millis()),
                );
            }
        }

        // リレータスクが最終イベントを書き切る前に中断された場合は同期的に補完し単体表示も復元する
        let leftover = self.runtime.lock().ok().and_then(|mut rt| {
            if rt.running {
                let tid = rt.thread_id.clone();
                let round = rt.current_round;
                rt.running = false;
                rt.active_speaker = None;
                rt.phase = "idle".to_string();
                rt.cooldown_remaining_secs = None;
                rt.speaking_res_no = None;
                rt.speaking_speaker = None;
                rt.speech_queue_len = 0;
                rt.last_stop_reason = Some(STOP_REASON_HOST_ERROR.to_string());
                tid.map(|t| (t, round))
            } else {
                None
            }
        });
        if let Ok(mut stx) = self.stop_tx.lock() {
            *stx = None;
        }
        let leftover_profs = self.active_profiles.lock().ok().and_then(|mut g| g.take());
        if let Some((tid, round)) = leftover {
            if let Some((m_prof, g_prof)) = leftover_profs {
                self.exit_mascot_conversation_mode(&tid, STOP_REASON_HOST_ERROR, &m_prof, &g_prof)
                    .await;
            }
            let reason = STOP_REASON_HOST_ERROR;
            let detail = "両マスコット終了に伴い会話ホストを終了しました（強制フラッシュ）";
            let stop_ev = json!({
                "type": "stopped",
                "seq": self.next_seq(),
                "thread_id": tid,
                "reason": reason,
                "sub_reason": "host_shutdown",
                "possible_sent": false,
                "detail": detail,
                "round": round,
                "created_at": Local::now().to_rfc3339(),
            });
            let _ = self.append_event_logged(&tid, &stop_ev, "shutdown_flush_stopped");
            self.emit_sse(&stop_ev);

            let end_ev = json!({
                "type": "thread_ended",
                "seq": self.next_seq(),
                "thread_id": tid,
                "final_reason": reason,
                "sub_reason": "host_shutdown",
                "possible_sent": false,
                "total_posts": 0,
                "completed_rounds": round,
                "created_at": Local::now().to_rfc3339(),
            });
            let _ = self.append_event_logged(&tid, &end_ev, "shutdown_flush_thread_ended");
            self.emit_sse(&end_ev);
        } else if was_board_mode {
            let (m_prof, g_prof) = leftover_profs.unwrap_or_else(|| (self.profile_loader)());
            self.exit_mascot_conversation_mode("board_mode", STOP_REASON_HOST_ERROR, &m_prof, &g_prof)
                .await;
        }
    }

    /// 新規会話スレッドを開始（後方互換ラッパー：音声設定は各マスコットの単体既定値を引き継ぐ）。
    pub fn start_relay_conversation(
        self: &Arc<Self>,
        topic: &str,
        first_speaker: &str,
        max_rounds: u32,
    ) -> Result<String, (u16, String)> {
        self.start_relay_conversation_with_speech(topic, first_speaker, max_rounds, None)
    }

    /// 新規会話スレッドを開始（会話モード専用の全体／参加者別読み上げ ON/OFF 設定付き）。
    pub fn start_relay_conversation_with_speech(
        self: &Arc<Self>,
        topic: &str,
        first_speaker: &str,
        max_rounds: u32,
        speech_config_override: Option<ConversationSpeechConfig>,
    ) -> Result<String, (u16, String)> {
        let trimmed_topic = topic.trim();
        if trimmed_topic.is_empty() {
            return Err((400, "お題を入力してください。".to_string()));
        }
        let first = match first_speaker.trim().to_ascii_lowercase().as_str() {
            "gemini" => "gemini",
            _ => "muse",
        };
        let clamped_rounds = max_rounds.clamp(MIN_MAX_ROUNDS, MAX_MAX_ROUNDS);

        let (muse_prof, gemini_prof) = (self.profile_loader)();
        if !muse_prof.ready || !gemini_prof.ready {
            let mut missing = Vec::new();
            if !muse_prof.ready {
                missing.push(format!(
                    "Muse（{}）",
                    muse_prof.reason.as_deref().unwrap_or("未準備")
                ));
            }
            if !gemini_prof.ready {
                missing.push(format!(
                    "Gemini（{}）",
                    gemini_prof.reason.as_deref().unwrap_or("未準備")
                ));
            }
            return Err((
                409,
                format!(
                    "開始できません：{}。両マスコットを起動し、設定画面で MCP サーバーを有効にしてください。",
                    missing.join(" / ")
                ),
            ));
        }

        let thread_id = format!(
            "conv_{}_{}",
            Local::now().format("%Y%m%d_%H%M%S"),
            &Uuid::new_v4().simple().to_string()[..6]
        );
        let title: String = trimmed_topic.lines().next().unwrap_or(trimmed_topic).chars().take(60).collect();
        let created_at = Local::now().to_rfc3339();
        let mut display_names = HashMap::new();
        display_names.insert("muse".to_string(), muse_prof.avatar_name.clone());
        display_names.insert("gemini".to_string(), gemini_prof.avatar_name.clone());
        display_names.insert("human".to_string(), "あなた".to_string());

        let (stop_tx, stop_rx) = watch::channel(false);

        // 排他チェック & 状態確定（開始直後の停止要求を取りこぼさないよう stop_tx を同一クリティカルセクションで登録）
        {
            let mut rt = self
                .runtime
                .lock()
                .map_err(|_| (500, "runtime lock poisoned".to_string()))?;
            if rt.running {
                return Err((
                    409,
                    "すでに別の会話モードが進行中です。停止してから新しいスレッドを開始してください。"
                        .to_string(),
                ));
            }
            if let Ok(mut ov) = self.stop_reason_override.lock() {
                *ov = None;
            }
            if let Ok(mut stx) = self.stop_tx.lock() {
                *stx = Some(stop_tx);
            }
            if let Ok(mut profs) = self.active_profiles.lock() {
                *profs = Some((muse_prof.clone(), gemini_prof.clone()));
            }
            self.active_thread_seq.store(0, Ordering::Release);
            rt.running = true;
            rt.thread_id = Some(thread_id.clone());
            rt.active_speaker = Some(first.to_string());
            rt.phase = "sending".to_string();
            rt.current_round = 1;
            rt.max_rounds = clamped_rounds;
            rt.last_stop_reason = None;
            rt.cooldown_remaining_secs = None;
            rt.speaking_res_no = None;
            rt.speaking_speaker = None;
            rt.speech_queue_len = 0;
            rt.restore_warnings.clear();
        }

        let speech_config = speech_config_override
            .unwrap_or_else(|| ConversationSpeechConfig::from_provider_defaults(&muse_prof, &gemini_prof));

        let started_ev = json!({
            "type": "thread_started",
            "seq": self.next_seq(),
            "thread_id": thread_id,
            "mode": "ai_relay",
            "participants": ["muse", "gemini"],
            "title": title,
            "topic": trimmed_topic,
            "first_speaker": first,
            "max_rounds": clamped_rounds,
            "display_names": display_names,
            "speech_config": speech_config,
            "created_at": created_at,
        });
        if let Err(e) = self.append_event_logged(&thread_id, &started_ev, "thread_started") {
            if let Ok(mut rt) = self.runtime.lock() {
                rt.running = false;
                rt.active_speaker = None;
                rt.phase = "idle".to_string();
            }
            if let Ok(mut stx) = self.stop_tx.lock() {
                *stx = None;
            }
            if let Ok(mut profs) = self.active_profiles.lock() {
                *profs = None;
            }
            return Err((500, format!("JSONL 初期化に失敗しました: {}", e)));
        }
        self.emit_sse(&started_ev);
        append_conversation_log(
            "thread_started",
            &format!(
                "thread_id={}, first={}, max_rounds={}",
                thread_id, first, clamped_rounds
            ),
        );

        let coord = Arc::clone(self);
        let tid_clone = thread_id.clone();
        let topic_owned = trimmed_topic.to_string();
        let first_owned = first.to_string();
        let handle = tokio::spawn(async move {
            coord
                .run_relay_loop(
                    tid_clone,
                    topic_owned,
                    first_owned,
                    clamped_rounds,
                    muse_prof,
                    gemini_prof,
                    speech_config,
                    stop_rx,
                )
                .await;
        });
        if let Ok(mut task_slot) = self.active_task.lock() {
            *task_slot = Some(handle);
        }

        Ok(thread_id)
    }

    fn update_speech_runtime(&self, speaking_res_no: Option<u32>, speaking_speaker: Option<String>, queue_len: usize) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.speaking_res_no = speaking_res_no;
            rt.speaking_speaker = speaking_speaker;
            rt.speech_queue_len = queue_len;
        }
    }

    async fn run_relay_loop(
        self: Arc<Self>,
        thread_id: String,
        topic: String,
        first_speaker: String,
        max_rounds: u32,
        muse_prof: ProviderMcpProfile,
        gemini_prof: ProviderMcpProfile,
        speech_config: ConversationSpeechConfig,
        mut stop_rx: watch::Receiver<bool>,
    ) {
        // Phase 2a: 会話開始時に単体マスコット表示を非表示＋単体自動読み上げを抑止
        self.enter_mascot_conversation_mode(&thread_id, &muse_prof, &gemini_prof)
            .await;

        // Phase 2a: 会話モード専用読み上げキューワーカー
        // - 裏最大 1 ターン先読み・表 1 レス完了待ち・停止即キャンセル
        // - 5分割タイムアウト（合成開始 / 初音 / 再生無進捗 / キュー待ち / 文字数見積りのレス全体上限）
        // - 読み上げ失敗やタイムアウトで会話全体を止めず、そのレスだけ省略して JSONL と掲示板に理由を残す
        let speech_state = Arc::new(Mutex::new(SpeechQueueState::default()));
        let speech_notify = Arc::new(Notify::new());
        let speech_worker_handle = if self.enable_mascot_hooks {
            let coord_w = Arc::clone(&self);
            let tid_w = thread_id.clone();
            let st_w = Arc::clone(&speech_state);
            let nt_w = Arc::clone(&speech_notify);
            let mut stop_w = stop_rx.clone();
            let speech_timeout = self.speech_timeout;
            Some(tokio::spawn(async move {
                let queue_wait_limit = if speech_timeout < Duration::from_secs(10) {
                    speech_timeout.saturating_mul(4).max(Duration::from_secs(2))
                } else {
                    Duration::from_secs(DEFAULT_SPEECH_QUEUE_WAIT_SECS)
                };
                loop {
                    let next_item = {
                        let mut g = st_w.lock().unwrap();
                        if g.cancelled {
                            g.queue.clear();
                            g.in_flight = None;
                            break;
                        }
                        if let Some(item) = g.queue.pop_front() {
                            g.in_flight = Some((item.res_no, item.speaker.clone(), item.profile.clone()));
                            let qlen = g.queue.len();
                            drop(g);
                            coord_w.update_speech_runtime(Some(item.res_no), Some(item.speaker.clone()), qlen);
                            Some(item)
                        } else if g.closed {
                            break;
                        } else {
                            None
                        }
                    };

                    let Some(item) = next_item else {
                        tokio::select! {
                            biased;
                            _ = wait_for_stop_signal(&mut stop_w) => {
                                let mut g = st_w.lock().unwrap();
                                g.cancelled = true;
                                g.queue.clear();
                                break;
                            }
                            _ = nt_w.notified() => continue,
                        }
                    };

                    // キュー待ちタイムアウト検査（詰まり防止：該当レスのみ音声省略して次へ進む）
                    if item.enqueued_at.elapsed() >= queue_wait_limit {
                        let remaining_q = {
                            let mut g = st_w.lock().unwrap();
                            g.in_flight = None;
                            g.queue.len()
                        };
                        coord_w.update_speech_runtime(None, None, remaining_q);
                        let now_end = Local::now().to_rfc3339();
                        let reason_msg = format!(
                            "読み上げキュー待ち上限（{}秒）を超過したため音声を省略しました",
                            queue_wait_limit.as_secs()
                        );
                        let res_ev = json!({
                            "type": "speech_result",
                            "seq": coord_w.next_seq(),
                            "thread_id": tid_w,
                            "post_id": item.post_id,
                            "res_no": item.res_no,
                            "speaker": item.speaker,
                            "speech_enabled": true,
                            "voice_snapshot": item.profile.voice_snapshot,
                            "speech_started_at": Value::Null,
                            "speech_ended_at": now_end,
                            "status": "timeout_queue_wait",
                            "reason": reason_msg,
                            "created_at": Local::now().to_rfc3339(),
                        });
                        let _ = coord_w.append_event_logged(&tid_w, &res_ev, "speech_result_queue_timeout");
                        coord_w.emit_sse(&res_ev);
                        nt_w.notify_waiters();
                        continue;
                    }

                    let speech_started_at = Local::now().to_rfc3339();
                    let start_ev = json!({
                        "type": "speech_started",
                        "seq": coord_w.next_seq(),
                        "thread_id": tid_w,
                        "post_id": item.post_id,
                        "res_no": item.res_no,
                        "speaker": item.speaker,
                        "speech_id": item.speech_id,
                        "speech_started_at": speech_started_at,
                        "created_at": speech_started_at,
                    });
                    coord_w.emit_sse(&start_ev);

                    // 文字数からレス全体の上限を見積もる（テスト用の短縮タイムアウト指定時はそちらを尊重）
                    let estimated_overall = estimate_speech_overall_timeout_secs(item.body.chars().count());
                    let overall_max_secs = if speech_timeout < Duration::from_secs(10) {
                        speech_timeout.as_secs().max(1)
                    } else {
                        estimated_overall
                    };
                    let synth_start_secs = if speech_timeout < Duration::from_secs(10) {
                        overall_max_secs
                    } else {
                        DEFAULT_SPEECH_SYNTH_START_SECS
                    };
                    let first_audio_secs = if speech_timeout < Duration::from_secs(10) {
                        overall_max_secs
                    } else {
                        DEFAULT_SPEECH_FIRST_AUDIO_SECS
                    };
                    let playback_stall_secs = if speech_timeout < Duration::from_secs(10) {
                        overall_max_secs
                    } else {
                        DEFAULT_SPEECH_PLAYBACK_STALL_SECS
                    };

                    let speak_payload = json!({
                        "speech_id": item.speech_id,
                        "text": item.body,
                        "override_enabled": true,
                        "synth_start_timeout_secs": synth_start_secs,
                        "first_audio_timeout_secs": first_audio_secs,
                        "playback_stall_timeout_secs": playback_stall_secs,
                        "overall_max_secs": overall_max_secs,
                    });
                    let speak_fut = post_internal_conversation(
                        &item.profile,
                        "/internal/conversation/speak",
                        &speak_payload,
                        Duration::from_secs(overall_max_secs + 5),
                    );

                    let (outcome_status, outcome_reason): (String, Option<String>) = tokio::select! {
                        biased;
                        _ = wait_for_stop_signal(&mut stop_w) => {
                            let _ = post_internal_conversation(
                                &item.profile,
                                "/internal/conversation/cancel_speech",
                                &json!({ "speech_id": item.speech_id }),
                                Duration::from_secs(2),
                            ).await;
                            let mut g = st_w.lock().unwrap();
                            g.cancelled = true;
                            g.queue.clear();
                            ("cancelled".to_string(), Some("停止ボタンにより読み上げをキャンセルしました".to_string()))
                        }
                        res = speak_fut => {
                            match res {
                                Ok(val) => {
                                    let st = val.get("status").and_then(|v| v.as_str()).unwrap_or("completed");
                                    let dt = val.get("detail").and_then(|v| v.as_str()).unwrap_or("").trim();
                                    if st.starts_with("timeout") {
                                        let _ = post_internal_conversation(
                                            &item.profile,
                                            "/internal/conversation/cancel_speech",
                                            &json!({ "speech_id": item.speech_id }),
                                            Duration::from_secs(2),
                                        ).await;
                                    }
                                    (
                                        st.to_string(),
                                        if dt.is_empty() { None } else { Some(dt.to_string()) },
                                    )
                                }
                                Err(e) => {
                                    append_conversation_log(
                                        "speech_queue_error",
                                        &format!("thread_id={}, res_no={}, error={}", tid_w, item.res_no, e),
                                    );
                                    let _ = post_internal_conversation(
                                        &item.profile,
                                        "/internal/conversation/cancel_speech",
                                        &json!({ "speech_id": item.speech_id }),
                                        Duration::from_secs(2),
                                    ).await;
                                    let is_to = e.to_ascii_lowercase().contains("timeout");
                                    (
                                        if is_to { "timeout_overall".to_string() } else { "error".to_string() },
                                        Some(format!("音声再生に失敗したためこのレスの読み上げを省略しました: {}", e)),
                                    )
                                }
                            }
                        }
                    };

                    let remaining_q = {
                        let mut g = st_w.lock().unwrap();
                        g.in_flight = None;
                        g.queue.len()
                    };
                    coord_w.update_speech_runtime(None, None, remaining_q);
                    let speech_ended_at = Local::now().to_rfc3339();

                    // 振り返り再生用の正本イベントとして speech_result を JSONL へ保存（音声失敗でも会話は止めない）
                    let res_ev = json!({
                        "type": "speech_result",
                        "seq": coord_w.next_seq(),
                        "thread_id": tid_w,
                        "post_id": item.post_id,
                        "res_no": item.res_no,
                        "speaker": item.speaker,
                        "speech_enabled": true,
                        "voice_snapshot": item.profile.voice_snapshot,
                        "speech_started_at": speech_started_at,
                        "speech_ended_at": speech_ended_at,
                        "status": outcome_status,
                        "reason": outcome_reason,
                        "created_at": Local::now().to_rfc3339(),
                    });
                    let _ = coord_w.append_event_logged(&tid_w, &res_ev, "speech_result");
                    coord_w.emit_sse(&res_ev);

                    let end_ev = json!({
                        "type": "speech_ended",
                        "seq": coord_w.next_seq(),
                        "thread_id": tid_w,
                        "post_id": item.post_id,
                        "res_no": item.res_no,
                        "speaker": item.speaker,
                        "speech_id": item.speech_id,
                        "status": outcome_status,
                        "reason": outcome_reason,
                        "created_at": Local::now().to_rfc3339(),
                    });
                    coord_w.emit_sse(&end_ev);
                    nt_w.notify_waiters();

                    if outcome_status == "cancelled" {
                        break;
                    }
                }
                coord_w.update_speech_runtime(None, None, 0);
            }))
        } else {
            None
        };

        let second_speaker = if first_speaker == "muse" {
            "gemini".to_string()
        } else {
            "muse".to_string()
        };

        let mut introduced: HashMap<String, bool> = HashMap::new();
        introduced.insert("muse".to_string(), false);
        introduced.insert("gemini".to_string(), false);

        let mut current_speaker = first_speaker.clone();
        let mut incoming_body: Option<String> = None;
        let mut last_post_id: Option<String> = None;
        let mut res_no: u32 = 0;
        let mut completed_rounds: u32 = 0;
        let max_turns = max_rounds.saturating_mul(2);

        let mut final_reason = STOP_REASON_MAX_ROUNDS.to_string();
        let mut final_sub_reason: Option<String> = Some("max_rounds_reached".to_string());
        let mut final_possible_sent = false;
        let mut final_detail = format!("{} 往復上限に達したため会話を終了しました", max_rounds);

        for turn_idx in 0..max_turns {
            if *stop_rx.borrow() {
                let (r, sub, d) = self.resolve_stop_reason(
                    STOP_REASON_HUMAN_STOP,
                    Some("user_stopped"),
                    "停止ボタンにより会話を停止しました",
                    None,
                );
                final_reason = r;
                final_sub_reason = sub;
                final_possible_sent = false;
                final_detail = d;
                break;
            }

            let round = (turn_idx / 2) + 1;
            let partner = if current_speaker == "muse" {
                "gemini"
            } else {
                "muse"
            };
            let recipient_prof = if current_speaker == "muse" {
                &muse_prof
            } else {
                &gemini_prof
            };
            let partner_prof = if partner == "muse" {
                &muse_prof
            } else {
                &gemini_prof
            };

            // Phase 2a: 読み上げキューの先読み上限（最大 1 ターン先）制御
            // 再生中 1 件＋待機中 1 件以上（pending_count >= 2）ある場合は 1 件消化されるまで送信を待つ
            if self.enable_mascot_hooks {
                let mut interrupted_during_speech_wait = false;
                loop {
                    let pending = speech_state.lock().map(|g| g.pending_count()).unwrap_or(0);
                    if pending < 2 {
                        break;
                    }
                    tokio::select! {
                        biased;
                        _ = wait_for_stop_signal(&mut stop_rx) => {
                            interrupted_during_speech_wait = true;
                            break;
                        }
                        _ = speech_notify.notified() => {}
                    }
                }
                if interrupted_during_speech_wait {
                    let (r, sub, d) = self.resolve_stop_reason(
                        STOP_REASON_HUMAN_STOP,
                        Some("user_stopped"),
                        "停止ボタンにより会話を停止しました",
                        None,
                    );
                    final_reason = r;
                    final_sub_reason = sub;
                    final_possible_sent = false;
                    final_detail = d;
                    break;
                }
            }

            // Phase 2a: プロバイダ別ターン間クールダウン（最小 12 秒・3 件/分安全枠）
            let initial_wait = self
                .pacer
                .lock()
                .map(|mut p| p.compute_wait(&current_speaker, Instant::now(), self.pacer_config))
                .unwrap_or(Duration::ZERO);
            if !initial_wait.is_zero() {
                let deadline = Instant::now() + initial_wait;
                let mut stopped_in_cooldown = false;
                loop {
                    let rem = deadline.saturating_duration_since(Instant::now());
                    if rem.is_zero() {
                        break;
                    }
                    let rem_secs = (rem.as_millis() as u64).div_ceil(1000).max(1);
                    self.update_runtime_cooldown(&thread_id, &current_speaker, round, Some(rem_secs));
                    let cd_ev = json!({
                        "type": "turn_changed",
                        "seq": self.next_seq(),
                        "thread_id": thread_id,
                        "active_speaker": current_speaker,
                        "phase": "cooldown",
                        "wait_secs": rem_secs,
                        "round": round,
                        "max_rounds": max_rounds,
                        "created_at": Local::now().to_rfc3339(),
                    });
                    self.emit_sse(&cd_ev);
                    let sleep_step = rem.min(Duration::from_secs(1));
                    tokio::select! {
                        biased;
                        _ = wait_for_stop_signal(&mut stop_rx) => {
                            stopped_in_cooldown = true;
                            break;
                        }
                        _ = tokio::time::sleep(sleep_step) => {}
                    }
                }
                self.update_runtime_cooldown(&thread_id, &current_speaker, round, None);
                if stopped_in_cooldown {
                    let (r, sub, d) = self.resolve_stop_reason(
                        STOP_REASON_HUMAN_STOP,
                        Some("stopped_during_cooldown"),
                        "次の送信待機中に停止ボタンで会話を停止しました",
                        None,
                    );
                    final_reason = r;
                    final_sub_reason = sub;
                    final_possible_sent = false;
                    final_detail = d;
                    break;
                }
            }

            self.update_runtime_phase(&thread_id, &current_speaker, "sending", round);
            let turn_ev = json!({
                "type": "turn_changed",
                "seq": self.next_seq(),
                "thread_id": thread_id,
                "active_speaker": current_speaker,
                "phase": "sending",
                "round": round,
                "max_rounds": max_rounds,
                "created_at": Local::now().to_rfc3339(),
            });
            if let Err(e) = self.append_event_logged(&thread_id, &turn_ev, "turn_changed") {
                final_reason = STOP_REASON_HOST_ERROR.to_string();
                final_sub_reason = Some("storage_write_failed".to_string());
                final_possible_sent = false;
                final_detail = format!("会話ログ（JSONL）への保存に失敗したため停止しました: {}", e);
                break;
            }
            self.emit_sse(&turn_ev);

            let is_first = !introduced.get(&current_speaker).copied().unwrap_or(false);
            let prompt = build_relay_prompt(
                &current_speaker,
                &recipient_prof.avatar_name,
                partner,
                &partner_prof.avatar_name,
                &topic,
                incoming_body.as_deref(),
                is_first,
                round,
                max_rounds,
            );
            introduced.insert(current_speaker.clone(), true);

            self.update_runtime_phase(&thread_id, &current_speaker, "waiting_reply", round);
            let wait_ev = json!({
                "type": "turn_changed",
                "seq": self.next_seq(),
                "thread_id": thread_id,
                "active_speaker": current_speaker,
                "phase": "waiting_reply",
                "round": round,
                "max_rounds": max_rounds,
                "created_at": Local::now().to_rfc3339(),
            });
            self.emit_sse(&wait_ev);

            // 送信実行前に保守的に送信履歴へ記録（レート上限超過を防ぐ）
            if let Ok(mut p) = self.pacer.lock() {
                p.record_send(&current_speaker, Instant::now());
            }

            let reply_text = match send_and_get_reply_via_mcp(recipient_prof, &prompt, stop_rx.clone()).await {
                Ok(text) => text,
                Err(McpSendFailure::UserStopped) => {
                    let (r, sub, d) = self.resolve_stop_reason(
                        STOP_REASON_HUMAN_STOP,
                        Some("user_stopped"),
                        "停止ボタンにより会話を停止しました",
                        None,
                    );
                    final_reason = r;
                    final_sub_reason = sub;
                    final_possible_sent = false;
                    final_detail = d;
                    break;
                }
                Err(McpSendFailure::UserStoppedDuringSend { target_name }) => {
                    let default_detail = format!(
                        "{} への送信処理中に停止しました（相手へ送信済みの可能性があります・自動再送しません）",
                        target_name
                    );
                    let (r, sub, d) = self.resolve_stop_reason(
                        STOP_REASON_HUMAN_STOP,
                        Some("stopped_during_send"),
                        &default_detail,
                        Some("送信処理中に中断したため相手へ送信済みの可能性があります"),
                    );
                    let fail_ev = json!({
                        "type": "send_failed",
                        "seq": self.next_seq(),
                        "thread_id": thread_id,
                        "target": current_speaker,
                        "reason": r,
                        "sub_reason": sub,
                        "possible_sent": true,
                        "detail": d,
                        "round": round,
                        "created_at": Local::now().to_rfc3339(),
                    });
                    let _ = self.append_event_logged(&thread_id, &fail_ev, "send_failed_during_stop");
                    self.emit_sse(&fail_ev);
                    append_conversation_log(
                        "stopped_during_send",
                        &format!("thread_id={}, target={}, reason={}", thread_id, current_speaker, r),
                    );
                    final_reason = r;
                    final_sub_reason = sub;
                    final_possible_sent = true;
                    final_detail = d;
                    break;
                }
                Err(McpSendFailure::Classified {
                    reason,
                    sub_reason,
                    possible_sent,
                    detail,
                }) => {
                    let fail_ev = json!({
                        "type": "send_failed",
                        "seq": self.next_seq(),
                        "thread_id": thread_id,
                        "target": current_speaker,
                        "reason": reason,
                        "sub_reason": sub_reason,
                        "possible_sent": possible_sent,
                        "detail": detail,
                        "round": round,
                        "created_at": Local::now().to_rfc3339(),
                    });
                    let _ = self.append_event_logged(&thread_id, &fail_ev, "send_failed_classified");
                    self.emit_sse(&fail_ev);
                    append_conversation_log(
                        "send_or_reply_failed",
                        &format!(
                            "thread_id={}, target={}, reason={}, sub_reason={:?}, possible_sent={}, detail={}",
                            thread_id, current_speaker, reason, sub_reason, possible_sent, detail
                        ),
                    );
                    final_reason = reason.to_string();
                    final_sub_reason = sub_reason.map(|s| s.to_string());
                    final_possible_sent = possible_sent;
                    final_detail = detail;
                    break;
                }
            };

            res_no += 1;
            let parsed = parse_relay_reply(&reply_text, &current_speaker);
            let now_str = Local::now().to_rfc3339();
            let post_id = format!("post_{}_{}", thread_id, res_no);
            let reply_to_post_id = last_post_id.clone();
            let speaker_speech_enabled =
                speech_config.is_enabled_for(&current_speaker, recipient_prof.default_tts_enabled);

            match parsed {
                RelayParseOutcome::Relay {
                    target,
                    body,
                    decision,
                    detected_first_line,
                } => {
                    let emotion_tags = extract_emotion_tags(&body);
                    let post_ev = json!({
                        "type": "post",
                        "seq": self.next_seq(),
                        "thread_id": thread_id,
                        "post_id": post_id,
                        "res_no": res_no,
                        "speaker": current_speaker,
                        "speaker_name": recipient_prof.avatar_name,
                        "target": target,
                        "reply_to_post_id": reply_to_post_id,
                        "body": body,
                        "raw_text": reply_text,
                        "emotion_tags": emotion_tags,
                        "voice_snapshot": recipient_prof.voice_snapshot,
                        "speech_enabled": speaker_speech_enabled,
                        "reply_received_at": now_str,
                        "prefix_decision": decision,
                        "detected_first_line": detected_first_line,
                        "round": round,
                        "created_at": now_str,
                    });
                    if let Err(e) = self.append_event_logged(&thread_id, &post_ev, "post_relay") {
                        final_reason = STOP_REASON_HOST_ERROR.to_string();
                        final_sub_reason = Some("storage_write_failed".to_string());
                        final_possible_sent = false;
                        final_detail = format!("発言の JSONL 保存に失敗したため停止しました: {}", e);
                        break;
                    }
                    self.emit_sse(&post_ev);
                    last_post_id = Some(post_id.clone());

                    let dec_ev = json!({
                        "type": "relay_decision",
                        "seq": self.next_seq(),
                        "thread_id": thread_id,
                        "post_id": post_id,
                        "res_no": res_no,
                        "speaker": current_speaker,
                        "decision": decision,
                        "next_speaker": target,
                        "round": round,
                        "created_at": Local::now().to_rfc3339(),
                    });
                    if let Err(e) = self.append_event_logged(&thread_id, &dec_ev, "relay_decision_relay") {
                        final_reason = STOP_REASON_HOST_ERROR.to_string();
                        final_sub_reason = Some("storage_write_failed".to_string());
                        final_possible_sent = false;
                        final_detail = format!("リレー判定の JSONL 保存に失敗したため停止しました: {}", e);
                        break;
                    }

                    if !speaker_speech_enabled {
                        let skip_ev = json!({
                            "type": "speech_result",
                            "seq": self.next_seq(),
                            "thread_id": thread_id,
                            "post_id": post_id,
                            "res_no": res_no,
                            "speaker": current_speaker,
                            "speech_enabled": false,
                            "voice_snapshot": recipient_prof.voice_snapshot,
                            "speech_started_at": Value::Null,
                            "speech_ended_at": Value::Null,
                            "status": "skipped",
                            "reason": "会話モード設定で読み上げOFF",
                            "created_at": Local::now().to_rfc3339(),
                        });
                        let _ = self.append_event_logged(&thread_id, &skip_ev, "speech_result_disabled");
                        self.emit_sse(&skip_ev);
                    } else if self.enable_mascot_hooks {
                        if let Ok(mut g) = speech_state.lock() {
                            if !g.cancelled {
                                g.queue.push_back(SpeechQueueItem {
                                    speech_id: format!("sp_{}_{}", thread_id, res_no),
                                    post_id: post_id.clone(),
                                    res_no,
                                    speaker: current_speaker.clone(),
                                    profile: recipient_prof.clone(),
                                    body: body.clone(),
                                    enqueued_at: Instant::now(),
                                });
                            }
                        }
                        speech_notify.notify_waiters();
                    }

                    if current_speaker == second_speaker {
                        completed_rounds = round;
                    }

                    // 停止要求が待機直後に来ていたら次ターンへ進まない
                    if *stop_rx.borrow() {
                        let (r, sub, d) = self.resolve_stop_reason(
                            STOP_REASON_HUMAN_STOP,
                            Some("user_stopped"),
                            "停止ボタンにより会話を停止しました",
                            None,
                        );
                        final_reason = r;
                        final_sub_reason = sub;
                        final_possible_sent = false;
                        final_detail = d;
                        break;
                    }

                    // 最終ターン（max_rounds 完了）ならこれ以上相手へ送らず確実に終了
                    if turn_idx + 1 >= max_turns {
                        final_reason = STOP_REASON_MAX_ROUNDS.to_string();
                        final_sub_reason = Some("max_rounds_reached".to_string());
                        final_possible_sent = false;
                        final_detail = format!("{} 往復上限に達したため会話を終了しました", max_rounds);
                        break;
                    }

                    incoming_body = Some(body);
                    current_speaker = target;
                }
                RelayParseOutcome::Stop {
                    decision,
                    detail,
                    detected_first_line,
                    body,
                } => {
                    let emotion_tags = extract_emotion_tags(&body);
                    let post_ev = json!({
                        "type": "post",
                        "seq": self.next_seq(),
                        "thread_id": thread_id,
                        "post_id": post_id,
                        "res_no": res_no,
                        "speaker": current_speaker,
                        "speaker_name": recipient_prof.avatar_name,
                        "target": Value::Null,
                        "reply_to_post_id": reply_to_post_id,
                        "body": body,
                        "raw_text": reply_text,
                        "emotion_tags": emotion_tags,
                        "voice_snapshot": recipient_prof.voice_snapshot,
                        "speech_enabled": speaker_speech_enabled,
                        "reply_received_at": now_str,
                        "prefix_decision": decision,
                        "detected_first_line": detected_first_line,
                        "round": round,
                        "created_at": now_str,
                    });
                    if let Err(e) = self.append_event_logged(&thread_id, &post_ev, "post_stop") {
                        final_reason = STOP_REASON_HOST_ERROR.to_string();
                        final_sub_reason = Some("storage_write_failed".to_string());
                        final_possible_sent = false;
                        final_detail = format!("発言の JSONL 保存に失敗したため停止しました: {}", e);
                        break;
                    }
                    self.emit_sse(&post_ev);

                    let dec_ev = json!({
                        "type": "relay_decision",
                        "seq": self.next_seq(),
                        "thread_id": thread_id,
                        "post_id": post_id,
                        "res_no": res_no,
                        "speaker": current_speaker,
                        "decision": decision,
                        "next_speaker": Value::Null,
                        "round": round,
                        "created_at": Local::now().to_rfc3339(),
                    });
                    if let Err(e) = self.append_event_logged(&thread_id, &dec_ev, "relay_decision_stop") {
                        final_reason = STOP_REASON_HOST_ERROR.to_string();
                        final_sub_reason = Some("storage_write_failed".to_string());
                        final_possible_sent = false;
                        final_detail = format!("停止判定の JSONL 保存に失敗したため停止しました: {}", e);
                        break;
                    }

                    if !speaker_speech_enabled {
                        let skip_ev = json!({
                            "type": "speech_result",
                            "seq": self.next_seq(),
                            "thread_id": thread_id,
                            "post_id": post_id,
                            "res_no": res_no,
                            "speaker": current_speaker,
                            "speech_enabled": false,
                            "voice_snapshot": recipient_prof.voice_snapshot,
                            "speech_started_at": Value::Null,
                            "speech_ended_at": Value::Null,
                            "status": "skipped",
                            "reason": "会話モード設定で読み上げOFF",
                            "created_at": Local::now().to_rfc3339(),
                        });
                        let _ = self.append_event_logged(&thread_id, &skip_ev, "speech_result_disabled");
                        self.emit_sse(&skip_ev);
                    } else if self.enable_mascot_hooks {
                        if let Ok(mut g) = speech_state.lock() {
                            if !g.cancelled {
                                g.queue.push_back(SpeechQueueItem {
                                    speech_id: format!("sp_{}_{}", thread_id, res_no),
                                    post_id: post_id.clone(),
                                    res_no,
                                    speaker: current_speaker.clone(),
                                    profile: recipient_prof.clone(),
                                    body: body.clone(),
                                    enqueued_at: Instant::now(),
                                });
                            }
                        }
                        speech_notify.notify_waiters();
                    }

                    if current_speaker == second_speaker {
                        completed_rounds = round;
                    }
                    final_reason = STOP_REASON_NO_PREFIX.to_string();
                    final_sub_reason = Some(decision.to_string());
                    final_possible_sent = false;
                    final_detail = detail;
                    break;
                }
            }
        }

        // Phase 2a: 読み上げキューの終了処理
        // 自然終了（no_prefix / max_rounds）時は最終レス読み上げ完了まで待機（停止ボタン押下で即キャンセル）。
        // 手動停止・異常終了時は未再生キューを破棄して TTS を即キャンセルする。
        if let Some(worker_h) = speech_worker_handle {
            let natural_end =
                final_reason == STOP_REASON_NO_PREFIX || final_reason == STOP_REASON_MAX_ROUNDS;
            if natural_end && !*stop_rx.borrow() {
                if let Ok(mut g) = speech_state.lock() {
                    g.closed = true;
                }
                speech_notify.notify_waiters();
                let drain_limit = if self.speech_timeout < Duration::from_secs(10) {
                    self.speech_timeout.saturating_mul(3).max(Duration::from_secs(10))
                } else {
                    Duration::from_secs(420)
                };
                let abort_h = worker_h.abort_handle();
                if tokio::time::timeout(drain_limit, worker_h).await.is_err() {
                    abort_h.abort();
                }
            } else {
                if let Ok(mut g) = speech_state.lock() {
                    g.cancelled = true;
                    g.closed = true;
                    g.queue.clear();
                }
                speech_notify.notify_waiters();
                let abort_h = worker_h.abort_handle();
                if tokio::time::timeout(Duration::from_secs(2), worker_h).await.is_err() {
                    abort_h.abort();
                }
            }
        }

        // Phase 2a: 異常停止時、または掲示板モード外での終了時は単体マスコット表示を自動復元する。
        // 掲示板モード中（board_mode_active=true）の正常終了・手動停止時は格納を維持し、
        // 「会話モード終了（マスコットを戻す）」ボタンでいつでも復元できるようにする。
        let is_abnormal_stop = !matches!(
            final_reason.as_str(),
            STOP_REASON_NO_PREFIX | STOP_REASON_MAX_ROUNDS | STOP_REASON_HUMAN_STOP
        );
        if is_abnormal_stop || !self.board_mode_active.load(Ordering::Acquire) {
            self.board_mode_active.store(false, Ordering::Release);
            self.exit_mascot_conversation_mode(&thread_id, &final_reason, &muse_prof, &gemini_prof)
                .await;
        }

        let stop_ev = json!({
            "type": "stopped",
            "seq": self.next_seq(),
            "thread_id": thread_id,
            "reason": final_reason,
            "sub_reason": final_sub_reason,
            "possible_sent": final_possible_sent,
            "detail": final_detail,
            "round": completed_rounds,
            "created_at": Local::now().to_rfc3339(),
        });
        let _ = self.append_event_logged(&thread_id, &stop_ev, "stopped");
        self.emit_sse(&stop_ev);

        let end_ev = json!({
            "type": "thread_ended",
            "seq": self.next_seq(),
            "thread_id": thread_id,
            "final_reason": final_reason,
            "sub_reason": final_sub_reason,
            "possible_sent": final_possible_sent,
            "total_posts": res_no,
            "completed_rounds": completed_rounds,
            "created_at": Local::now().to_rfc3339(),
        });
        let _ = self.append_event_logged(&thread_id, &end_ev, "thread_ended");
        self.emit_sse(&end_ev);

        append_conversation_log(
            "thread_ended",
            &format!(
                "thread_id={}, reason={}, sub_reason={:?}, possible_sent={}, posts={}, rounds={}",
                thread_id, final_reason, final_sub_reason, final_possible_sent, res_no, completed_rounds
            ),
        );

        if let Ok(mut rt) = self.runtime.lock() {
            rt.running = false;
            rt.active_speaker = None;
            rt.phase = "idle".to_string();
            rt.cooldown_remaining_secs = None;
            rt.speaking_res_no = None;
            rt.speaking_speaker = None;
            rt.speech_queue_len = 0;
            rt.last_stop_reason = Some(final_reason);
        }
        if let Ok(mut stx) = self.stop_tx.lock() {
            *stx = None;
        }
        if let Ok(mut ov) = self.stop_reason_override.lock() {
            *ov = None;
        }
        if let Ok(mut profs) = self.active_profiles.lock() {
            *profs = None;
        }
    }

    fn update_runtime_phase(&self, thread_id: &str, speaker: &str, phase: &str, round: u32) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.thread_id = Some(thread_id.to_string());
            rt.active_speaker = Some(speaker.to_string());
            rt.phase = phase.to_string();
            rt.current_round = round;
            rt.cooldown_remaining_secs = None;
        }
    }

    fn update_runtime_cooldown(
        &self,
        thread_id: &str,
        speaker: &str,
        round: u32,
        remaining_secs: Option<u64>,
    ) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.thread_id = Some(thread_id.to_string());
            rt.active_speaker = Some(speaker.to_string());
            rt.phase = if remaining_secs.is_some() {
                "cooldown".to_string()
            } else {
                "sending".to_string()
            };
            rt.current_round = round;
            rt.cooldown_remaining_secs = remaining_secs;
        }
    }
}

// ==========================================
// 6. 127.0.0.1 限定 HTTP + SSE サーバー
// ==========================================

pub fn validate_board_http_request(
    method: &str,
    headers: &HashMap<String, String>,
    expected_port: u16,
    expected_csrf: &str,
) -> Result<(), (u16, &'static str)> {
    let host = headers
        .get("host")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let allowed_ip = format!("127.0.0.1:{}", expected_port);
    let allowed_local = format!("localhost:{}", expected_port);
    if host != allowed_ip && host != allowed_local {
        return Err((403, "Forbidden Host"));
    }

    if method.eq_ignore_ascii_case("POST") {
        if let Some(origin) = headers.get("origin") {
            let orig = origin.trim().to_ascii_lowercase();
            let ok_origin = orig == format!("http://127.0.0.1:{}", expected_port)
                || orig == format!("http://localhost:{}", expected_port);
            if !ok_origin {
                return Err((403, "Forbidden Origin"));
            }
        }
        let provided = headers
            .get("x-conversation-token")
            .map(|s| s.trim())
            .unwrap_or("");
        if provided.is_empty() || !constant_time_eq(provided, expected_csrf) {
            return Err((403, "Invalid CSRF token"));
        }
    }
    Ok(())
}

async fn read_http_request_raw(
    stream: &mut TcpStream,
) -> Result<(String, String, HashMap<String, String>, Vec<u8>), (u16, &'static str)> {
    let mut reader = TokioBufReader::new(stream);
    let mut req_line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut req_line))
        .await
        .map_err(|_| (408, "Request Timeout"))?
        .map_err(|_| (400, "Bad Request"))?;
    if n == 0 {
        return Err((400, "Empty Request"));
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().ok_or((400, "Bad Request"))?.to_string();
    let target = parts.next().ok_or((400, "Bad Request"))?.to_string();

    let mut headers = HashMap::new();
    let mut total_head = req_line.len();
    let head_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = head_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err((408, "Header Timeout"));
        }
        let mut line = String::new();
        let bytes = tokio::time::timeout(remaining, reader.read_line(&mut line))
            .await
            .map_err(|_| (408, "Header Timeout"))?
            .map_err(|_| (400, "Bad Request"))?;
        if bytes == 0 {
            break;
        }
        total_head += bytes;
        if total_head > MAX_HTTP_HEADER_BYTES {
            return Err((431, "Header Too Large"));
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let mut body = Vec::new();
    if let Some(cl_str) = headers.get("content-length") {
        let cl = cl_str
            .trim()
            .parse::<usize>()
            .map_err(|_| (400, "Invalid Content-Length"))?;
        if cl > MAX_HTTP_BODY_BYTES {
            return Err((413, "Payload Too Large"));
        }
        if cl > 0 {
            body.resize(cl, 0);
            tokio::time::timeout(Duration::from_secs(5), reader.read_exact(&mut body))
                .await
                .map_err(|_| (408, "Body Timeout"))?
                .map_err(|_| (400, "Body Read Error"))?;
        }
    }

    Ok((method, target, headers, body))
}

async fn write_http_response(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) {
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; object-src 'none'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        code,
        reason,
        content_type,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    if !body.is_empty() {
        let _ = stream.write_all(body).await;
    }
    let _ = stream.flush().await;
}

async fn handle_sse_stream(
    mut stream: TcpStream,
    coord: Arc<ConversationCoordinator>,
    shutdown_flag: Arc<AtomicBool>,
) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nX-Content-Type-Options: nosniff\r\n\r\n: connected\n\n";
    if stream.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    let _ = stream.flush().await;

    let mut rx = coord.subscribe_events();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(15));

    loop {
        if shutdown_flag.load(Ordering::Acquire) {
            break;
        }
        tokio::select! {
            _ = heartbeat.tick() => {
                if stream.write_all(b": ping\n\n").await.is_err() {
                    break;
                }
                let _ = stream.flush().await;
            }
            ev = rx.recv() => {
                match ev {
                    Ok(data) => {
                        let frame = format!("data: {}\n\n", data);
                        if stream.write_all(frame.as_bytes()).await.is_err() {
                            break;
                        }
                        let _ = stream.flush().await;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let frame = "data: {\"type\":\"resync\"}\n\n";
                        if stream.write_all(frame.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

async fn handle_board_connection(
    mut stream: TcpStream,
    coord: Arc<ConversationCoordinator>,
    port: u16,
    csrf_token: String,
    shutdown_flag: Arc<AtomicBool>,
) {
    let (method, target, headers, body) = match read_http_request_raw(&mut stream).await {
        Ok(v) => v,
        Err((code, msg)) => {
            write_http_response(&mut stream, code, msg, "text/plain; charset=utf-8", msg.as_bytes())
                .await;
            return;
        }
    };

    if let Err((code, msg)) = validate_board_http_request(&method, &headers, port, &csrf_token) {
        let payload = json!({ "error": msg }).to_string();
        write_http_response(
            &mut stream,
            code,
            msg,
            "application/json; charset=utf-8",
            payload.as_bytes(),
        )
        .await;
        return;
    }

    let path = target.split('?').next().unwrap_or("/");

    if method == "GET" && path == "/api/events" {
        handle_sse_stream(stream, coord, shutdown_flag).await;
        return;
    }

    match (method.as_str(), path) {
        ("GET", "/") | ("GET", "/index.html") => {
            let html = BOARD_HTML_TEMPLATE.replace(CSRF_PLACEHOLDER, &csrf_token);
            write_http_response(&mut stream, 200, "OK", "text/html; charset=utf-8", html.as_bytes())
                .await;
        }
        ("GET", "/style.css") => {
            write_http_response(
                &mut stream,
                200,
                "OK",
                "text/css; charset=utf-8",
                BOARD_CSS.as_bytes(),
            )
            .await;
        }
        ("GET", "/app.js") => {
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/javascript; charset=utf-8",
                BOARD_JS.as_bytes(),
            )
            .await;
        }
        ("GET", "/api/health") => {
            let payload = json!({
                "ok": true,
                "service": HOST_HEALTH_SERVICE_ID,
                "pid": std::process::id(),
                "app_version": env!("CARGO_PKG_VERSION")
            })
            .to_string();
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            )
            .await;
        }
        ("GET", "/api/status") => {
            let payload = coord.status_json().to_string();
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            )
            .await;
        }
        ("GET", "/api/threads") => {
            let threads = coord.list_threads();
            let payload = json!({ "threads": threads }).to_string();
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            )
            .await;
        }
        ("GET", p) if p.starts_with("/api/threads/") => {
            let tid = &p["/api/threads/".len()..];
            match coord.store.load_thread(tid) {
                Ok(detail) => {
                    let payload = serde_json::to_string(&detail).unwrap_or_else(|_| "{}".to_string());
                    write_http_response(
                        &mut stream,
                        200,
                        "OK",
                        "application/json; charset=utf-8",
                        payload.as_bytes(),
                    )
                    .await;
                }
                Err(e) => {
                    let payload = json!({ "error": e }).to_string();
                    write_http_response(
                        &mut stream,
                        404,
                        "Not Found",
                        "application/json; charset=utf-8",
                        payload.as_bytes(),
                    )
                    .await;
                }
            }
        }
        ("POST", "/api/conversations/start") => {
            let parsed: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
            let topic = parsed.get("topic").and_then(|v| v.as_str()).unwrap_or("");
            let first = parsed
                .get("first_speaker")
                .and_then(|v| v.as_str())
                .unwrap_or("muse");
            let max_rounds = parsed
                .get("max_rounds")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32)
                .unwrap_or(DEFAULT_MAX_ROUNDS);
            let speech_config = parsed
                .get("speech_config")
                .and_then(|v| serde_json::from_value::<ConversationSpeechConfig>(v.clone()).ok());

            match coord.start_relay_conversation_with_speech(topic, first, max_rounds, speech_config) {
                Ok(tid) => {
                    let payload = json!({ "ok": true, "thread_id": tid }).to_string();
                    write_http_response(
                        &mut stream,
                        200,
                        "OK",
                        "application/json; charset=utf-8",
                        payload.as_bytes(),
                    )
                    .await;
                }
                Err((code, msg)) => {
                    let payload = json!({ "error": msg }).to_string();
                    let reason = if code == 409 { "Conflict" } else { "Bad Request" };
                    write_http_response(
                        &mut stream,
                        code,
                        reason,
                        "application/json; charset=utf-8",
                        payload.as_bytes(),
                    )
                    .await;
                }
            }
        }
        ("POST", "/api/conversations/stop") => {
            let stopped = coord.request_stop("http_api");
            let payload = json!({ "ok": true, "stopped": stopped }).to_string();
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/mode/enter") => {
            coord.enter_board_mode().await;
            let payload = json!({ "ok": true, "board_mode_active": true }).to_string();
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/mode/exit") => {
            coord.exit_board_mode("board_mode_exit").await;
            let payload = json!({ "ok": true, "board_mode_active": false }).to_string();
            write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            )
            .await;
        }
        _ => {
            let payload = json!({ "error": "Not Found" }).to_string();
            write_http_response(
                &mut stream,
                404,
                "Not Found",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            )
            .await;
        }
    }
}

pub struct BoardHttpServerHandle {
    pub port: u16,
    pub csrf_token: String,
    shutdown_flag: Arc<AtomicBool>,
    accept_task: tokio::task::JoinHandle<()>,
}

impl BoardHttpServerHandle {
    pub fn shutdown(self) {
        self.shutdown_flag.store(true, Ordering::Release);
        self.accept_task.abort();
    }
}

pub async fn start_board_http_server(
    coord: Arc<ConversationCoordinator>,
    csrf_token: String,
    shutdown_flag: Arc<AtomicBool>,
) -> Result<BoardHttpServerHandle, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("bind 127.0.0.1:0 failed: {}", e))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("local_addr failed: {}", e))?
        .port();

    let sf = shutdown_flag.clone();
    let tok = csrf_token.clone();
    let accept_task = tokio::spawn(async move {
        loop {
            if sf.load(Ordering::Acquire) {
                break;
            }
            match listener.accept().await {
                Ok((stream, _)) => {
                    let c = coord.clone();
                    let t = tok.clone();
                    let s = sf.clone();
                    tokio::spawn(async move {
                        handle_board_connection(stream, c, port, t, s).await;
                    });
                }
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    });

    Ok(BoardHttpServerHandle {
        port,
        csrf_token,
        shutdown_flag,
        accept_task,
    })
}

// ==========================================
// 7. 共有ホスト CLI エントリポイント & クライアント自動起動
// ==========================================

fn cleanup_host_info_if_mine(info_path: &Path) {
    if let Ok(raw) = fs::read_to_string(info_path) {
        if let Ok(info) = serde_json::from_str::<ConversationHostInfo>(&raw) {
            if info.pid == std::process::id() {
                let _ = fs::remove_file(info_path);
            }
        }
    }
}

/// `--conversation-host` CLI モードのエントリポイント（`main.rs` から Tauri 初期化前に呼ばれる）。
pub fn run_conversation_host_from_cli() {
    let Some(_host_lock) = ipc_sync::try_acquire_conversation_host_mutex() else {
        return;
    };

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
    {
        Ok(r) => r,
        Err(_) => return,
    };

    rt.block_on(async move {
        let store = ConversationStore::new(conversations_dir_path());
        let coord = ConversationCoordinator::new_live(store);
        let csrf_token = generate_random_hex_token();
        let shutdown_flag = Arc::new(AtomicBool::new(false));

        let server = match start_board_http_server(
            coord.clone(),
            csrf_token.clone(),
            shutdown_flag.clone(),
        )
        .await
        {
            Ok(s) => s,
            Err(e) => {
                append_conversation_log("host_bind_error", &e);
                return;
            }
        };

        let info_path = conversation_host_info_file_path();
        let info = ConversationHostInfo {
            pid: std::process::id(),
            port: server.port,
            csrf_token,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        };
        if let Err(e) = write_json_atomic(&info_path, &info) {
            append_conversation_log("host_info_write_error", &e);
            server.shutdown();
            return;
        }
        append_conversation_log(
            "host_started",
            &format!("pid={}, port={}", info.pid, info.port),
        );

        let started_at = Instant::now();
        let mut both_absent_since: Option<Instant> = None;
        while !shutdown_flag.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_millis(HOST_WATCHDOG_POLL_MS)).await;
            if started_at.elapsed() < Duration::from_secs(HOST_STARTUP_GRACE_SEC) {
                continue;
            }
            let any_mascot_alive = ipc_sync::is_provider_instance_running("muse")
                || ipc_sync::is_provider_instance_running("gemini");
            if any_mascot_alive {
                both_absent_since = None;
            } else {
                let since = both_absent_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(HOST_IDLE_SHUTDOWN_GRACE_SEC) {
                    coord.shutdown_and_flush(Duration::from_secs(3)).await;
                    shutdown_flag.store(true, Ordering::Release);
                    break;
                }
            }
        }

        coord.shutdown_and_flush(Duration::from_secs(3)).await;
        server.shutdown();
        cleanup_host_info_if_mine(&info_path);
        append_conversation_log("host_stopped", &format!("pid={}", std::process::id()));
    });
}

pub fn read_conversation_host_info() -> Option<ConversationHostInfo> {
    let raw = fs::read_to_string(conversation_host_info_file_path()).ok()?;
    serde_json::from_str::<ConversationHostInfo>(&raw).ok()
}

fn verify_health_response_json(body: &[u8], expected_pid: u32) -> bool {
    let Ok(val) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    let service = val.get("service").and_then(|v| v.as_str()).unwrap_or("");
    let pid = val.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    ok && service == HOST_HEALTH_SERVICE_ID && pid == expected_pid
}

async fn check_conversation_host_health(port: u16, expected_pid: u32) -> bool {
    let addr = format!("127.0.0.1:{}", port);
    let req = format!(
        "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        port
    );
    let fut = async {
        let mut stream = TcpStream::connect(&addr).await.ok()?;
        stream.write_all(req.as_bytes()).await.ok()?;
        stream.flush().await.ok()?;
        let (code, _, body) = read_http_response_raw(&mut stream).await.ok()?;
        Some(code == 200 && verify_health_response_json(&body, expected_pid))
    };
    tokio::time::timeout(Duration::from_millis(800), fut)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// 共有会話ホストが起動中であればその 127.0.0.1 URL を返し、未起動ならヘッドレス起動して URL を返す。
pub async fn ensure_conversation_host_running() -> Result<String, String> {
    if let Some(info) = read_conversation_host_info() {
        if check_conversation_host_health(info.port, info.pid).await {
            return Ok(format!("http://127.0.0.1:{}/", info.port));
        }
    }

    if !ipc_sync::is_conversation_host_running() {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe error: {}", e))?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--conversation-host");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x00000008;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
        }
        cmd.spawn()
            .map_err(|e| format!("会話モードホストの起動に失敗しました: {}", e))?;
    }

    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Some(info) = read_conversation_host_info() {
            if check_conversation_host_health(info.port, info.pid).await {
                return Ok(format!("http://127.0.0.1:{}/", info.port));
            }
        }
    }

    Err("会話モードホスト（127.0.0.1）の起動確認がタイムアウトしました。".to_string())
}

/// 稼働中の共有会話ホストへ `POST /api/mode/enter` を送信し、会話モード開始時点で両単体マスコットを格納（非表示）にする。
pub async fn request_board_mode_enter() -> Result<(), String> {
    let Some(info) = read_conversation_host_info() else {
        return Err("conversation_host_info.json が見つかりません".to_string());
    };
    let addr = format!("127.0.0.1:{}", info.port);
    let body = b"{}";
    let req = format!(
        "POST /api/mode/enter HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: http://127.0.0.1:{}\r\nX-Conversation-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        info.port,
        info.port,
        info.csrf_token,
        body.len()
    );
    let fut = async {
        let mut stream = TcpStream::connect(&addr)
            .await
            .map_err(|e| format!("connect {} failed: {}", addr, e))?;
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("write head failed: {}", e))?;
        stream
            .write_all(body)
            .await
            .map_err(|e| format!("write body failed: {}", e))?;
        stream
            .flush()
            .await
            .map_err(|e| format!("flush failed: {}", e))?;
        let (code, _, _) = read_http_response_raw(&mut stream).await?;
        if code != 200 {
            return Err(format!("/api/mode/enter HTTP {}", code));
        }
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(6), fut)
        .await
        .map_err(|_| "/api/mode/enter timeout".to_string())?
}

// ==========================================
// 8. 単体・結合回帰テスト
// ==========================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn temp_store_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mascot_conv_host_test_{}_{}",
            tag,
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_parse_relay_reply_strict_fail_closed() {
        // 1. 正常: Muse -> Gemini
        assert_eq!(
            parse_relay_reply("Geminiに返信して\nこんにちは！\n2行目だよ", "muse"),
            RelayParseOutcome::Relay {
                target: "gemini".to_string(),
                body: "こんにちは！\n2行目だよ".to_string(),
                decision: "relay_to_gemini",
                detected_first_line: "Geminiに返信して".to_string(),
            }
        );

        // 2. 正常: Gemini -> Muse (CRLF 許容)
        assert_eq!(
            parse_relay_reply("Museに返信して\r\n了解しました。", "gemini"),
            RelayParseOutcome::Relay {
                target: "muse".to_string(),
                body: "了解しました。".to_string(),
                decision: "relay_to_muse",
                detected_first_line: "Museに返信して".to_string(),
            }
        );

        // 3. 自己宛ては fail-closed で停止
        match parse_relay_reply("Museに返信して\n自分へ送るな", "muse") {
            RelayParseOutcome::Stop { decision, .. } => assert_eq!(decision, "stop_self_addressed"),
            other => panic!("expected Stop(self_addressed), got {:?}", other),
        }

        // 4. 本文空は停止
        match parse_relay_reply("Geminiに返信して\n   \n", "muse") {
            RelayParseOutcome::Stop { decision, .. } => assert_eq!(decision, "stop_empty_body"),
            other => panic!("expected Stop(empty_body), got {:?}", other),
        }

        // 5. 曖昧 Prefix（前後空白・句読点・装飾・引用符・旧形式）はすべて停止
        for bad in [
            " Geminiに返信して\n本文",
            "Geminiに返信して \n本文",
            "　Geminiに返信して\n本文",
            "Geminiに返信して。\n本文",
            "**Geminiに返信して**\n本文",
            "「Geminiに返信して」\n本文",
            "[[relay:gemini]]\n本文",
        ] {
            match parse_relay_reply(bad, "muse") {
                RelayParseOutcome::Stop { decision, .. } => {
                    assert_eq!(decision, "stop_ambiguous_prefix", "input={:?}", bad);
                }
                other => panic!("expected Stop(ambiguous) for {:?}, got {:?}", bad, other),
            }
        }

        // 6. Prefix なし・1行目感情タグは停止
        for stop_case in [
            "ここで終わりにしよう！",
            "[happy] Geminiに返信して\n楽しそうだね",
            "",
        ] {
            match parse_relay_reply(stop_case, "muse") {
                RelayParseOutcome::Stop { .. } => {}
                other => panic!("expected Stop for {:?}, got {:?}", stop_case, other),
            }
        }
    }

    #[test]
    fn test_validate_board_http_request_csrf_and_host() {
        let mut h = HashMap::new();
        h.insert("host".to_string(), "127.0.0.1:45678".to_string());
        assert!(validate_board_http_request("GET", &h, 45678, "secret").is_ok());

        // 不正 Host 拒否
        h.insert("host".to_string(), "evil.example:45678".to_string());
        assert!(validate_board_http_request("GET", &h, 45678, "secret").is_err());

        // POST は CSRF トークン＆同一 Origin 必須
        h.insert("host".to_string(), "127.0.0.1:45678".to_string());
        h.insert("origin".to_string(), "http://127.0.0.1:45678".to_string());
        assert!(validate_board_http_request("POST", &h, 45678, "secret").is_err());

        h.insert("x-conversation-token".to_string(), "secret".to_string());
        assert!(validate_board_http_request("POST", &h, 45678, "secret").is_ok());

        // 外部 Origin は CSRF があっても拒否
        h.insert("origin".to_string(), "https://evil.example".to_string());
        assert!(validate_board_http_request("POST", &h, 45678, "secret").is_err());
    }

    /// モック HTTP MCP サーバーを 127.0.0.1:0 で起動し、送信回数と返信スクリプトを制御するテストハーネス
    async fn spawn_mock_mcp_server(
        provider_name: &'static str,
        replies: Vec<Result<String, String>>,
        send_fail_on_call: Option<usize>,
        reply_delay_ms: u64,
    ) -> (u16, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let send_count = Arc::new(AtomicUsize::new(0));
        let received_prompts = Arc::new(Mutex::new(Vec::<String>::new()));
        let replies_arc = Arc::new(Mutex::new(replies));

        let sc = send_count.clone();
        let rp = received_prompts.clone();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let sc2 = sc.clone();
                let rp2 = rp.clone();
                let rep2 = replies_arc.clone();
                tokio::spawn(async move {
                    let Ok((_, _, _, body)) = read_http_request_raw(&mut stream).await else {
                        return;
                    };
                    let rpc: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
                    let id = rpc.get("id").cloned().unwrap_or(json!(1));
                    let method = rpc.get("method").and_then(|v| v.as_str()).unwrap_or("");
                    let resp_val = if method == "initialize" {
                        json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": "2025-03-26" } })
                    } else if method == "tools/call" {
                        let name = rpc
                            .get("params")
                            .and_then(|p| p.get("name"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if name.ends_with("_send_message") {
                            let idx = sc2.fetch_add(1, Ordering::AcqRel);
                            let txt = rpc
                                .get("params")
                                .and_then(|p| p.get("arguments"))
                                .and_then(|a| a.get("text"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            rp2.lock().unwrap().push(txt);
                            if send_fail_on_call == Some(idx) {
                                json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "isError": true,
                                        "content": [{ "type": "text", "text": "[DELIVERY_UNCONFIRMED] 配信不明" }]
                                    }
                                })
                            } else {
                                let jid = format!("job-{}-{}", provider_name, idx);
                                json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "isError": false,
                                        "content": [{ "type": "text", "text": format!("送信しました（job_id: {}）", jid) }]
                                    }
                                })
                            }
                        } else {
                            if reply_delay_ms > 0 {
                                tokio::time::sleep(Duration::from_millis(reply_delay_ms)).await;
                            }
                            let next = {
                                let mut g = rep2.lock().unwrap();
                                if g.is_empty() {
                                    Ok("終了します".to_string())
                                } else {
                                    g.remove(0)
                                }
                            };
                            match next {
                                Ok(t) => json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": { "isError": false, "content": [{ "type": "text", "text": t }] }
                                }),
                                Err(e) => json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": { "isError": true, "content": [{ "type": "text", "text": e }] }
                                }),
                            }
                        }
                    } else {
                        json!({ "jsonrpc": "2.0", "id": id, "result": {} })
                    };
                    let bytes = resp_val.to_string().into_bytes();
                    write_http_response(&mut stream, 200, "OK", "application/json", &bytes).await;
                });
            }
        });
        (port, send_count, received_prompts, handle)
    }

    fn make_profile(key: &str, display: &str, avatar: &str, port: u16) -> ProviderMcpProfile {
        ProviderMcpProfile {
            provider_key: key.to_string(),
            display_name: display.to_string(),
            avatar_name: avatar.to_string(),
            tool_prefix: key.to_string(),
            mcp_enabled: true,
            mcp_port: port,
            mcp_auth_token: "test-token".to_string(),
            process_running: true,
            ready: true,
            reason: None,
            default_tts_enabled: true,
            voice_snapshot: json!({ "enabled": true, "engine": "speech_cpp", "voice": key, "volume": 80 }),
        }
    }

    async fn wait_until_stopped(coord: &ConversationCoordinator) {
        for _ in 0..100 {
            if !coord.is_running() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("conversation did not stop in time");
    }

    #[tokio::test]
    async fn test_relay_prefix_handoff_and_stop_without_prefix_and_jsonl_reload() {
        let dir = temp_store_dir("handoff");
        let (m_port, m_cnt, m_prompts, m_h) = spawn_mock_mcp_server(
            "muse",
            vec![
                Ok("Geminiに返信して\nコーヒー派だよ！".to_string()),
                Ok("じゃあそれで決まりだね！".to_string()), // Prefix なし → ここで停止
            ],
            None,
            0,
        )
        .await;
        let (g_port, g_cnt, g_prompts, g_h) = spawn_mock_mcp_server(
            "gemini",
            vec![Ok("Museに返信して\n紅茶もおすすめですよ。".to_string())],
            None,
            0,
        )
        .await;

        let store = ConversationStore::new(dir.clone());
        let coord = ConversationCoordinator::with_profile_loader(
            store,
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port),
                )
            }),
        );

        let tid = coord.start_relay_conversation("コーヒー vs 紅茶", "muse", 5).unwrap();
        wait_until_stopped(&coord).await;

        assert_eq!(m_cnt.load(Ordering::Acquire), 2);
        assert_eq!(g_cnt.load(Ordering::Acquire), 1);
        // 方式 B 検証：初回送信時だけ手順説明が入り、Muse の 2 回目には手順説明が重複しないこと
        {
            let mp = m_prompts.lock().unwrap();
            assert!(mp[0].contains("【会話モード開始"));
            assert!(!mp[1].contains("【会話モード開始"));
            let gp = g_prompts.lock().unwrap();
            assert!(gp[0].contains("【会話モード開始"));
        }

        // 新規 Store インスタンスから JSONL 再読込（掲示板を閉じても再表示できる検証）
        let reloaded = ConversationStore::new(dir.clone()).load_thread(&tid).unwrap();
        assert_eq!(reloaded.posts.len(), 3);
        assert_eq!(reloaded.posts[0].speaker_name, "ラッキー");
        assert_eq!(reloaded.posts[0].target.as_deref(), Some("gemini"));
        assert_eq!(reloaded.posts[0].body, "コーヒー派だよ！");
        assert_eq!(reloaded.posts[0].raw_text, "Geminiに返信して\nコーヒー派だよ！");
        assert_eq!(reloaded.posts[0].prefix_decision, "relay_to_gemini");
        assert_eq!(reloaded.posts[2].target, None);
        assert_eq!(reloaded.posts[2].prefix_decision, "stop_no_prefix");
        assert_eq!(
            reloaded.stopped.as_ref().map(|s| s.reason.as_str()),
            Some("no_prefix")
        );
        assert_eq!(
            reloaded.stopped.as_ref().and_then(|s| s.sub_reason.as_deref()),
            Some("stop_no_prefix")
        );

        m_h.abort();
        g_h.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_relay_stops_at_max_5_rounds() {
        let dir = temp_store_dir("max5");
        let muse_replies = (0..8)
            .map(|i| Ok(format!("Geminiに返信して\nMuse発言{}", i + 1)))
            .collect();
        let gemini_replies = (0..8)
            .map(|i| Ok(format!("Museに返信して\nGemini発言{}", i + 1)))
            .collect();

        let (m_port, m_cnt, _, m_h) = spawn_mock_mcp_server("muse", muse_replies, None, 0).await;
        let (g_port, g_cnt, _, g_h) =
            spawn_mock_mcp_server("gemini", gemini_replies, None, 0).await;

        let store = ConversationStore::new(dir.clone());
        let coord = ConversationCoordinator::with_profile_loader(
            store,
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port),
                )
            }),
        );

        let tid = coord.start_relay_conversation("5往復テスト", "muse", 5).unwrap();
        wait_until_stopped(&coord).await;

        assert_eq!(m_cnt.load(Ordering::Acquire), 5);
        assert_eq!(g_cnt.load(Ordering::Acquire), 5);
        let detail = coord.store.load_thread(&tid).unwrap();
        assert_eq!(detail.posts.len(), 10);
        assert_eq!(
            detail.stopped.as_ref().map(|s| s.reason.as_str()),
            Some("max_rounds")
        );

        m_h.abort();
        g_h.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_relay_stops_immediately_on_stop_button_and_never_retries_uncertain_send() {
        // A. 停止ボタンで即停止
        let dir1 = temp_store_dir("stopbtn");
        let (m_port1, m_cnt1, _, m_h1) = spawn_mock_mcp_server(
            "muse",
            vec![Ok("Geminiに返信して\n長考応答".to_string())],
            None,
            400,
        )
        .await;
        let (g_port1, g_cnt1, _, g_h1) = spawn_mock_mcp_server("gemini", vec![], None, 0).await;

        let coord1 = ConversationCoordinator::with_profile_loader(
            ConversationStore::new(dir1.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port1),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port1),
                )
            }),
        );
        let tid1 = coord1.start_relay_conversation("停止テスト", "muse", 5).unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(coord1.request_stop("test_btn"));
        wait_until_stopped(&coord1).await;

        assert_eq!(m_cnt1.load(Ordering::Acquire), 1);
        assert_eq!(g_cnt1.load(Ordering::Acquire), 0);
        let d1 = coord1.store.load_thread(&tid1).unwrap();
        assert_eq!(
            d1.stopped.as_ref().map(|s| s.reason.as_str()),
            Some("human_stop")
        );
        assert!(!d1.stopped.as_ref().unwrap().possible_sent);
        m_h1.abort();
        g_h1.abort();
        let _ = fs::remove_dir_all(&dir1);

        // B. 送信不明時は自動再送ゼロで即停止し、理由を JSONL に残す
        let dir2 = temp_store_dir("uncertain");
        let (m_port2, m_cnt2, _, m_h2) =
            spawn_mock_mcp_server("muse", vec![], Some(0), 0).await;
        let (g_port2, g_cnt2, _, g_h2) = spawn_mock_mcp_server("gemini", vec![], None, 0).await;

        let coord2 = ConversationCoordinator::with_profile_loader(
            ConversationStore::new(dir2.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port2),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port2),
                )
            }),
        );
        let tid2 = coord2.start_relay_conversation("送信不明テスト", "muse", 5).unwrap();
        wait_until_stopped(&coord2).await;

        assert_eq!(m_cnt2.load(Ordering::Acquire), 1, "自動再送してはならない");
        assert_eq!(g_cnt2.load(Ordering::Acquire), 0);
        let d2 = coord2.store.load_thread(&tid2).unwrap();
        assert_eq!(
            d2.stopped.as_ref().map(|s| s.reason.as_str()),
            Some("send_uncertain")
        );
        assert!(d2.stopped.as_ref().unwrap().detail.contains("DELIVERY_UNCONFIRMED"));

        m_h2.abort();
        g_h2.abort();
        let _ = fs::remove_dir_all(&dir2);
    }

    async fn spawn_stalling_mcp_server(
        stall_stage: &'static str,
        stall_ms: u64,
    ) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let Ok((_, _, _, body)) = read_http_request_raw(&mut stream).await else {
                        return;
                    };
                    let rpc: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
                    let id = rpc.get("id").cloned().unwrap_or(json!(1));
                    let method = rpc.get("method").and_then(|v| v.as_str()).unwrap_or("");
                    if method == "initialize" {
                        if stall_stage == "initialize" {
                            tokio::time::sleep(Duration::from_millis(stall_ms)).await;
                        }
                        let resp = json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": "2025-03-26" } });
                        let _ = write_http_response(
                            &mut stream,
                            200,
                            "OK",
                            "application/json",
                            resp.to_string().as_bytes(),
                        )
                        .await;
                    } else if method == "tools/call" {
                        if stall_stage == "send_message" {
                            tokio::time::sleep(Duration::from_millis(stall_ms)).await;
                        }
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": { "isError": false, "content": [{ "type": "text", "text": "job_id: stall-job" }] }
                        });
                        let _ = write_http_response(
                            &mut stream,
                            200,
                            "OK",
                            "application/json",
                            resp.to_string().as_bytes(),
                        )
                        .await;
                    }
                });
            }
        });
        (port, handle)
    }

    #[tokio::test]
    async fn test_stop_interrupts_initialize_and_send_message_immediately() {
        // 1. initialize が 5 秒詰まっていても停止ボタンで即停止（user_stopped）
        let dir1 = temp_store_dir("stall_init");
        let (m_port1, m_h1) = spawn_stalling_mcp_server("initialize", 5000).await;
        let (g_port1, _, _, g_h1) = spawn_mock_mcp_server("gemini", vec![], None, 0).await;
        let coord1 = ConversationCoordinator::with_profile_loader(
            ConversationStore::new(dir1.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port1),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port1),
                )
            }),
        );
        let tid1 = coord1.start_relay_conversation("init停止テスト", "muse", 5).unwrap();
        tokio::time::sleep(Duration::from_millis(60)).await;
        let stop_t0 = Instant::now();
        assert!(coord1.request_stop("test_init_stop"));
        wait_until_stopped(&coord1).await;
        assert!(
            stop_t0.elapsed() < Duration::from_millis(800),
            "initialize 中も即停止すべき: {:?}",
            stop_t0.elapsed()
        );
        let d1 = coord1.store.load_thread(&tid1).unwrap();
        assert_eq!(
            d1.stopped.as_ref().map(|s| s.reason.as_str()),
            Some("human_stop")
        );
        assert!(!d1.stopped.as_ref().unwrap().possible_sent);
        m_h1.abort();
        g_h1.abort();
        let _ = fs::remove_dir_all(&dir1);

        // 2. send_message が 5 秒詰まっていても即停止し、「送信済みの可能性あり」と区別して記録する
        let dir2 = temp_store_dir("stall_send");
        let (m_port2, m_h2) = spawn_stalling_mcp_server("send_message", 5000).await;
        let (g_port2, _, _, g_h2) = spawn_mock_mcp_server("gemini", vec![], None, 0).await;
        let coord2 = ConversationCoordinator::with_profile_loader(
            ConversationStore::new(dir2.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port2),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port2),
                )
            }),
        );
        let tid2 = coord2.start_relay_conversation("send停止テスト", "muse", 5).unwrap();
        tokio::time::sleep(Duration::from_millis(90)).await;
        let stop_t1 = Instant::now();
        assert!(coord2.request_stop("test_send_stop"));
        wait_until_stopped(&coord2).await;
        assert!(
            stop_t1.elapsed() < Duration::from_millis(800),
            "send_message 中も即停止すべき: {:?}",
            stop_t1.elapsed()
        );
        let d2 = coord2.store.load_thread(&tid2).unwrap();
        assert_eq!(
            d2.stopped.as_ref().map(|s| s.reason.as_str()),
            Some("human_stop")
        );
        assert_eq!(
            d2.stopped.as_ref().and_then(|s| s.sub_reason.as_deref()),
            Some("stopped_during_send")
        );
        assert!(d2.stopped.as_ref().unwrap().possible_sent);
        assert!(d2.stopped.as_ref().unwrap().detail.contains("送信済みの可能性"));
        m_h2.abort();
        g_h2.abort();
        let _ = fs::remove_dir_all(&dir2);
    }

    #[tokio::test]
    async fn test_jsonl_write_failure_stops_fail_closed_without_relay() {
        let dir = temp_store_dir("jsonl_ro");
        let (m_port, _, _, m_h) = spawn_mock_mcp_server(
            "muse",
            vec![Ok("Geminiに返信して\n次のターンへ渡そう".to_string())],
            None,
            180,
        )
        .await;
        let (g_port, g_cnt, _, g_h) = spawn_mock_mcp_server("gemini", vec![], None, 0).await;

        let store = ConversationStore::new(dir.clone());
        let coord = ConversationCoordinator::with_profile_loader(
            store,
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port),
                )
            }),
        );
        let mut sse_rx = coord.subscribe_events();
        let tid = coord.start_relay_conversation("書込失敗テスト", "muse", 5).unwrap();

        // turn_changed が書かれた直後、返信到着前に JSONL を読み取り専用にして post 追記を失敗させる
        tokio::time::sleep(Duration::from_millis(60)).await;
        let jsonl_path = dir.join(format!("{}.jsonl", tid));
        let mut perms = fs::metadata(&jsonl_path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&jsonl_path, perms).unwrap();

        wait_until_stopped(&coord).await;

        assert_eq!(
            g_cnt.load(Ordering::Acquire),
            0,
            "JSONL保存失敗時は次AIへリレーしてはならない"
        );
        let status = coord.status_json();
        assert_eq!(
            status.get("last_stop_reason").and_then(|v| v.as_str()),
            Some("host_error")
        );

        // 未保存の post イベントが SSE へ流れていないことも検証
        let mut saw_post_sse = false;
        while let Ok(msg) = sse_rx.try_recv() {
            if let Ok(v) = serde_json::from_str::<Value>(&msg) {
                if v.get("type").and_then(|t| t.as_str()) == Some("post") {
                    saw_post_sse = true;
                }
            }
        }
        assert!(!saw_post_sse, "JSONLに未保存のpostをSSE配信してはならない");

        let mut perms_rw = fs::metadata(&jsonl_path).unwrap().permissions();
        perms_rw.set_readonly(false);
        let _ = fs::set_permissions(&jsonl_path, perms_rw);
        m_h.abort();
        g_h.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_shutdown_and_flush_writes_final_events_for_active_thread() {
        // A. 通常フラッシュ（有界待機内にリレータスクが host_shutdown を書き切る）
        let dir1 = temp_store_dir("flush_graceful");
        let (m_port1, m_h1) = spawn_stalling_mcp_server("send_message", 5000).await;
        let (g_port1, _, _, g_h1) = spawn_mock_mcp_server("gemini", vec![], None, 0).await;
        let coord1 = ConversationCoordinator::with_profile_loader(
            ConversationStore::new(dir1.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port1),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port1),
                )
            }),
        );
        let tid1 = coord1.start_relay_conversation("終了フラッシュ1", "muse", 5).unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        coord1.shutdown_and_flush(Duration::from_secs(2)).await;

        let reloaded1 = ConversationStore::new(dir1.clone()).load_thread(&tid1).unwrap();
        assert_eq!(
            reloaded1.stopped.as_ref().map(|s| s.reason.as_str()),
            Some("host_error")
        );
        assert_eq!(
            reloaded1.stopped.as_ref().and_then(|s| s.sub_reason.as_deref()),
            Some("host_shutdown")
        );
        let raw1 = fs::read_to_string(dir1.join(format!("{}.jsonl", tid1))).unwrap();
        assert!(raw1.contains("\"type\":\"thread_ended\""));
        m_h1.abort();
        g_h1.abort();
        let _ = fs::remove_dir_all(&dir1);

        // B. 強制タイムアウト時（0ms）もホスト側で同期的に stopped + thread_ended を書き切る
        let dir2 = temp_store_dir("flush_forced");
        let (m_port2, m_h2) = spawn_stalling_mcp_server("initialize", 5000).await;
        let (g_port2, _, _, g_h2) = spawn_mock_mcp_server("gemini", vec![], None, 0).await;
        let coord2 = ConversationCoordinator::with_profile_loader(
            ConversationStore::new(dir2.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port2),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port2),
                )
            }),
        );
        let tid2 = coord2.start_relay_conversation("終了フラッシュ2", "muse", 5).unwrap();
        coord2.shutdown_and_flush(Duration::from_millis(0)).await;

        let reloaded2 = ConversationStore::new(dir2.clone()).load_thread(&tid2).unwrap();
        assert_eq!(
            reloaded2.stopped.as_ref().map(|s| s.reason.as_str()),
            Some("host_error")
        );
        assert_eq!(
            reloaded2.stopped.as_ref().and_then(|s| s.sub_reason.as_deref()),
            Some("host_shutdown")
        );
        let raw2 = fs::read_to_string(dir2.join(format!("{}.jsonl", tid2))).unwrap();
        assert!(raw2.contains("\"type\":\"thread_ended\""));
        m_h2.abort();
        g_h2.abort();
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn test_health_response_verification_rejects_arbitrary_200() {
        let valid = json!({
            "ok": true,
            "service": HOST_HEALTH_SERVICE_ID,
            "pid": 12345,
            "app_version": "2.0.0"
        })
        .to_string();
        assert!(verify_health_response_json(valid.as_bytes(), 12345));
        assert!(!verify_health_response_json(valid.as_bytes(), 99999));
        assert!(!verify_health_response_json(b"{\"ok\":true}", 12345));
        assert!(!verify_health_response_json(
            b"{\"ok\":true,\"service\":\"other-service\",\"pid\":12345}",
            12345
        ));
        assert!(!verify_health_response_json(b"OK", 12345));
    }

    #[test]
    fn test_phase2a_eight_stop_reasons_and_legacy_jsonl_normalization() {
        // 送信エラーの 8 分類判定
        assert_eq!(
            classify_mcp_send_error_text("MCP 送信レート上限（1分あたり最大 3 件）に達したため送信を抑止しました。7 秒後に再試行してください。"),
            (STOP_REASON_RATE_LIMITED, false, Some("mcp_rate_limit"))
        );
        assert_eq!(
            classify_mcp_send_error_text("確認画面（CAPTCHA）が検知されたため送信できません"),
            (STOP_REASON_LOGIN_REQUIRED, false, Some("login_or_challenge"))
        );
        assert_eq!(
            classify_mcp_send_error_text("未ログインのため送信できません"),
            (STOP_REASON_LOGIN_REQUIRED, false, Some("login_or_challenge"))
        );
        assert_eq!(
            classify_mcp_send_error_text("MCP request timeout (25s)"),
            (STOP_REASON_TIMEOUT, true, Some("send_timeout"))
        );
        assert_eq!(
            classify_mcp_send_error_text("[DELIVERY_UNCONFIRMED] 送信不明"),
            (STOP_REASON_SEND_UNCERTAIN, true, Some("send_uncertain"))
        );

        // Phase 1 レガシー JSONL を読み込んでも 8 分類へ正規化されること
        let dir = temp_store_dir("legacy_norm");
        let store = ConversationStore::new(dir.clone());
        let tid = "conv_20261221_legacy1";
        store
            .append_event(
                tid,
                &json!({
                    "type": "thread_started",
                    "seq": 1,
                    "thread_id": tid,
                    "mode": "ai_relay",
                    "participants": ["muse", "gemini"],
                    "title": "旧スレッド",
                    "topic": "旧お題",
                    "first_speaker": "muse",
                    "max_rounds": 5,
                    "display_names": { "muse": "ラッキー", "gemini": "メガネ秘書" },
                    "created_at": "2026-12-21T20:00:00+09:00"
                }),
            )
            .unwrap();
        store
            .append_event(
                tid,
                &json!({
                    "type": "stopped",
                    "seq": 2,
                    "thread_id": tid,
                    "reason": "user_stopped_during_send",
                    "detail": "旧送信中停止",
                    "round": 1,
                    "created_at": "2026-12-21T20:01:00+09:00"
                }),
            )
            .unwrap();
        let loaded = store.load_thread(tid).unwrap();
        let st = loaded.stopped.unwrap();
        assert_eq!(st.reason, STOP_REASON_HUMAN_STOP);
        assert_eq!(st.sub_reason.as_deref(), Some("stopped_during_send"));
        assert!(st.possible_sent);
        let _ = fs::remove_dir_all(&dir);
    }

    struct FullMockCounters {
        send_count: Arc<AtomicUsize>,
        enter_count: Arc<AtomicUsize>,
        exit_count: Arc<AtomicUsize>,
        speak_count: Arc<AtomicUsize>,
        cancel_speech_count: Arc<AtomicUsize>,
        max_concurrent_speech: Arc<AtomicUsize>,
        in_flight_speech: Arc<AtomicUsize>,
    }

    async fn spawn_full_mock_mascot_server(
        provider_name: &'static str,
        replies: Vec<Result<String, String>>,
        send_error_text_on_call: Option<(usize, &'static str)>,
        fail_exit: bool,
        speak_delay_ms: u64,
    ) -> (u16, FullMockCounters, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let counters = FullMockCounters {
            send_count: Arc::new(AtomicUsize::new(0)),
            enter_count: Arc::new(AtomicUsize::new(0)),
            exit_count: Arc::new(AtomicUsize::new(0)),
            speak_count: Arc::new(AtomicUsize::new(0)),
            cancel_speech_count: Arc::new(AtomicUsize::new(0)),
            max_concurrent_speech: Arc::new(AtomicUsize::new(0)),
            in_flight_speech: Arc::new(AtomicUsize::new(0)),
        };
        let replies_arc = Arc::new(Mutex::new(replies));
        let sc = counters.send_count.clone();
        let ec = counters.enter_count.clone();
        let xc = counters.exit_count.clone();
        let spc = counters.speak_count.clone();
        let csc = counters.cancel_speech_count.clone();
        let mcs = counters.max_concurrent_speech.clone();
        let ifs = counters.in_flight_speech.clone();

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let sc2 = sc.clone();
                let ec2 = ec.clone();
                let xc2 = xc.clone();
                let spc2 = spc.clone();
                let csc2 = csc.clone();
                let mcs2 = mcs.clone();
                let ifs2 = ifs.clone();
                let rep2 = replies_arc.clone();

                tokio::spawn(async move {
                    let Ok((_, target, _, body)) = read_http_request_raw(&mut stream).await else {
                        return;
                    };
                    let path = target.split('?').next().unwrap_or(&target);
                    if path == "/internal/conversation/enter" {
                        ec2.fetch_add(1, Ordering::AcqRel);
                        let resp = json!({ "ok": true }).to_string();
                        write_http_response(&mut stream, 200, "OK", "application/json", resp.as_bytes()).await;
                        return;
                    }
                    if path == "/internal/conversation/exit" {
                        xc2.fetch_add(1, Ordering::AcqRel);
                        if fail_exit {
                            let resp = json!({ "ok": false, "error": "window_restore_denied" }).to_string();
                            write_http_response(&mut stream, 500, "Internal Server Error", "application/json", resp.as_bytes()).await;
                        } else {
                            let resp = json!({ "ok": true }).to_string();
                            write_http_response(&mut stream, 200, "OK", "application/json", resp.as_bytes()).await;
                        }
                        return;
                    }
                    if path == "/internal/conversation/cancel_speech" {
                        csc2.fetch_add(1, Ordering::AcqRel);
                        let resp = json!({ "ok": true }).to_string();
                        write_http_response(&mut stream, 200, "OK", "application/json", resp.as_bytes()).await;
                        return;
                    }
                    if path == "/internal/conversation/speak" {
                        spc2.fetch_add(1, Ordering::AcqRel);
                        let cur = ifs2.fetch_add(1, Ordering::AcqRel) + 1;
                        loop {
                            let prev = mcs2.load(Ordering::Acquire);
                            if cur <= prev || mcs2.compare_exchange(prev, cur, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                                break;
                            }
                        }
                        if speak_delay_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(speak_delay_ms)).await;
                        }
                        ifs2.fetch_sub(1, Ordering::AcqRel);
                        let resp = json!({ "ok": true, "status": "completed", "detail": "" }).to_string();
                        write_http_response(&mut stream, 200, "OK", "application/json", resp.as_bytes()).await;
                        return;
                    }

                    let rpc: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
                    let id = rpc.get("id").cloned().unwrap_or(json!(1));
                    let method = rpc.get("method").and_then(|v| v.as_str()).unwrap_or("");
                    let resp_val = if method == "initialize" {
                        json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": "2025-03-26" } })
                    } else if method == "tools/call" {
                        let name = rpc.get("params").and_then(|p| p.get("name")).and_then(|v| v.as_str()).unwrap_or("");
                        if name.ends_with("_send_message") {
                            let idx = sc2.fetch_add(1, Ordering::AcqRel);
                            if let Some((fail_idx, err_txt)) = send_error_text_on_call {
                                if fail_idx == idx {
                                    json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": { "isError": true, "content": [{ "type": "text", "text": err_txt }] }
                                    })
                                } else {
                                    json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": { "isError": false, "content": [{ "type": "text", "text": format!("job_id: job-{}-{}", provider_name, idx) }] }
                                    })
                                }
                            } else {
                                json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": { "isError": false, "content": [{ "type": "text", "text": format!("job_id: job-{}-{}", provider_name, idx) }] }
                                })
                            }
                        } else {
                            let next = {
                                let mut g = rep2.lock().unwrap();
                                if g.is_empty() { Ok("終了".to_string()) } else { g.remove(0) }
                            };
                            match next {
                                Ok(t) => json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": false, "content": [{ "type": "text", "text": t }] } }),
                                Err(e) => json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": true, "content": [{ "type": "text", "text": e }] } }),
                            }
                        }
                    } else {
                        json!({ "jsonrpc": "2.0", "id": id, "result": {} })
                    };
                    let bytes = resp_val.to_string().into_bytes();
                    write_http_response(&mut stream, 200, "OK", "application/json", &bytes).await;
                });
            }
        });
        (port, counters, handle)
    }

    #[tokio::test]
    async fn test_phase2a_rate_pacer_cooldown_and_rate_limited_no_retry() {
        // 1. Pacer 単体検証（最小間隔 & 窓内 3 件上限）
        let cfg = RatePacerConfig {
            min_interval: Duration::from_secs(12),
            window: Duration::from_secs(62),
            max_per_window: 3,
        };
        let mut pacer = ProviderRatePacer::default();
        let t0 = Instant::now();
        assert_eq!(pacer.compute_wait("gemini", t0, cfg), Duration::ZERO);
        pacer.record_send("gemini", t0);
        assert_eq!(pacer.compute_wait("gemini", t0 + Duration::from_secs(5), cfg), Duration::from_secs(7));
        pacer.record_send("gemini", t0 + Duration::from_secs(12));
        pacer.record_send("gemini", t0 + Duration::from_secs(24));
        // 3 件送信後は t0 + 62s まで待機が必要
        assert_eq!(pacer.compute_wait("gemini", t0 + Duration::from_secs(36), cfg), Duration::from_secs(26));

        // 2. 実リレーで MCP レート上限エラーが返った際、rate_limited として非再送即停止すること
        let dir1 = temp_store_dir("rate_limited");
        let (m_port, m_c, m_h) = spawn_full_mock_mascot_server(
            "muse",
            vec![Ok("Geminiに返信して\nお題よろしく！".to_string())],
            None,
            false,
            0,
        )
        .await;
        let (g_port, g_c, g_h) = spawn_full_mock_mascot_server(
            "gemini",
            vec![],
            Some((0, "MCP 送信レート上限（1分あたり最大 3 件）に達したため送信を抑止しました。7 秒後に再試行してください。")),
            false,
            0,
        )
        .await;
        let coord = ConversationCoordinator::with_options(
            ConversationStore::new(dir1.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port),
                )
            }),
            RatePacerConfig::disabled_for_test(),
            false,
            Duration::from_secs(5),
        );
        let tid = coord.start_relay_conversation("レート制限テスト", "muse", 5).unwrap();
        wait_until_stopped(&coord).await;
        assert_eq!(m_c.send_count.load(Ordering::Acquire), 1);
        assert_eq!(g_c.send_count.load(Ordering::Acquire), 1, "レート上限時に自動再送してはならない");
        let detail = coord.store.load_thread(&tid).unwrap();
        let st = detail.stopped.unwrap();
        assert_eq!(st.reason, STOP_REASON_RATE_LIMITED);
        assert!(!st.possible_sent);
        m_h.abort();
        g_h.abort();
        let _ = fs::remove_dir_all(&dir1);

        // 3. クールダウン待機中に停止ボタンを押すと即 human_stop で中断されること
        let dir2 = temp_store_dir("cooldown_stop");
        let (m_port2, m_c2, m_h2) = spawn_full_mock_mascot_server(
            "muse",
            vec![
                Ok("Geminiに返信して\n1回目".to_string()),
                Ok("2回目".to_string()),
            ],
            None,
            false,
            0,
        )
        .await;
        let (g_port2, g_c2, g_h2) = spawn_full_mock_mascot_server(
            "gemini",
            vec![Ok("Museに返信して\n返信1".to_string())],
            None,
            false,
            0,
        )
        .await;
        let coord2 = ConversationCoordinator::with_options(
            ConversationStore::new(dir2.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port2),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port2),
                )
            }),
            RatePacerConfig {
                min_interval: Duration::from_secs(5),
                window: Duration::from_secs(60),
                max_per_window: 3,
            },
            false,
            Duration::from_secs(5),
        );
        let tid2 = coord2.start_relay_conversation("クールダウン停止", "muse", 5).unwrap();
        // Muse 1回目 → Gemini 1回目 のあと、Muse 2回目で cooldown に入るまで少し待つ
        let mut saw_cooldown = false;
        for _ in 0..40 {
            if coord2.status_json().get("phase").and_then(|v| v.as_str()) == Some("cooldown") {
                saw_cooldown = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(saw_cooldown, "2回目送信前に cooldown フェーズへ入るべき");
        let t_stop = Instant::now();
        assert!(coord2.request_stop("test_cooldown_stop"));
        wait_until_stopped(&coord2).await;
        assert!(t_stop.elapsed() < Duration::from_millis(800));
        assert_eq!(m_c2.send_count.load(Ordering::Acquire), 1);
        assert_eq!(g_c2.send_count.load(Ordering::Acquire), 1);
        let d2 = coord2.store.load_thread(&tid2).unwrap();
        assert_eq!(d2.stopped.as_ref().map(|s| s.reason.as_str()), Some(STOP_REASON_HUMAN_STOP));
        m_h2.abort();
        g_h2.abort();
        let _ = fs::remove_dir_all(&dir2);
    }

    #[tokio::test]
    async fn test_phase2a_mascot_hide_restore_and_restore_failure_warning() {
        let dir = temp_store_dir("restore_warn");
        let (m_port, m_c, m_h) = spawn_full_mock_mascot_server(
            "muse",
            vec![Ok("これで完了だよ".to_string())],
            None,
            false, // Muse 復元成功
            10,
        )
        .await;
        let (g_port, g_c, g_h) = spawn_full_mock_mascot_server(
            "gemini",
            vec![],
            None,
            true, // Gemini 復元失敗を模擬
            10,
        )
        .await;
        let coord = ConversationCoordinator::with_options(
            ConversationStore::new(dir.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port),
                )
            }),
            RatePacerConfig::disabled_for_test(),
            true,
            Duration::from_secs(5),
        );
        let tid = coord.start_relay_conversation("復元テスト", "muse", 5).unwrap();
        wait_until_stopped(&coord).await;

        assert_eq!(m_c.enter_count.load(Ordering::Acquire), 1);
        assert_eq!(g_c.enter_count.load(Ordering::Acquire), 1);
        assert_eq!(m_c.exit_count.load(Ordering::Acquire), 1);
        assert_eq!(g_c.exit_count.load(Ordering::Acquire), 1);

        let reloaded = ConversationStore::new(dir.clone()).load_thread(&tid).unwrap();
        assert_eq!(reloaded.restore_warnings.len(), 1);
        assert_eq!(reloaded.restore_warnings[0].provider, "gemini");
        assert!(reloaded.restore_warnings[0].detail.contains("window_restore_denied"));

        // 会話モード開始（enter_board_mode）時点で即格納し、exit_board_mode で確実に復元すること
        coord.enter_board_mode().await;
        assert_eq!(m_c.enter_count.load(Ordering::Acquire), 2);
        assert_eq!(g_c.enter_count.load(Ordering::Acquire), 2);
        assert_eq!(
            coord.status_json().get("board_mode_active").and_then(|v| v.as_bool()),
            Some(true)
        );
        coord.exit_board_mode("test_exit").await;
        assert_eq!(m_c.exit_count.load(Ordering::Acquire), 2);
        assert_eq!(g_c.exit_count.load(Ordering::Acquire), 2);
        assert_eq!(
            coord.status_json().get("board_mode_active").and_then(|v| v.as_bool()),
            Some(false)
        );

        m_h.abort();
        g_h.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_phase2a_speech_queue_sequential_timeout_and_stop_cancel() {
        // 1. 順番に 1 レスずつ読み上げ、同時再生が起きないこと＆先読み上限が守られること
        let dir1 = temp_store_dir("speech_seq");
        let (m_port, m_c, m_h) = spawn_full_mock_mascot_server(
            "muse",
            vec![
                Ok("Geminiに返信して\nMuse1".to_string()),
                Ok("Muse2終了".to_string()),
            ],
            None,
            false,
            120,
        )
        .await;
        let (g_port, g_c, g_h) = spawn_full_mock_mascot_server(
            "gemini",
            vec![Ok("Museに返信して\nGemini1".to_string())],
            None,
            false,
            120,
        )
        .await;
        let coord = ConversationCoordinator::with_options(
            ConversationStore::new(dir1.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port),
                )
            }),
            RatePacerConfig::disabled_for_test(),
            true,
            Duration::from_secs(5),
        );
        let tid = coord.start_relay_conversation("読み上げ順次テスト", "muse", 5).unwrap();
        wait_until_stopped(&coord).await;

        assert_eq!(m_c.speak_count.load(Ordering::Acquire), 2);
        assert_eq!(g_c.speak_count.load(Ordering::Acquire), 1);
        assert_eq!(m_c.max_concurrent_speech.load(Ordering::Acquire), 1);
        assert_eq!(g_c.max_concurrent_speech.load(Ordering::Acquire), 1);
        let d1 = coord.store.load_thread(&tid).unwrap();
        assert_eq!(d1.posts.len(), 3);
        m_h.abort();
        g_h.abort();
        let _ = fs::remove_dir_all(&dir1);

        // 2. 読み上げ中に停止ボタンを押すと cancel_speech が呼ばれ、残りの未再生キューは破棄しつつ JSONL ログは保全されること
        let dir2 = temp_store_dir("speech_cancel");
        let (m_port2, m_c2, m_h2) = spawn_full_mock_mascot_server(
            "muse",
            vec![Ok("Geminiに返信して\n長文読み上げ中".to_string())],
            None,
            false,
            3000, // 3 秒かかる読み上げ
        )
        .await;
        let (g_port2, g_c2, g_h2) = spawn_full_mock_mascot_server(
            "gemini",
            vec![Ok("Museに返信して\n2件目返信".to_string())],
            None,
            false,
            3000,
        )
        .await;
        let coord2 = ConversationCoordinator::with_options(
            ConversationStore::new(dir2.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port2),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port2),
                )
            }),
            RatePacerConfig::disabled_for_test(),
            true,
            Duration::from_secs(5),
        );
        let tid2 = coord2.start_relay_conversation("読み上げ停止テスト", "muse", 5).unwrap();
        // 1件目が読み上げ開始するまで待つ
        for _ in 0..40 {
            if m_c2.speak_count.load(Ordering::Acquire) >= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(m_c2.speak_count.load(Ordering::Acquire) >= 1);
        let t_cancel = Instant::now();
        assert!(coord2.request_stop("test_speech_stop"));
        wait_until_stopped(&coord2).await;
        assert!(t_cancel.elapsed() < Duration::from_millis(1000));
        assert!(
            m_c2.cancel_speech_count.load(Ordering::Acquire) >= 1,
            "停止ボタンで cancel_speech が必ず呼ばれるべき"
        );
        assert_eq!(g_c2.speak_count.load(Ordering::Acquire), 0, "未再生キューは破棄されるべき");
        let d2 = coord2.store.load_thread(&tid2).unwrap();
        assert!(d2.posts.len() >= 1, "保存済みレスは JSONL に残るべき");
        m_h2.abort();
        g_h2.abort();
        let _ = fs::remove_dir_all(&dir2);
    }

    #[tokio::test]
    async fn test_phase2a_speech_config_per_participant_timeout_estimate_and_replay_jsonl() {
        // 1. 文字数ベースのレス全体上限見積り & 感情タグ抽出
        assert_eq!(estimate_speech_overall_timeout_secs(0), 45);
        assert!(estimate_speech_overall_timeout_secs(420) >= 170);
        assert_eq!(estimate_speech_overall_timeout_secs(2000), 360);
        assert_eq!(
            extract_emotion_tags("[happy] 楽しいね！ [gentle] 落ち着こう [happy]"),
            vec!["happy".to_string(), "gentle".to_string()]
        );

        // 2. 参加者別 ON/OFF（Muse ON / Gemini OFF）＆ 振り返り再生用 JSONL 全項目の保存検証
        let dir = temp_store_dir("speech_cfg_replay");
        let (m_port, m_c, m_h) = spawn_full_mock_mascot_server(
            "muse",
            vec![Ok("Geminiに返信して\n[happy] ラッキーの発言だよ".to_string())],
            None,
            false,
            10,
        )
        .await;
        let (g_port, g_c, g_h) = spawn_full_mock_mascot_server(
            "gemini",
            vec![Ok("[gentle] メガネ秘書のまとめです".to_string())],
            None,
            false,
            10,
        )
        .await;
        let coord = ConversationCoordinator::with_options(
            ConversationStore::new(dir.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port),
                )
            }),
            RatePacerConfig::disabled_for_test(),
            true,
            Duration::from_secs(5),
        );

        let mut parts = HashMap::new();
        parts.insert("muse".to_string(), true);
        parts.insert("gemini".to_string(), false);
        let cfg = ConversationSpeechConfig {
            enabled: true,
            participants: parts,
        };
        let tid = coord
            .start_relay_conversation_with_speech("読み上げ設定テスト", "muse", 5, Some(cfg))
            .unwrap();
        wait_until_stopped(&coord).await;

        assert_eq!(m_c.speak_count.load(Ordering::Acquire), 1, "Muse は読み上げ ON なので再生されるべき");
        assert_eq!(g_c.speak_count.load(Ordering::Acquire), 0, "Gemini は読み上げ OFF なので再生されないべき");

        let reloaded = ConversationStore::new(dir.clone()).load_thread(&tid).unwrap();
        assert_eq!(reloaded.posts.len(), 2);

        let p1 = &reloaded.posts[0];
        let p2 = &reloaded.posts[1];
        assert!(!p1.post_id.is_empty());
        assert_eq!(p1.reply_to_post_id, None);
        assert_eq!(p2.reply_to_post_id.as_deref(), Some(p1.post_id.as_str()));
        assert_eq!(p1.emotion_tags, vec!["happy".to_string()]);
        assert_eq!(p2.emotion_tags, vec!["gentle".to_string()]);
        assert!(p1.speech_enabled);
        assert!(!p2.speech_enabled);
        assert!(!p1.reply_received_at.is_empty());
        assert_eq!(p1.voice_snapshot.get("voice").and_then(|v| v.as_str()), Some("muse"));
        assert_eq!(p1.speech_status.as_deref(), Some("completed"));
        assert!(p1.speech_started_at.is_some());
        assert!(p1.speech_ended_at.is_some());
        assert_eq!(p2.speech_status.as_deref(), Some("skipped"));
        assert!(p2.speech_reason.as_deref().unwrap_or("").contains("読み上げOFF"));

        m_h.abort();
        g_h.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_phase2a_reply_phase_error_marks_possible_sent_and_exit_board_mode_flushes() {
        // 1. send_message 成功後の get_reply で login_required / rate_limited が返っても possible_sent=true になること
        let dir1 = temp_store_dir("reply_possible_sent");
        let (m_port1, _, m_h1) = spawn_full_mock_mascot_server(
            "muse",
            vec![Err("確認画面（CAPTCHA）が表示されました".to_string())],
            None,
            false,
            0,
        )
        .await;
        let (g_port1, _, g_h1) = spawn_full_mock_mascot_server("gemini", vec![], None, false, 0).await;
        let coord1 = ConversationCoordinator::with_profile_loader(
            ConversationStore::new(dir1.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port1),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port1),
                )
            }),
        );
        let tid1 = coord1.start_relay_conversation("返信フェーズpossible_sent確認", "muse", 5).unwrap();
        wait_until_stopped(&coord1).await;
        let d1 = coord1.store.load_thread(&tid1).unwrap();
        let st1 = d1.stopped.unwrap();
        assert_eq!(st1.reason, STOP_REASON_LOGIN_REQUIRED);
        assert!(st1.possible_sent, "send_message 成功後の返信取得エラーは常に possible_sent=true であるべき");
        m_h1.abort();
        g_h1.abort();
        let _ = fs::remove_dir_all(&dir1);

        // 2. exit_board_mode がタイムアウト abort しても stopped / thread_ended が JSONL へ補完書き出しされること
        let dir2 = temp_store_dir("exit_mode_flush");
        let (m_port2, m_h2) = spawn_stalling_mcp_server("initialize", 5000).await;
        let (g_port2, g_c2, g_h2) = spawn_full_mock_mascot_server("gemini", vec![], None, false, 0).await;
        let coord2 = ConversationCoordinator::with_options(
            ConversationStore::new(dir2.clone()),
            Arc::new(move || {
                (
                    make_profile("muse", "Muse", "ラッキー", m_port2),
                    make_profile("gemini", "Gemini", "メガネ秘書", g_port2),
                )
            }),
            RatePacerConfig::disabled_for_test(),
            true,
            Duration::from_secs(5),
        );
        coord2.enter_board_mode().await;
        let tid2 = coord2.start_relay_conversation("終了ボタン強制フラッシュ", "muse", 5).unwrap();
        coord2.exit_board_mode_with_timeout("board_mode_exit", Duration::from_millis(0)).await;

        assert!(!coord2.is_running());
        assert!(g_c2.exit_count.load(Ordering::Acquire) >= 1);
        let d2 = ConversationStore::new(dir2.clone()).load_thread(&tid2).unwrap();
        let st2 = d2.stopped.unwrap();
        assert_eq!(st2.reason, STOP_REASON_HUMAN_STOP);
        assert_eq!(st2.sub_reason.as_deref(), Some("board_mode_exit"));
        let raw2 = fs::read_to_string(dir2.join(format!("{}.jsonl", tid2))).unwrap();
        assert!(raw2.contains("\"type\":\"thread_ended\""));
        m_h2.abort();
        g_h2.abort();
        let _ = fs::remove_dir_all(&dir2);
    }
}
