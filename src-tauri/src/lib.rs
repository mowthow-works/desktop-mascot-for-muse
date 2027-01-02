use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_autostart::ManagerExt;
use base64::prelude::*;

mod ipc_sync;
mod mcp_server;
mod provider;
mod safety;
pub mod speech_core;
pub mod speech_host;
mod stage_bridge;
mod stage_push_client;
mod tray_icon;

const EMBEDDED_SETTING_JSON: &str = include_str!("../assets/avatars/setting.json");
const EMBEDDED_QUOTES_JSON: &str = include_str!("../assets/avatars/plugin/quotes.json");

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PluginVideoItem {
    pub name: String,
    pub data_url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PluginConfigsPayload {
    pub setting: serde_json::Value,
    pub quotes: serde_json::Value,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AvatarVideoPack {
    pub idle: String,
    pub waking: String,
    pub working: String,
    pub making_something: String,
    pub milestone_level_up: String,
    pub plugins: Vec<PluginVideoItem>,
    pub setting: serde_json::Value,
    pub quotes: serde_json::Value,
}

static NONCE_COUNTER: AtomicU64 = AtomicU64::new(1);
static BRIDGE_TITLE_ROUTER: OnceLock<BridgeTitleRouter> = OnceLock::new();
static BRIDGE_BUSY: AtomicBool = AtomicBool::new(false);
static BRIDGE_SEND_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static SESSION_RELOADING: AtomicBool = AtomicBool::new(false);
static PENDING_POST_RESUME_RECOVERY: AtomicBool = AtomicBool::new(false);
static LAST_OS_POWER_RESUME_MS: AtomicU64 = AtomicU64::new(0);
static POWER_RESUME_APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();

fn bridge_send_lock() -> &'static tokio::sync::Mutex<()> {
    BRIDGE_SEND_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}
const MAIN_TRAY_ID: &str = "main_tray";
static TRAY_PROVIDER_HEADER: OnceLock<MenuItem<tauri::Wry>> = OnceLock::new();
static LAST_TRAY_WARNING_STATE: AtomicBool = AtomicBool::new(false);

fn sync_tray_for_challenge_state(app: &AppHandle, state: &safety::ChallengeState) {
    let warn = tray_icon::is_automation_challenge_warning(state);
    let prev = LAST_TRAY_WARNING_STATE.swap(warn, Ordering::AcqRel);
    if prev == warn {
        return;
    }
    let spec = provider::current_provider();
    if let Some(tray) = app.tray_by_id(MAIN_TRAY_ID) {
        let _ = tray.set_icon(Some(tray_icon::build_tray_icon(spec.id, warn)));
        let _ = tray.set_tooltip(Some(tray_icon::format_tray_tooltip(spec, warn)));
    }
    if let Some(header) = TRAY_PROVIDER_HEADER.get() {
        let _ = header.set_text(tray_icon::format_tray_menu_header(spec, warn));
    }
}

const OS_POWER_RESUME_DEBOUNCE_MS: u64 = 10_000;
const OS_POWER_RESUME_RETRY_DELAYS_MS: &[u64] = &[3_000, 4_000, 8_000];
const OS_POWER_RESUME_STALE_GEN_WAIT_MS: u64 = 15_000;
// 送信前リカバリ待機上限（Issue #93）:
// reload_session_internal は最大で inspect(3s) + wait_ready(15s) + url_restore(15s) = 33s、
// 進行中リロード待機(10s)と合わせて未制限では最悪 43s かかり呼び出し元のタイムアウト再送（二重送信）を招くため、
// 進行中待機 10s・リカバリ全体総上限 20s で打ち切り未送信エラーを返す。
const PRE_SEND_RELOAD_WAIT_TIMEOUT_SECS: u64 = 10;
const PRE_SEND_RECOVERY_TOTAL_TIMEOUT_SECS: u64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreSendPrepareOutcome {
    Ready,
    Reloaded,
    SkippedOrFailed,
    ReloadStillInProgress,
    RecoveryTimedOut,
}

impl PreSendPrepareOutcome {
    /// 未送信のまま安全に再試行すべきフェイルファスト対象エラー文言を返す。
    /// Ready / Reloaded / SkippedOrFailed は送信続行可能（None）。
    pub(crate) fn not_sent_retryable_error(self) -> Option<&'static str> {
        match self {
            Self::ReloadStillInProgress => Some(
                "[NOT_SENT:RELOAD_IN_PROGRESS] セッション画面の再読み込みが完了待ち上限（10秒）を超過したため送信を中断しました。メッセージは未送信のため、少し待ってから安全に再送できます。",
            ),
            Self::RecoveryTimedOut => Some(
                "[NOT_SENT:RECOVERY_TIMEOUT] スリープ復帰後の送信前リカバリが待機上限（20秒）を超過したため送信を中断しました。メッセージは未送信のため、少し待ってから安全に再送できます。",
            ),
            Self::Ready | Self::Reloaded | Self::SkippedOrFailed => None,
        }
    }

    pub(crate) fn as_log_label(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Reloaded => "reloaded",
            Self::SkippedOrFailed => "skipped_or_failed",
            Self::ReloadStillInProgress => "reload_in_progress",
            Self::RecoveryTimedOut => "recovery_timed_out",
        }
    }
}

/// 送信診断ログ用の経過秒トラッカー (Issue #134)
static LAST_BRIDGE_SEND_EPOCH_SECS: AtomicU64 = AtomicU64::new(0);
static LAST_SESSION_UNFOCUSED_EPOCH_SECS: AtomicU64 = AtomicU64::new(0);

fn now_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn elapsed_secs_since_atomic(tracker: &AtomicU64, now_secs: u64) -> Option<u64> {
    let prev = tracker.load(Ordering::Acquire);
    if prev == 0 || now_secs < prev {
        None
    } else {
        Some(now_secs - prev)
    }
}

/// 診断ログに会話本文や自由文言が絶対に混入しないよう、既知の列挙値へ丸める (Issue #134)
fn sanitize_diagnostic_enum(raw: Option<&str>) -> &'static str {
    match raw.map(|s| s.trim()) {
        Some("visible") => "visible",
        Some("hidden") => "hidden",
        Some("prerender") => "prerender",
        Some("idle") => "idle",
        Some("thinking") => "thinking",
        Some("working") => "working",
        Some("making") => "making",
        Some("done") => "done",
        Some("ready") => "ready",
        Some("logged_out") => "logged_out",
        Some("button") => "button",
        Some("enter") => "enter",
        Some("execCommand") => "execCommand",
        Some("paste") => "paste",
        Some("dom_paragraphs") => "dom_paragraphs",
        _ => "unknown",
    }
}

fn should_run_pre_send_resume_recovery(
    pending_recovery: bool,
    is_visible: bool,
    is_minimized: bool,
    is_focused: bool,
) -> bool {
    pending_recovery && !is_session_foreground_active(is_visible, is_minimized, is_focused, false)
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn should_accept_power_resume_event(last_resume_ms: u64, now_ms: u64, debounce_ms: u64) -> bool {
    last_resume_ms == 0 || now_ms.saturating_sub(last_resume_ms) >= debounce_ms
}

fn plan_power_resume_retry_delay_ms(attempt_index: usize) -> Option<u64> {
    OS_POWER_RESUME_RETRY_DELAYS_MS.get(attempt_index).copied()
}

fn is_session_foreground_active(
    is_visible: bool,
    is_minimized: bool,
    is_focused: bool,
    doc_has_focus: bool,
) -> bool {
    is_visible && !is_minimized && (is_focused || doc_has_focus)
}

fn is_stale_generating_after_resume(
    before_text: Option<&str>,
    after_text: Option<&str>,
    is_generating_after: bool,
    has_draft: bool,
    is_foreground_active: bool,
    mcp_pending: bool,
) -> bool {
    !is_foreground_active
        && !has_draft
        && !mcp_pending
        && is_generating_after
        && before_text == after_text
}

struct SessionReloadGuard;
impl Drop for SessionReloadGuard {
    fn drop(&mut self) {
        SESSION_RELOADING.store(false, Ordering::Release);
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SessionReloadResult {
    pub executed: bool,
    pub success: bool,
    pub reason: String,
    pub skipped_reason: Option<String>,
    pub before_url: String,
    pub after_url: String,
    pub url_matched: bool,
    pub ready: bool,
}

pub fn format_recovery_log_line(timestamp: &str, event: &str, detail: &str) -> String {
    format!("[{}] [{}] {}\n", timestamp, event, detail)
}

pub fn append_recovery_log_to_path(log_path: &std::path::Path, event: &str, detail: &str) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(log_path) {
        if meta.len() > 1_048_576 {
            let old_path = log_path.with_extension("log.old");
            let _ = fs::remove_file(&old_path);
            let _ = fs::rename(log_path, &old_path);
        }
    }
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let line = format_recovery_log_line(&ts, event, detail);
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(log_path) {
        use std::io::Write;
        let _ = file.write_all(line.as_bytes());
    }
}

pub(crate) fn append_recovery_log(app: &AppHandle, event: &str, detail: &str) {
    if let Some(log_path) = provider::resolve_provider_log_path(app) {
        append_recovery_log_to_path(&log_path, event, detail);
    }
}

static SESSION_WAS_LOGGED_OUT: AtomicBool = AtomicBool::new(false);

/// ブリッジの detect_challenge / check_health.challenge 応答を評価し、
/// 検知時は ChallengeGate を停止状態へ遷移させて全進行中 MCP ジョブを終了・ログ記録・UI 通知する。
///
/// 未ログイン状態での利用者手動ログイン操作中（セッション可視中）に 2FA を踏んだ場合のみ
/// origin="manual_login" と記録し、ログイン完了確認後に自動解除できるようにする。
/// 自動化・バックグラウンド由来のチャレンジは常に origin="automation"（自動再開絶対禁止）。
pub(crate) fn evaluate_challenge_from_bridge_value(
    app: &AppHandle,
    val: &serde_json::Value,
) -> bool {
    let detected = val
        .get("detected")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !detected {
        return false;
    }
    let kind = val
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("bot_check");
    let reason = val
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or("確認画面（CAPTCHA / 本人確認等）を検知しました");
    let url = val.get("url").and_then(|v| v.as_str()).unwrap_or("");
    let matched_selector = val
        .get("matched_selector")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let session_visible = app
        .get_webview_window("session")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let origin = if session_visible
        && SESSION_WAS_LOGGED_OUT.load(Ordering::Acquire)
        && (kind == "mfa" || kind == "account_verify")
    {
        "manual_login"
    } else {
        "automation"
    };

    let (changed, state) =
        safety::trip_challenge_gate_with_origin(kind, reason, url, matched_selector, origin);
    let mcp_err = state.format_mcp_error();
    mcp_server::fail_all_pending_jobs_for_challenge(&mcp_err);
    sync_tray_for_challenge_state(app, &state);

    if changed {
        append_recovery_log(
            app,
            "challenge_detected",
            &format!(
                "kind={}, origin={}, selector={}, url={}, reason={}",
                state.kind, state.origin, state.matched_selector, state.url, state.reason
            ),
        );
        if let Some(main_win) = app.get_webview_window("main") {
            let _ = main_win.emit("challenge-state-changed", &state);
        }
    }
    true
}

const BRIDGE_TITLE_ENTRY_TTL: Duration = Duration::from_secs(60);

/// `document.title` ブリッジ応答のプレフィックスを解析し、配送先スロットキーを返す (Issue #124)。
/// 通常ページタイトル（`"Google Gemini"` や会話タイトル更新等）は `None` を返して完全に無視する。
fn parse_bridge_title_key(title: &str) -> Option<String> {
    if let Some(rest) = title.strip_prefix("__MASCOT_RES__:") {
        let (nonce, _) = rest.split_once(':')?;
        if !nonce.is_empty() {
            return Some(format!("res:{}", nonce));
        }
        return None;
    }
    if let Some(rest) = title.strip_prefix("__MASCOT_CHUNK_READY__:") {
        let (nonce, _) = rest.split_once(':')?;
        if !nonce.is_empty() {
            return Some(format!("res:{}", nonce));
        }
        return None;
    }
    if let Some(rest) = title.strip_prefix("__MASCOT_CHUNK__:") {
        let (nonce, after_nonce) = rest.split_once(':')?;
        let (idx, _) = after_nonce.split_once(':')?;
        if !nonce.is_empty() && !idx.is_empty() {
            return Some(format!("chunk:{}:{}", nonce, idx));
        }
        return None;
    }
    None
}

struct BridgeTitleRouterInner {
    waiters: std::collections::HashMap<String, (Instant, tokio::sync::oneshot::Sender<String>)>,
    buffered: std::collections::HashMap<String, (Instant, String)>,
}

/// `nonce` 別に `tokio::sync::oneshot` で応答を配送するブリッジタイトルルーター (Issue #124)。
/// - `__MASCOT_` プレフィックスのみ受理し、通常ページタイトルや別 `nonce` の `cleanup` による競合破壊を構造的に防止する。
/// - タイムアウト時の明示的キャンセルに加え、TTL 超過エントリを定期掃除してリークを防ぐ。
struct BridgeTitleRouter {
    inner: Mutex<BridgeTitleRouterInner>,
}

impl BridgeTitleRouter {
    fn new() -> Self {
        Self {
            inner: Mutex::new(BridgeTitleRouterInner {
                waiters: std::collections::HashMap::new(),
                buffered: std::collections::HashMap::new(),
            }),
        }
    }

    fn sweep_expired_locked(inner: &mut BridgeTitleRouterInner, now: Instant) {
        inner
            .waiters
            .retain(|_, (created, _)| now.saturating_duration_since(*created) < BRIDGE_TITLE_ENTRY_TTL);
        inner
            .buffered
            .retain(|_, (created, _)| now.saturating_duration_since(*created) < BRIDGE_TITLE_ENTRY_TTL);
    }

    fn register(&self, key: &str) -> tokio::sync::oneshot::Receiver<String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if let Ok(mut g) = self.inner.lock() {
            let now = Instant::now();
            Self::sweep_expired_locked(&mut g, now);
            if let Some((_, val)) = g.buffered.remove(key) {
                let _ = tx.send(val);
            } else {
                g.waiters.insert(key.to_string(), (now, tx));
            }
        }
        rx
    }

    fn deliver(&self, title: &str) -> bool {
        let Some(key) = parse_bridge_title_key(title) else {
            return false;
        };
        if let Ok(mut g) = self.inner.lock() {
            let now = Instant::now();
            Self::sweep_expired_locked(&mut g, now);
            if let Some((_, tx)) = g.waiters.remove(&key) {
                let _ = tx.send(title.to_string());
            } else {
                g.buffered.insert(key, (now, title.to_string()));
            }
            return true;
        }
        false
    }

    fn cancel(&self, key: &str) {
        if let Ok(mut g) = self.inner.lock() {
            g.waiters.remove(key);
            g.buffered.remove(key);
        }
    }
}

fn bridge_title_router() -> &'static BridgeTitleRouter {
    BRIDGE_TITLE_ROUTER.get_or_init(BridgeTitleRouter::new)
}

struct BridgeLockGuard;
impl Drop for BridgeLockGuard {
    fn drop(&mut self) {
        BRIDGE_BUSY.store(false, Ordering::Release);
    }
}

async fn acquire_bridge_lock() -> BridgeLockGuard {
    while BRIDGE_BUSY
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    BridgeLockGuard
}

const RELEASES_ATOM_URL: &str = "https://github.com/mowthow-works/desktop-mascot-for-muse/releases.atom";
const RELEASE_DISTRIBUTION_URL: &str = "https://mowthow-works.com/desktop-mascot-for-muse/";
const UPDATE_CHECK_INTERVAL_SEC: i64 = 6 * 3600;
const UPDATE_RETRY_COOLDOWN_SEC: i64 = 30 * 60;
const UPDATE_SNOOZE_DURATION_SEC: i64 = 24 * 3600;
static LAST_UPDATE_ATTEMPT_EPOCH: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

const SMALL_WIDTH: f64 = 360.0;
const SMALL_HEIGHT: f64 = 580.0;
const LARGE_WIDTH: f64 = 1024.0;
const LARGE_HEIGHT: f64 = 768.0;

// ブリッジスクリプトは provider::combined_bridge_script() (bridge_core.js + adapters/<provider>_adapter.js) を使用する

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChatMessage {
    pub role: String, // "user" or "assistant"
    pub text: String,
    #[serde(default)]
    pub options: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UsageLimitInfo {
    pub plan_name: String,
    pub used_percent: Option<u32>,
    pub remaining_percent: Option<u32>,
    pub reset_text: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_cache_fallback: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub fetch_skipped: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn default_avatar_name() -> String {
    provider::current_provider().default_avatar_name.to_string()
}

fn default_last_normal_mode() -> String {
    "small".to_string()
}

fn default_mascot_scale() -> String {
    "standard".to_string()
}

fn default_mascot_bubble_on_left() -> bool {
    true
}

fn default_update_notify_enabled() -> bool {
    true
}

fn default_mcp_port() -> u16 {
    provider::current_provider().default_mcp_port
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UpdateCheckResponse {
    pub update_available: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub show_badge: bool,
    pub show_bubble: bool,
    pub distribution_url: String,
    pub notify_enabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GadgetConfig {
    pub size_mode: String, // "small", "large", or "mascot"
    #[serde(default = "default_last_normal_mode")]
    pub last_normal_mode: String, // "small" or "large"
    pub message_limit: usize,
    pub hotkey: String,
    #[serde(default = "default_avatar_name")]
    pub avatar_name: String,
    #[serde(default = "default_mascot_scale")]
    pub mascot_scale: String, // "small", "standard", or "large"
    #[serde(default = "default_mascot_bubble_on_left")]
    pub mascot_bubble_on_left: bool,
    pub last_limit_info: Option<UsageLimitInfo>,
    #[serde(default)]
    pub small_pos: Option<(i32, i32)>,
    #[serde(default)]
    pub large_pos: Option<(i32, i32)>,
    #[serde(default)]
    pub mascot_pos: Option<(i32, i32)>,
    #[serde(default)]
    pub session_pos: Option<(i32, i32)>,
    #[serde(default)]
    pub session_size: Option<(f64, f64)>,
    #[serde(default)]
    pub autostart_enabled: Option<bool>,
    #[serde(default = "default_update_notify_enabled")]
    pub update_notify_enabled: bool,
    #[serde(default)]
    pub update_last_checked_epoch: Option<i64>,
    #[serde(default)]
    pub update_latest_version: Option<String>,
    #[serde(default)]
    pub update_notified_version: Option<String>,
    #[serde(default)]
    pub update_skipped_version: Option<String>,
    #[serde(default)]
    pub update_snooze_until_epoch: Option<i64>,
    #[serde(default)]
    pub mcp_enabled: bool,
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
    #[serde(default)]
    pub mcp_auth_token: Option<String>,
    /// AI on Stage 公開連携（立ち絵・合成音声公開）のオプトイン設定（既定 OFF・Issue #145）
    #[serde(default)]
    pub stage_bridge_enabled: bool,
    /// プロバイダ固有のデフォルト起動先 URL（Gemini の専用 Gem `/gem/...` 等）
    #[serde(default)]
    pub default_session_url: Option<String>,
}

impl Default for GadgetConfig {
    fn default() -> Self {
        Self {
            size_mode: "mascot".to_string(),
            last_normal_mode: "small".to_string(),
            message_limit: 5,
            hotkey: provider::current_provider().default_hotkey.to_string(),
            avatar_name: default_avatar_name(),
            mascot_scale: default_mascot_scale(),
            mascot_bubble_on_left: default_mascot_bubble_on_left(),
            last_limit_info: None,
            small_pos: None,
            large_pos: None,
            mascot_pos: None,
            session_pos: None,
            session_size: None,
            autostart_enabled: None,
            update_notify_enabled: default_update_notify_enabled(),
            update_last_checked_epoch: None,
            update_latest_version: None,
            update_notified_version: None,
            update_skipped_version: None,
            update_snooze_until_epoch: None,
            mcp_enabled: false,
            mcp_port: default_mcp_port(),
            mcp_auth_token: None,
            stage_bridge_enabled: false,
            default_session_url: None,
        }
    }
}

/// カスタム起動先 URL（Gemini の `/app` または専用 Gem `/gem/...`）の検証と正規化。
/// 空文字列は既定 URL へのリセットとして `Ok(None)` を返す。
pub fn validate_and_normalize_default_session_url_for_spec(
    raw: &str,
    spec: &provider::ProviderSpec,
) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if !spec.capabilities.supports_custom_session_url {
        return Err("このプロバイダではカスタム起動先 URL は利用できません。".to_string());
    }
    let parsed = tauri::Url::parse(trimmed)
        .map_err(|_| "有効な URL 形式（https://gemini.google.com/...）で入力してください。".to_string())?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return Err("起動先 URL は https:// で始まる必要があります。".to_string());
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if !spec.allowed_domains.iter().any(|dom| host == *dom) {
        return Err("起動先 URL には gemini.google.com のページ（/app または /gem/...）のみ指定できます。".to_string());
    }
    Ok(Some(parsed.as_str().to_string()))
}

pub fn resolve_session_start_url_for_spec(
    config: &GadgetConfig,
    spec: &provider::ProviderSpec,
) -> String {
    if spec.capabilities.supports_custom_session_url {
        if let Some(raw) = config.default_session_url.as_deref() {
            if let Ok(Some(valid)) = validate_and_normalize_default_session_url_for_spec(raw, spec) {
                return valid;
            }
        }
    }
    spec.default_session_url.to_string()
}

static CONFIG_STORE: OnceLock<Mutex<Option<GadgetConfig>>> = OnceLock::new();
static LAST_MASCOT_POS: OnceLock<Mutex<Option<(i32, i32)>>> = OnceLock::new();
static IS_RESTORING_MASCOT: AtomicBool = AtomicBool::new(false);
static CONFIG_SAVE_GENERATION: AtomicU64 = AtomicU64::new(0);
static CONFIG_DIRTY: AtomicBool = AtomicBool::new(false);

const MASCOT_HIT_PADDING: f64 = 4.0;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct HitRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Default)]
struct MascotHitState {
    is_mascot_mode: bool,
    rects: Vec<HitRect>,
    last_ignored: Option<bool>,
}

static MASCOT_HIT_STATE: OnceLock<Mutex<MascotHitState>> = OnceLock::new();

fn mascot_hit_state_mutex() -> &'static Mutex<MascotHitState> {
    MASCOT_HIT_STATE.get_or_init(|| Mutex::new(MascotHitState::default()))
}

fn is_cursor_in_hit_rects(
    cursor_physical: (f64, f64),
    win_physical: (i32, i32),
    scale_factor: f64,
    rects: &[HitRect],
) -> bool {
    if rects.is_empty() || scale_factor <= 0.0 {
        return true;
    }
    let local_x = (cursor_physical.0 - (win_physical.0 as f64)) / scale_factor;
    let local_y = (cursor_physical.1 - (win_physical.1 as f64)) / scale_factor;
    rects.iter().any(|r| {
        r.width > 0.0
            && r.height > 0.0
            && local_x >= (r.x - MASCOT_HIT_PADDING)
            && local_x <= (r.x + r.width + MASCOT_HIT_PADDING)
            && local_y >= (r.y - MASCOT_HIT_PADDING)
            && local_y <= (r.y + r.height + MASCOT_HIT_PADDING)
    })
}

fn set_mascot_mode_hit_state(app: &AppHandle, is_mascot: bool) {
    if let Ok(mut guard) = mascot_hit_state_mutex().lock() {
        guard.is_mascot_mode = is_mascot;
        if !is_mascot {
            guard.last_ignored = Some(false);
        }
    }
    if !is_mascot {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.set_ignore_cursor_events(false);
        }
    }
}

fn sync_mascot_cursor_passthrough(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    if !win.is_visible().unwrap_or(false) || win.is_minimized().unwrap_or(false) {
        return;
    }

    let (is_mascot, rects, last_ignored) = match mascot_hit_state_mutex().lock() {
        Ok(guard) => (guard.is_mascot_mode, guard.rects.clone(), guard.last_ignored),
        Err(_) => return,
    };

    if !is_mascot {
        if last_ignored != Some(false) {
            if win.set_ignore_cursor_events(false).is_ok() {
                if let Ok(mut guard) = mascot_hit_state_mutex().lock() {
                    guard.last_ignored = Some(false);
                }
            }
        }
        return;
    }

    let Ok(cursor_pos) = win.cursor_position() else {
        return;
    };
    let Ok(win_pos) = win.inner_position().or_else(|_| win.outer_position()) else {
        return;
    };
    let scale_factor = win.scale_factor().unwrap_or(1.0);
    let in_rect = is_cursor_in_hit_rects(
        (cursor_pos.x, cursor_pos.y),
        (win_pos.x, win_pos.y),
        scale_factor,
        &rects,
    );
    let should_ignore = !in_rect;

    if last_ignored != Some(should_ignore) {
        if win.set_ignore_cursor_events(should_ignore).is_ok() {
            if let Ok(mut guard) = mascot_hit_state_mutex().lock() {
                guard.last_ignored = Some(should_ignore);
            }
        }
    }
}

#[tauri::command]
fn update_mascot_hit_rects(app: AppHandle, rects: Vec<HitRect>) -> Result<(), String> {
    if let Ok(mut guard) = mascot_hit_state_mutex().lock() {
        guard.rects = rects;
    }
    sync_mascot_cursor_passthrough(&app);
    Ok(())
}

fn config_mutex() -> &'static Mutex<Option<GadgetConfig>> {
    CONFIG_STORE.get_or_init(|| Mutex::new(None))
}

fn last_mascot_pos_mutex() -> &'static Mutex<Option<(i32, i32)>> {
    LAST_MASCOT_POS.get_or_init(|| Mutex::new(None))
}

fn set_last_mascot_pos(pos: (i32, i32)) {
    if pos.0 > -10000 && pos.1 > -10000 {
        if let Ok(mut guard) = last_mascot_pos_mutex().lock() {
            *guard = Some(pos);
        }
    }
}

fn get_last_mascot_pos() -> Option<(i32, i32)> {
    last_mascot_pos_mutex().lock().ok().and_then(|g| *g)
}

fn get_mascot_dimensions(scale_str: &str) -> (f64, f64, f64) {
    match scale_str {
        "large" => (775.0, 325.0, 1.25),
        "small" => (496.0, 208.0, 0.8),
        _ => (620.0, 260.0, 1.0), // "standard"
    }
}

fn get_mascot_avatar_size(scale_str: &str) -> f64 {
    match scale_str {
        "large" => 145.0,
        "small" => 93.0,
        _ => 116.0,
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SessionStatus {
    pub exists: bool,
    pub visible: bool,
    pub focused: bool,
    pub minimized: bool,
    pub title: Option<String>,
    pub url: Option<String>,
}

/// セッションウィンドウの可視・最小化・フォーカス状態から有効フラグを算出する純粋関数 (Issue #120)。
/// - 最小化中（`is_minimized == true`）は実質非表示として `visible = false, focused = false` に正規化する。
/// - 非表示時は `focused = false` に正規化する。
fn resolve_session_status_flags(
    raw_visible: bool,
    is_minimized: bool,
    is_focused: bool,
) -> (bool, bool, bool) {
    let effective_visible = raw_visible && !is_minimized;
    let effective_focused = effective_visible && is_focused;
    (effective_visible, effective_focused, is_minimized)
}

fn get_config_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = provider::resolve_provider_data_dir(app)?;
    fs::create_dir_all(&dir).map_err(|e| format!("Create dir error: {}", e))?;
    Ok(dir.join("gadget_config.json"))
}

fn get_avatar_cache_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = provider::resolve_provider_data_dir(app)?;
    fs::create_dir_all(&dir).map_err(|e| format!("Create dir error: {}", e))?;
    Ok(dir.join("avatar_cache.txt"))
}

pub(crate) fn load_config_internal(app: &AppHandle) -> GadgetConfig {
    if let Ok(mut guard) = config_mutex().lock() {
        if let Some(cfg) = guard.as_ref() {
            return cfg.clone();
        }
        if let Ok(path) = get_config_path(app) {
            if let Ok(content) = fs::read_to_string(path) {
                if let Ok(cfg) = serde_json::from_str::<GadgetConfig>(&content) {
                    if let Some(pos) = cfg.mascot_pos {
                        set_last_mascot_pos(pos);
                    }
                    *guard = Some(cfg.clone());
                    return cfg;
                }
            }
        }
        let default_cfg = GadgetConfig::default();
        *guard = Some(default_cfg.clone());
        return default_cfg;
    }
    GadgetConfig::default()
}

fn normalize_config_for_save(config: &GadgetConfig) -> GadgetConfig {
    let mut to_save = config.clone();
    if let Some(pos) = to_save.mascot_pos {
        if pos.0 > -10000 && pos.1 > -10000 {
            set_last_mascot_pos(pos);
        } else if let Some(last_pos) = get_last_mascot_pos() {
            to_save.mascot_pos = Some(last_pos);
        }
    } else if let Some(last_pos) = get_last_mascot_pos() {
        to_save.mascot_pos = Some(last_pos);
    }
    to_save
}

fn write_config_to_path_if_changed(
    path: &std::path::Path,
    prev: Option<&GadgetConfig>,
    next: &GadgetConfig,
) -> Result<bool, String> {
    if let Some(prev_cfg) = prev {
        if prev_cfg == next && path.exists() {
            return Ok(false);
        }
    }
    let content = serde_json::to_string_pretty(next).map_err(|e| e.to_string())?;
    let tmp_path = path.with_extension("json.tmp");
    if fs::write(&tmp_path, &content).is_ok() {
        if fs::rename(&tmp_path, path).is_ok() {
            return Ok(true);
        }
        let _ = fs::remove_file(&tmp_path);
    }
    fs::write(path, content).map_err(|e| format!("Save config error: {}", e))?;
    Ok(true)
}

fn save_config_internal(app: &AppHandle, config: &GadgetConfig) -> Result<(), String> {
    let to_save = normalize_config_for_save(config);
    if let Ok(mut guard) = config_mutex().lock() {
        let path = get_config_path(app)?;
        let prev = guard.as_ref();
        let _ = write_config_to_path_if_changed(&path, prev, &to_save)?;
        *guard = Some(to_save);
        CONFIG_DIRTY.store(false, Ordering::SeqCst);
    }
    Ok(())
}

pub(crate) fn update_config_internal<F>(app: &AppHandle, updater: F) -> GadgetConfig
where
    F: FnOnce(&mut GadgetConfig),
{
    let mut cfg = load_config_internal(app);
    updater(&mut cfg);
    let _ = save_config_internal(app, &cfg);
    cfg
}

fn update_config_memory_only<F>(app: &AppHandle, updater: F) -> GadgetConfig
where
    F: FnOnce(&mut GadgetConfig),
{
    let mut cfg = load_config_internal(app);
    updater(&mut cfg);
    let normalized = normalize_config_for_save(&cfg);
    if let Ok(mut guard) = config_mutex().lock() {
        *guard = Some(normalized.clone());
    }
    normalized
}

fn flush_config_to_disk(app: &AppHandle) {
    if !CONFIG_DIRTY.load(Ordering::SeqCst) {
        return;
    }
    let snapshot = if let Ok(guard) = config_mutex().lock() {
        guard.clone()
    } else {
        None
    };
    if let Some(cfg) = snapshot {
        if let Ok(path) = get_config_path(app) {
            if write_config_to_path_if_changed(&path, None, &cfg).is_ok() {
                CONFIG_DIRTY.store(false, Ordering::SeqCst);
            }
        }
    }
}

fn schedule_debounced_config_update<F>(app: &AppHandle, updater: F)
where
    F: FnOnce(&mut GadgetConfig),
{
    let mut cfg = load_config_internal(app);
    let before = cfg.clone();
    updater(&mut cfg);
    let normalized = normalize_config_for_save(&cfg);
    if before == normalized {
        return;
    }
    if let Ok(mut guard) = config_mutex().lock() {
        *guard = Some(normalized);
    }
    CONFIG_DIRTY.store(true, Ordering::SeqCst);
    let gen = CONFIG_SAVE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if CONFIG_SAVE_GENERATION.load(Ordering::SeqCst) == gen {
            flush_config_to_disk(&app_clone);
        }
    });
}

fn has_usage_limit_changed(prev: Option<&UsageLimitInfo>, next: &UsageLimitInfo) -> bool {
    match prev {
        None => true,
        Some(p) => {
            p.used_percent != next.used_percent
                || p.remaining_percent != next.remaining_percent
                || p.reset_text != next.reset_text
                || p.plan_name != next.plan_name
        }
    }
}

fn is_session_allowed_host(host: &str) -> bool {
    provider::is_allowed_host_for_spec(provider::current_provider(), host)
}

fn should_open_session_url_externally(url: &tauri::Url) -> bool {
    match url.scheme() {
        "http" | "https" => match url.host_str() {
            Some(host) => !is_session_allowed_host(host),
            None => false,
        },
        "mailto" | "tel" => true,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionNavigationAction {
    AllowInWebview,
    OpenExternallyAndBlock,
}

fn is_likely_auth_or_sso_redirect_url(url: &tauri::Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    if path.contains("/aymh/")
        || path.contains("/redirect-cycle")
        || path.contains("/oauth")
        || path.contains("/oidc")
        || path.contains("/sso")
        || path.contains("/saml")
        || path.contains("/auth/")
        || path.contains("/checkpoint/")
        || path.starts_with("/verification/")
        || path.starts_with("/login")
        || path.starts_with("/signin")
    {
        return true;
    }

    if let Some(host) = url.host_str() {
        let h = host.to_ascii_lowercase();
        if h.starts_with("auth.")
            || h.starts_with("login.")
            || h.starts_with("sso.")
            || h.starts_with("accounts.")
            || h.starts_with("accountscenter.")
            || h == "myaccount.google.com"
            || h == "consent.google.com"
            || h.starts_with("id.")
        {
            return true;
        }
    }

    if let Some(query) = url.query() {
        let q = query.to_ascii_lowercase();
        if q.contains("redirect_uri=")
            || q.contains("client_id=")
            || q.contains("response_type=")
            || q.contains("code_challenge=")
        {
            return true;
        }
    }

    false
}

fn decide_session_navigation_action(
    url: &tauri::Url,
    is_session_visible: bool,
) -> SessionNavigationAction {
    if !should_open_session_url_externally(url) {
        return SessionNavigationAction::AllowInWebview;
    }
    // 非表示中の自動リダイレクト（起動時 SSO 等）で外部ブラウザが勝手起動するのを構造的に防止
    if !is_session_visible {
        return SessionNavigationAction::AllowInWebview;
    }
    // 将来別の SSO / 認証リダイレクトドメインが挟まっても誤爆させない
    if is_likely_auth_or_sso_redirect_url(url) {
        return SessionNavigationAction::AllowInWebview;
    }
    SessionNavigationAction::OpenExternallyAndBlock
}

fn spawn_open_external_url(app: &AppHandle, event_name: &str, url_str: &str) {
    let h = app.clone();
    let ev = event_name.to_string();
    let u = url_str.to_string();
    tauri::async_runtime::spawn(async move {
        let res = h.opener().open_url(&u, None::<&str>);
        append_recovery_log(&h, &ev, &format!("url={}, open_res={:?}", u, res));
    });
}

const SESSION_DEFAULT_WIDTH: f64 = 1024.0;
const SESSION_DEFAULT_HEIGHT: f64 = 768.0;
const SESSION_MIN_WIDTH: f64 = 480.0;
const SESSION_MIN_HEIGHT: f64 = 420.0;

fn clamp_session_logical_size(
    desired_w: f64,
    desired_h: f64,
    monitor_phys_w: u32,
    monitor_phys_h: u32,
    monitor_scale: f64,
) -> (f64, f64) {
    let scale = if monitor_scale.is_finite() && monitor_scale > 0.0 {
        monitor_scale
    } else {
        1.0
    };
    let mon_logical_w = ((monitor_phys_w as f64) / scale).max(320.0);
    let mon_logical_h = ((monitor_phys_h as f64) / scale).max(320.0);

    let max_w = (mon_logical_w * 0.90).min(mon_logical_w).max(320.0);
    let max_h = (mon_logical_h * 0.85).min(mon_logical_h).max(320.0);
    let min_w = SESSION_MIN_WIDTH.min(max_w);
    let min_h = SESSION_MIN_HEIGHT.min(max_h);

    let w = if desired_w.is_finite() && desired_w > 0.0 {
        desired_w
    } else {
        SESSION_DEFAULT_WIDTH
    };
    let h = if desired_h.is_finite() && desired_h > 0.0 {
        desired_h
    } else {
        SESSION_DEFAULT_HEIGHT
    };

    (w.clamp(min_w, max_w).round(), h.clamp(min_h, max_h).round())
}

fn apply_session_window_bounds(session: &WebviewWindow, config: &GadgetConfig) {
    let (desired_w, desired_h) = config
        .session_size
        .unwrap_or((SESSION_DEFAULT_WIDTH, SESSION_DEFAULT_HEIGHT));

    let target_monitor = config
        .session_pos
        .and_then(|(px, py)| get_nearest_monitor(session, px, py))
        .or_else(|| session.primary_monitor().ok().flatten())
        .or_else(|| session.current_monitor().ok().flatten());

    let Some(monitor) = target_monitor else {
        let _ = session.set_size(LogicalSize::new(
            desired_w.clamp(SESSION_MIN_WIDTH, 1600.0),
            desired_h.clamp(SESSION_MIN_HEIGHT, 1000.0),
        ));
        return;
    };

    let mon_pos = monitor.position();
    let mon_size = monitor.size();
    let mon_scale = monitor.scale_factor();
    let (clamped_w, clamped_h) = clamp_session_logical_size(
        desired_w,
        desired_h,
        mon_size.width,
        mon_size.height,
        mon_scale,
    );
    let phys_w = (clamped_w * mon_scale).round().max(320.0) as u32;
    let phys_h = (clamped_h * mon_scale).round().max(320.0) as u32;
    let target_phys_size = tauri::PhysicalSize::new(phys_w, phys_h);

    // 1. 先に配置先モニタへ移動（初回はモニタ中央へ配置）
    if let Some(pos) = config.session_pos {
        clamp_window_to_monitor(session, Some(pos), Some(target_phys_size));
    } else {
        let cx = mon_pos.x + ((mon_size.width as i32 - phys_w as i32) / 2).max(12);
        let cy = mon_pos.y + ((mon_size.height as i32 - phys_h as i32 - 36) / 2).max(12);
        clamp_window_to_monitor(session, Some((cx, cy)), Some(target_phys_size));
    }

    // 2. 配置先モニタ確定後に物理サイズを明示適用し、異種DPI間のサイズ膨張を防ぐ (Issue #78)
    let _ = session.set_size(target_phys_size);
}

/// セッション画面（WebView2）へ渡す Chromium 起動引数（常時適用・Issue #92）。
///
/// `additional_browser_args` を指定すると wry 既定の `--disable-features=...` が
/// 置き換わるため、ミニメニュー・SmartScreen 抑止の既定フラグも明示的に併記する。
const SESSION_WEBVIEW_BROWSER_ARGS: &[&str] = &[
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    "--disable-background-timer-throttling",
];

fn session_webview_browser_args() -> String {
    SESSION_WEBVIEW_BROWSER_ARGS.join(" ")
}

static POST_LOGIN_AUTO_RETURN_COUNT: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);
const MAX_POST_LOGIN_AUTO_RETURN_ATTEMPTS: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PostLoginAutoReturnDecision {
    Ignore,
    AutoReturn,
    LimitReached,
}

/// Google 本人確認後の戻り先欠落（`https://myaccount.google.com/?utm_source=sign_in_no_continue`）を検知する。
fn should_auto_return_from_post_login_landing(
    url: &tauri::Url,
    spec: &provider::ProviderSpec,
) -> bool {
    if spec.id != provider::ProviderId::Gemini {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    if !host.eq_ignore_ascii_case("myaccount.google.com") {
        return false;
    }
    let path = url.path();
    if path != "/" && !path.is_empty() {
        return false;
    }
    url.query()
        .map(|q| q.to_ascii_lowercase().contains("sign_in_no_continue"))
        .unwrap_or(false)
}

/// 自動復帰の実行可否（セッション画面が可視の手動フロー中のみ、かつ最大 2 回上限）。
fn decide_post_login_auto_return(
    url: &tauri::Url,
    spec: &provider::ProviderSpec,
    is_session_visible: bool,
    attempts_so_far: u32,
) -> PostLoginAutoReturnDecision {
    if !is_session_visible || !should_auto_return_from_post_login_landing(url, spec) {
        return PostLoginAutoReturnDecision::Ignore;
    }
    if attempts_so_far >= MAX_POST_LOGIN_AUTO_RETURN_ATTEMPTS {
        PostLoginAutoReturnDecision::LimitReached
    } else {
        PostLoginAutoReturnDecision::AutoReturn
    }
}

pub(crate) fn ensure_session_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    if let Some(win) = app.get_webview_window("session") {
        return Ok(win);
    }

    let config = load_config_internal(app);
    let spec = provider::current_provider();
    let start_url = resolve_session_start_url_for_spec(&config, spec);
    let url = start_url
        .parse::<tauri::Url>()
        .map_err(|e| format!("URL parse error: {}", e))?;

    let (init_w, init_h) = config.session_size.unwrap_or((1024.0, 768.0));

    let app_for_nav = app.clone();
    let app_for_new_window = app.clone();
    let app_for_title = app.clone();

    let mut builder = WebviewWindowBuilder::new(app, "session", WebviewUrl::External(url))
        .title(spec.session_window_title)
        .inner_size(init_w, init_h)
        .visible(false)
        // WebView2 標準の HTML5 ドラッグ＆ドロップ（チャット入力欄への画像ドロップ等）を有効化するため
        // Tauri 側のネイティブ D&D フックを無効化する
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            let spec_now = provider::current_provider();
            if is_on_provider_primary_domain(url.as_str(), spec_now) {
                POST_LOGIN_AUTO_RETURN_COUNT.store(0, Ordering::Release);
            }
            let is_visible = app_for_nav
                .get_webview_window("session")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            let prev_attempts = POST_LOGIN_AUTO_RETURN_COUNT.load(Ordering::Acquire);
            match decide_post_login_auto_return(&url, spec_now, is_visible, prev_attempts) {
                PostLoginAutoReturnDecision::AutoReturn => {
                    let next_attempt = POST_LOGIN_AUTO_RETURN_COUNT.fetch_add(1, Ordering::AcqRel) + 1;
                    let app_ret = app_for_nav.clone();
                    let cfg = load_config_internal(&app_ret);
                    let home_url = resolve_session_start_url_for_spec(&cfg, spec_now);
                    append_recovery_log(
                        &app_ret,
                        "auto_return_from_post_login_landing",
                        &format!("attempt={}, from={}, to={}", next_attempt, url.as_str(), home_url),
                    );
                    tauri::async_runtime::spawn(async move {
                        if let (Some(win), Ok(parsed_home)) = (
                            app_ret.get_webview_window("session"),
                            home_url.parse::<tauri::Url>(),
                        ) {
                            let _ = win.navigate(parsed_home);
                        }
                    });
                    return false;
                }
                PostLoginAutoReturnDecision::LimitReached => {
                    append_recovery_log(
                        &app_for_nav,
                        "auto_return_limit_reached",
                        &format!("attempts={}, url={}", prev_attempts, url.as_str()),
                    );
                    if let Some(main_win) = app_for_nav.get_webview_window("main") {
                        let _ = main_win.emit(
                            "startup-warning",
                            serde_json::json!({
                                "kind": "post_login_return_limit",
                                "message": "Google アカウント画面からの自動復帰上限に達しました。トレイメニューの「セッションを再読み込み」をお試しください。"
                            }),
                        );
                    }
                    // ループ停止：そのままページを表示してユーザーの手動操作へ委ねる
                    return true;
                }
                PostLoginAutoReturnDecision::Ignore => {}
            }
            if decide_session_navigation_action(&url, is_visible)
                == SessionNavigationAction::OpenExternallyAndBlock
            {
                spawn_open_external_url(&app_for_nav, "session_on_navigation", url.as_str());
                return false;
            }
            true
        })
        .on_new_window(move |url, _features| {
            let spec_now = provider::current_provider();
            let is_visible = app_for_new_window
                .get_webview_window("session")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            // 9点アプリランチャーの「Gemini」アイコン等（可視状態＋HTTPS＋本ドメイン遷移）は
            // 別ポップアップに逃がさずセッション本体ウィンドウで開く（非表示バックグラウンド時は許可しない）
            if is_on_provider_primary_domain(url.as_str(), spec_now) {
                if is_visible {
                    let app_nav = app_for_new_window.clone();
                    let target_url = url.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Some(win) = app_nav.get_webview_window("session") {
                            let _ = win.navigate(target_url);
                        }
                    });
                }
                return tauri::webview::NewWindowResponse::Deny;
            }
            if should_open_session_url_externally(&url) {
                spawn_open_external_url(
                    &app_for_new_window,
                    "session_on_new_window",
                    url.as_str(),
                );
                return tauri::webview::NewWindowResponse::Deny;
            }
            tauri::webview::NewWindowResponse::Allow
        })
        .on_document_title_changed(move |_win, title| {
            if let Some(raw_url) = title
                .strip_prefix("__MASCOT_OPEN_URL__:")
                .or_else(|| title.strip_prefix("__MUSE_OPEN_URL__:"))
            {
                if let Ok(parsed) = tauri::Url::parse(raw_url) {
                    if should_open_session_url_externally(&parsed) {
                        spawn_open_external_url(
                            &app_for_title,
                            "session_title_open_url",
                            parsed.as_str(),
                        );
                    }
                }
                return;
            }
            let _ = bridge_title_router().deliver(&title);
        });

    // プロバイダ専用データディレクトリ配下の webview2_session で Cookie / ログインセッションを永続化（v1.5.0 完全互換）
    if let Ok(data_dir) = provider::resolve_provider_data_dir(app) {
        let session_data_dir = data_dir.join("webview2_session");
        builder = builder.data_directory(session_data_dir);
    }

    // 非表示／背面時でも送信処理やタイマーが滞留しないよう
    // WebView2（Chromium）のバックグラウンドスロットリングを常時無効化 (Issue #92)
    let browser_args = session_webview_browser_args();
    builder = builder.additional_browser_args(&browser_args);

    // 意図的な User-Agent 偽装は一切行わず、WebView2 本来の正規 Edge UA（Sec-CH-UA と完全一致）を使用する。
    // ページロード毎に bridge_core.js + プロバイダ固有アダプタを初期化スクリプトとして注入
    builder = builder.initialization_script(provider::combined_bridge_script());

    let window = builder
        .build()
        .map_err(|e| format!("Failed to build session window: {}", e))?;

    let _ = window.set_icon(tauri::include_image!("icons/128x128.png"));

    // 配置先モニタ基準でサイズ・座標を安全に復元（初回は中央配置、異種DPI膨張防止）(Issue #78)
    apply_session_window_bounds(&window, &config);

    // セッション画面のフォーカス・表示状態とマスコットを完全同期
    // 「Session画面が表にいないときはマスコット表示、Session画面が表にいるときはマスコット非表示」
    let handle_for_session = app.clone();
    window.on_window_event(move |event| {
        match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let h = handle_for_session.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = hide_session(h).await;
                });
            }
            tauri::WindowEvent::Moved(pos) => {
                let h = handle_for_session.clone();
                let x = pos.x;
                let y = pos.y;
                if x < -10000 || y < -10000 {
                    return;
                }
                tauri::async_runtime::spawn(async move {
                    if let Some(s) = h.get_webview_window("session") {
                        if !s.is_minimized().unwrap_or(false)
                            && !s.is_maximized().unwrap_or(false)
                            && s.is_visible().unwrap_or(false)
                        {
                            schedule_debounced_config_update(&h, |config| {
                                config.session_pos = Some((x, y));
                            });
                        }
                    }
                });
            }
            tauri::WindowEvent::Resized(size) => {
                // Windows で最小化された場合、内部サイズが 0x0 になる
                if size.width == 0 && size.height == 0 {
                    let h = handle_for_session.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = hide_session(h).await;
                    });
                } else {
                    let h = handle_for_session.clone();
                    let w_raw = size.width;
                    let h_raw = size.height;
                    tauri::async_runtime::spawn(async move {
                        if let Some(s) = h.get_webview_window("session") {
                            if !s.is_minimized().unwrap_or(false)
                                && !s.is_maximized().unwrap_or(false)
                                && s.is_visible().unwrap_or(false)
                            {
                                let scale = s.scale_factor().unwrap_or(1.0);
                                let w = w_raw as f64 / scale;
                                let h_val = h_raw as f64 / scale;
                                if w >= 250.0 && h_val >= 250.0 {
                                    schedule_debounced_config_update(&h, |config| {
                                        config.session_size = Some((w, h_val));
                                    });
                                }
                            }
                        }
                    });
                }
            }
            tauri::WindowEvent::Focused(true) => {
                // セッション画面が表に出た（フォーカス獲得）: 非フォーカス経過トラッカーをリセット (Issue #134)
                LAST_SESSION_UNFOCUSED_EPOCH_SECS.store(0, Ordering::Release);
                // 実際に可視状態の場合のみマスコットへ通知
                let h = handle_for_session.clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(s) = h.get_webview_window("session") {
                        if !s.is_visible().unwrap_or(false) || s.is_minimized().unwrap_or(false) {
                            return;
                        }
                        let _ = s.eval("window.__MASCOT_SESSION_VISIBLE__ = true; window.__MUSE_SESSION_VISIBLE__ = true;");
                    }
                    if let Some(main_win) = h.get_webview_window("main") {
                        let _ = main_win.emit("clear-unread", ());
                        let _ = main_win.emit("session-visibility-changed", true);
                        if main_win.is_visible().unwrap_or(false) && !main_win.is_minimized().unwrap_or(false) {
                            if let Ok(pos) = main_win.outer_position() {
                                if pos.x > -10000 && pos.y > -10000 {
                                    set_last_mascot_pos((pos.x, pos.y));
                                    update_config_internal(&h, |cfg| {
                                        if cfg.size_mode == "mascot" {
                                            cfg.mascot_pos = Some((pos.x, pos.y));
                                        }
                                    });
                                }
                            }
                        }
                        let _ = main_win.hide();
                    }
                });
            }
            tauri::WindowEvent::Focused(false) => {
                // セッション画面が裏に回った / 最小化された / 他アプリへフォーカスが移動した (Issue #134 経過秒記録)
                LAST_SESSION_UNFOCUSED_EPOCH_SECS.store(now_epoch_secs(), Ordering::Release);
                // ダイアログ表示等の一時的なフォーカス変動を考慮し、100ms 後に状態を確定してマスコットを表示
                let h = handle_for_session.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
                    if let Some(s) = h.get_webview_window("session") {
                        let is_focused = s.is_focused().unwrap_or(false);
                        let is_minimized = s.is_minimized().unwrap_or(false);
                        let is_visible = s.is_visible().unwrap_or(false);
                        if !is_focused || is_minimized || !is_visible {
                            if !stage_bridge::is_stage_participating() {
                                if let Some(main_win) = h.get_webview_window("main") {
                                    if !main_win.is_visible().unwrap_or(false) {
                                        restore_mascot_window(&h, false).await;
                                    }
                                }
                            }
                        }
                    }
                });
            }
            _ => {}
        }
    });

    Ok(window)
}

fn parse_bridge_payload(val: serde_json::Value) -> Result<serde_json::Value, String> {
    if val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        Ok(val.get("data").cloned().unwrap_or(serde_json::Value::Null))
    } else {
        let err_msg = val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown script error");
        Err(err_msg.to_string())
    }
}

pub(crate) async fn run_bridge_action(
    session: &WebviewWindow,
    action: &str,
    args: &serde_json::Value,
    timeout_ms: u64,
) -> Result<serde_json::Value, String> {
    let _lock = acquire_bridge_lock().await;

    // ブリッジスクリプト（コア＋アダプタ）が未ロードなら念のため注入
    let ensure_js = format!(
        "if (!window.__MASCOT_BRIDGE__ || !window.__MASCOT_ADAPTER__) {{ {} }}",
        provider::combined_bridge_script()
    );
    let _ = session.eval(&ensure_js);

    let nonce = format!(
        "{}_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
        NONCE_COUNTER.fetch_add(1, Ordering::Relaxed)
    );

    let exec_js = format!(
        "window.__MASCOT_BRIDGE__.executeAction('{}', {}, '{}');",
        action,
        args.to_string(),
        nonce
    );

    let router = bridge_title_router();
    let res_key = format!("res:{}", nonce);
    let res_rx = router.register(&res_key);

    if let Err(e) = session.eval(&exec_js) {
        router.cancel(&res_key);
        return Err(format!("Session eval failed: {}", e));
    }

    let timeout = Duration::from_millis(timeout_ms);
    let res_prefix = format!("__MASCOT_RES__:{}:", nonce);
    let ready_prefix = format!("__MASCOT_CHUNK_READY__:{}:", nonce);

    let title = match tokio::time::timeout(timeout, res_rx).await {
        Ok(Ok(t)) => t,
        Ok(Err(_)) | Err(_) => {
            router.cancel(&res_key);
            return Err(format!(
                "Action '{}' timed out after {}ms waiting for bridge response",
                action, timeout_ms
            ));
        }
    };

    // ケース1: 1チャンクで即座に完了
    if let Some(encoded) = title.strip_prefix(&res_prefix) {
        let decoded =
            urlencoding::decode(encoded).map_err(|e| format!("Decode error: {}", e))?;
        let val: serde_json::Value =
            serde_json::from_str(&decoded).map_err(|e| format!("JSON parse error: {}", e))?;
        let _ = session.eval(&format!("window.__MASCOT_BRIDGE__.cleanup('{}');", nonce));
        return parse_bridge_payload(val);
    }

    // ケース2: チャンク分割ハンドシェイク Pull（アバター動画 Base64・長文履歴等の大容量通信）
    if let Some(total_str) = title.strip_prefix(&ready_prefix) {
        let total_chunks: usize = total_str
            .trim()
            .parse()
            .map_err(|e| format!("Parse total chunks error: {}", e))?;
        let mut full_encoded = String::new();

        for idx in 0..total_chunks {
            let chunk_key = format!("chunk:{}:{}", nonce, idx);
            let chunk_rx = router.register(&chunk_key);
            let req_js = format!("window.__MASCOT_BRIDGE__.serveChunk('{}', {});", nonce, idx);
            if let Err(e) = session.eval(&req_js) {
                router.cancel(&chunk_key);
                return Err(format!("Eval chunk request failed: {}", e));
            }

            let chunk_prefix = format!("__MASCOT_CHUNK__:{}:{}:", nonce, idx);
            let t = match tokio::time::timeout(Duration::from_millis(4000), chunk_rx).await {
                Ok(Ok(t)) => t,
                Ok(Err(_)) | Err(_) => {
                    router.cancel(&chunk_key);
                    return Err(format!(
                        "Timed out waiting for chunk {} of {}",
                        idx + 1,
                        total_chunks
                    ));
                }
            };

            if let Some(chunk_data) = t.strip_prefix(&chunk_prefix) {
                if chunk_data == "ERROR_NO_DATA" {
                    return Err("Chunk server error: no data".to_string());
                }
                full_encoded.push_str(chunk_data);
            } else {
                return Err(format!(
                    "Unexpected chunk payload for chunk {} of {}",
                    idx + 1,
                    total_chunks
                ));
            }
        }

        let decoded = urlencoding::decode(&full_encoded)
            .map_err(|e| format!("Full decode error: {}", e))?;
        let val: serde_json::Value =
            serde_json::from_str(&decoded).map_err(|e| format!("Full JSON parse error: {}", e))?;
        let _ = session.eval(&format!("window.__MASCOT_BRIDGE__.cleanup('{}');", nonce));
        return parse_bridge_payload(val);
    }

    Err(format!(
        "Action '{}' received unexpected bridge title payload",
        action
    ))
}

// ==========================================
// Tauri コマンド群
// ==========================================

// ポータブル判定は provider::resolve_portable_data_dir へ統合済み

pub(crate) fn get_writable_avatar_dir(app: &AppHandle) -> PathBuf {
    // プロバイダ統一データディレクトリ配下の avatars（通常モードは %LOCALAPPDATA%\<legacy_data_dir_name>\avatars、
    // ポータブルモードは provider::resolve_provider_data_dir の優先ルールに従う）
    if let Ok(data_dir) = provider::resolve_provider_data_dir(app) {
        return data_dir.join("avatars");
    }

    let spec = provider::current_provider();
    if spec.id == provider::ProviderId::Muse {
        PathBuf::from("avatars")
    } else {
        PathBuf::from("data").join(spec.key).join("avatars")
    }
}

fn paths_refer_to_same_dir(a: &std::path::Path, b: &std::path::Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn dir_contains_non_empty_mp4(dir: &std::path::Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("mp4"))
                .unwrap_or(false)
        {
            if let Ok(meta) = entry.metadata() {
                if meta.len() > 0 {
                    return true;
                }
            }
        }
    }
    false
}

pub fn dir_has_any_avatar_mp4(dir: &std::path::Path) -> bool {
    dir_contains_non_empty_mp4(dir) || dir_contains_non_empty_mp4(&dir.join("plugin"))
}

/// Muse 既存ユーザー向けの読み取り専用フォールバック `<exe_dir>/avatars` を解決する（Issue #115）。
/// Gemini 等の非 Muse プロバイダでは常に `None` を返し、旧共通フォルダの動画・設定が混入するのを防ぐ。
pub fn resolve_legacy_avatar_fallback_dir_for_spec(
    spec: &provider::ProviderSpec,
    writable_dir: &std::path::Path,
    exe_dir: Option<&std::path::Path>,
) -> Option<PathBuf> {
    if spec.id != provider::ProviderId::Muse {
        return None;
    }
    let exe_avatars = exe_dir?.join("avatars");
    if exe_avatars.is_dir() && !paths_refer_to_same_dir(&exe_avatars, writable_dir) {
        Some(exe_avatars)
    } else {
        None
    }
}

/// プロバイダ別のアバター動画・設定探索ディレクトリを解決する（Issue #115）。
///
/// - 最優先: 自プロファイルの書き込み可能ディレクトリ（`writable_dir`）
/// - Muse 限定フォールバック: `<exe_dir>/avatars` が別パスで存在する場合のみ末尾に追加（読み取り専用）
/// - Gemini 等その他プロバイダ: 自プロファイルのみ（`<exe_dir>/avatars`・`resource_dir`・`CARGO_MANIFEST_DIR` は一切参照しない）
/// - 全プロバイダ共通: `CARGO_MANIFEST_DIR/assets/avatars` からの動画探索は廃止（開発用素材の混入防止）
pub fn collect_avatar_video_dirs_for_spec(
    spec: &provider::ProviderSpec,
    writable_dir: &std::path::Path,
    exe_dir: Option<&std::path::Path>,
) -> Vec<PathBuf> {
    let mut avatar_dirs = vec![writable_dir.to_path_buf()];
    if let Some(legacy_dir) = resolve_legacy_avatar_fallback_dir_for_spec(spec, writable_dir, exe_dir) {
        avatar_dirs.push(legacy_dir);
    }
    avatar_dirs
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AvatarDirInfo {
    pub provider_key: String,
    pub provider_display_name: String,
    pub avatars_dir: String,
    pub plugin_dir: String,
    pub lipsync_dir: String,
    pub legacy_fallback_dir: Option<String>,
    pub legacy_fallback_has_videos: bool,
}

pub fn build_avatar_dir_info_for_spec(
    spec: &provider::ProviderSpec,
    writable_dir: &std::path::Path,
    exe_dir: Option<&std::path::Path>,
) -> AvatarDirInfo {
    let legacy_fallback = resolve_legacy_avatar_fallback_dir_for_spec(spec, writable_dir, exe_dir);
    let legacy_fallback_has_videos = legacy_fallback
        .as_deref()
        .map(dir_has_any_avatar_mp4)
        .unwrap_or(false);

    AvatarDirInfo {
        provider_key: spec.key.to_string(),
        provider_display_name: spec.display_name.to_string(),
        avatars_dir: writable_dir.to_string_lossy().to_string(),
        plugin_dir: writable_dir.join("plugin").to_string_lossy().to_string(),
        lipsync_dir: writable_dir.join("lipsync").to_string_lossy().to_string(),
        legacy_fallback_dir: legacy_fallback.map(|p| p.to_string_lossy().to_string()),
        legacy_fallback_has_videos,
    }
}

#[tauri::command]
fn get_avatar_dir_info(app: AppHandle) -> Result<AvatarDirInfo, String> {
    let spec = provider::current_provider();
    let writable_dir = get_writable_avatar_dir(&app);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    Ok(build_avatar_dir_info_for_spec(
        spec,
        &writable_dir,
        exe_dir.as_deref(),
    ))
}

// インストール先・配布先への初期設定ファイル（setting.json / quotes.json）の自動シード配置
fn ensure_avatar_seeds(app: &AppHandle) {
    let base_dir = get_writable_avatar_dir(app);
    ensure_avatar_seeds_in_dir(&base_dir);
}

pub(crate) fn collect_avatar_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let spec = provider::current_provider();
    let writable = get_writable_avatar_dir(app);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    collect_avatar_video_dirs_for_spec(spec, &writable, exe_dir.as_deref())
}

pub fn load_plugin_configs_from_dirs(avatar_dirs: &[PathBuf]) -> PluginConfigsPayload {
    let mut setting_val: serde_json::Value =
        serde_json::from_str(EMBEDDED_SETTING_JSON).unwrap_or_else(|_| serde_json::json!({}));
    let mut quotes_val: serde_json::Value =
        serde_json::from_str(EMBEDDED_QUOTES_JSON).unwrap_or_else(|_| serde_json::json!({}));

    // setting.json の探索 (各候補ディレクトリの setting.json -> plugin/setting.json の順)
    let mut setting_candidates: Vec<PathBuf> = Vec::new();
    for d in avatar_dirs {
        setting_candidates.push(d.join("setting.json"));
        setting_candidates.push(d.join("plugin").join("setting.json"));
    }

    for sp in setting_candidates {
        if sp.exists() {
            if let Ok(txt) = fs::read_to_string(&sp) {
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&txt) {
                    setting_val = parsed;
                    break;
                }
            }
        }
    }

    // quotes.json の探索 (各候補ディレクトリの plugin/quotes.json の順)
    for d in avatar_dirs {
        let quotes_path = d.join("plugin").join("quotes.json");
        if quotes_path.exists() {
            if let Ok(txt) = fs::read_to_string(&quotes_path) {
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&txt) {
                    quotes_val = parsed;
                    break;
                }
            }
        }
    }

    PluginConfigsPayload {
        setting: setting_val,
        quotes: quotes_val,
    }
}

fn load_plugin_configs_internal(app: &AppHandle) -> PluginConfigsPayload {
    let avatar_dirs = collect_avatar_dirs(app);
    load_plugin_configs_from_dirs(&avatar_dirs)
}

#[tauri::command]
fn get_plugin_configs(app: AppHandle) -> Result<PluginConfigsPayload, String> {
    Ok(load_plugin_configs_internal(&app))
}

fn write_plugin_configs_to_dir(
    target_dir: &std::path::Path,
    setting: &serde_json::Value,
    quotes: &serde_json::Value,
) -> Result<(), String> {
    let _ = fs::create_dir_all(target_dir);
    let setting_path = target_dir.join("setting.json");
    let setting_str = serde_json::to_string_pretty(setting)
        .map_err(|e| format!("Failed to serialize setting: {}", e))?;
    fs::write(&setting_path, setting_str)
        .map_err(|e| format!("Failed to write setting.json: {}", e))?;

    let plugin_dir = target_dir.join("plugin");
    let _ = fs::create_dir_all(&plugin_dir);
    let quotes_path = plugin_dir.join("quotes.json");
    let quotes_str = serde_json::to_string_pretty(quotes)
        .map_err(|e| format!("Failed to serialize quotes: {}", e))?;
    fs::write(&quotes_path, quotes_str)
        .map_err(|e| format!("Failed to write quotes.json: {}", e))?;

    Ok(())
}

#[tauri::command]
fn save_plugin_configs(
    app: AppHandle,
    setting: serde_json::Value,
    quotes: serde_json::Value,
) -> Result<bool, String> {
    let target_dir = get_writable_avatar_dir(&app);
    write_plugin_configs_to_dir(&target_dir, &setting, &quotes)?;

    // main ウィンドウ・settings ウィンドウへ設定更新イベントを発行
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("settings-updated", ());
    }
    if let Some(settings_win) = app.get_webview_window("settings") {
        let _ = settings_win.emit("settings-updated", ());
    }

    Ok(true)
}

#[tauri::command]
fn get_live_quotes(app: AppHandle) -> Result<serde_json::Value, String> {
    let default_val = serde_json::json!({
        "items": [],
        "updated_at": "",
        "last_wake_at": 0,
        "daily_wake_date": "",
        "daily_wake_count": 0,
        "recent_shown": []
    });

    let writable_path = get_writable_avatar_dir(&app).join("plugin").join("live_quotes.json");
    if writable_path.exists() {
        if let Ok(txt) = fs::read_to_string(&writable_path) {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&txt) {
                return Ok(parsed);
            }
        }
    }

    for dir in collect_avatar_dirs(&app) {
        let candidate = dir.join("plugin").join("live_quotes.json");
        if candidate.exists() {
            if let Ok(txt) = fs::read_to_string(&candidate) {
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&txt) {
                    return Ok(parsed);
                }
            }
        }
    }

    Ok(default_val)
}

#[tauri::command]
fn save_live_quotes(app: AppHandle, payload: serde_json::Value) -> Result<bool, String> {
    let plugin_dir = get_writable_avatar_dir(&app).join("plugin");
    let _ = fs::create_dir_all(&plugin_dir);
    let live_quotes_path = plugin_dir.join("live_quotes.json");
    let content = serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("Failed to serialize live_quotes: {}", e))?;
    fs::write(&live_quotes_path, content)
        .map_err(|e| format!("Failed to write live_quotes.json: {}", e))?;
    Ok(true)
}

fn extract_latest_assistant_text(messages_val: &serde_json::Value) -> Option<String> {
    let arr = messages_val.as_array()?;
    for item in arr.iter().rev() {
        if item.get("role").and_then(|v| v.as_str()) == Some("assistant") {
            if let Some(txt) = item.get("text").and_then(|v| v.as_str()) {
                return Some(txt.to_string());
            }
        }
    }
    None
}

fn normalize_url_for_compare(u: &str) -> String {
    let base = u.trim().split('?').next().unwrap_or("").split('#').next().unwrap_or("");
    base.trim_end_matches('/').to_lowercase()
}

pub fn is_same_chat_url(before_url: &str, after_url: &str) -> bool {
    let b = normalize_url_for_compare(before_url);
    let a = normalize_url_for_compare(after_url);
    !b.is_empty() && b == a
}

async fn wait_for_chat_ready(
    session: &WebviewWindow,
    expected_url: Option<&str>,
    timeout_ms: u64,
    did_navigate: bool,
) -> Result<bool, String> {
    let start = Instant::now();
    let timeout = Duration::from_millis(timeout_ms);

    if did_navigate {
        tokio::time::sleep(Duration::from_millis(2200)).await;
    } else {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    while start.elapsed() < timeout {
        let check_res = run_bridge_action(
            session,
            "check_chat_ready",
            &serde_json::json!({ "expectedUrl": expected_url }),
            1500,
        )
        .await;

        match check_res {
            Ok(val) => {
                let ready = val.get("ready").and_then(|v| v.as_bool()).unwrap_or(false);
                let url_matched = val.get("urlMatched").and_then(|v| v.as_bool()).unwrap_or(false);
                
                if ready && url_matched {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    return Ok(true);
                }
            }
            Err(_) => {}
        }

        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let err_msg = format!("Timed out waiting for chat ready (expected: {:?})", expected_url);
    Err(err_msg)
}

#[tauri::command]
async fn send_live_quotes_wake(
    app: AppHandle,
    text: String,
    chat_url: Option<String>,
) -> Result<serde_json::Value, String> {
    if !provider::current_provider().capabilities.supports_live_quotes {
        return Err("このプロバイダではライブつぶやき（自動ウェイク）は無効化されています。".to_string());
    }
    if safety::is_challenge_blocked() {
        return Err(safety::challenge_gate_status().format_mcp_error());
    }
    if mcp_server::has_pending_job() {
        return Err("MCP job is pending; live quotes wake skipped".to_string());
    }
    if let Err(rej) = safety::check_and_record_send(safety::SendChannel::AutoWake) {
        append_recovery_log(
            &app,
            "autowake_rate_limit_rejected",
            &format!("retry_after_secs={}, reason={}", rej.retry_after_secs, rej.reason),
        );
        return Err(rej.reason);
    }
    let session = ensure_session_window(&app)?;
    let pre_send = prepare_session_before_bridge_send(&app, &session, "send_live_quotes_wake").await;
    if let Some(err_msg) = pre_send.not_sent_retryable_error() {
        return Err(err_msg.to_string());
    }
    if let Some(ref url_str) = chat_url {
        let trimmed = url_str.trim();
        if trimmed.starts_with("https://") {
            let current_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();
            let norm_cur = normalize_url_for_compare(&current_url);
            let norm_target = normalize_url_for_compare(trimmed);
            if norm_cur != norm_target {
                if let Ok(parsed_url) = trimmed.parse::<tauri::Url>() {
                    let _ = session.navigate(parsed_url);
                    wait_for_chat_ready(&session, Some(trimmed), 15000, true).await?;
                } else {
                    return Err(format!("Invalid custom_chat_url: {}", trimmed));
                }
            } else {
                wait_for_chat_ready(&session, Some(trimmed), 5000, false).await?;
            }
        }
    } else {
    }

    // 送信直前の最新アシスタントメッセージ（過去ログベースライン）を取得
    let pre_msgs = run_bridge_action(
        &session,
        "get_messages",
        &serde_json::json!({ "limit": 5 }),
        3000,
    )
    .await
    .ok();
    let pre_wake_assistant = pre_msgs.as_ref().and_then(extract_latest_assistant_text);

    let send_res = send_message_via_bridge(&app, &session, &text, "send_live_quotes_wake").await?;

    Ok(serde_json::json!({
        "sendResult": send_res,
        "preWakeAssistant": pre_wake_assistant
    }))
}

#[tauri::command]
async fn navigate_session(app: AppHandle, url: String) -> Result<serde_json::Value, String> {
    let session = ensure_session_window(&app)?;
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Ok(serde_json::json!({ "ok": false }));
    }
    let current_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();
    let norm_cur = normalize_url_for_compare(&current_url);
    let norm_target = normalize_url_for_compare(trimmed);
    if norm_cur != norm_target {
        if let Ok(parsed_url) = trimmed.parse::<tauri::Url>() {
            let _ = session.navigate(parsed_url);
            let _ = wait_for_chat_ready(&session, Some(trimmed), 15000, true).await;
        } else {
            return Err(format!("Invalid URL: {}", trimmed));
        }
    } else {
        let _ = wait_for_chat_ready(&session, Some(trimmed), 5000, false).await;
    }

    let post_msgs = run_bridge_action(
        &session,
        "get_messages",
        &serde_json::json!({ "limit": 5 }),
        3000,
    )
    .await
    .ok();
    let latest_assistant = post_msgs.as_ref().and_then(extract_latest_assistant_text);

    Ok(serde_json::json!({
        "ok": true,
        "latestAssistant": latest_assistant
    }))
}

#[tauri::command]
fn open_avatar_dir(app: AppHandle, target: String) -> Result<bool, String> {
    ensure_avatar_seeds(&app);
    let base_dir = get_writable_avatar_dir(&app);
    let dir_to_open = if target == "plugin" {
        base_dir.join("plugin")
    } else if target == "lipsync" {
        base_dir.join("lipsync")
    } else {
        base_dir
    };

    let _ = fs::create_dir_all(&dir_to_open);

    #[cfg(target_os = "windows")]
    {
        let path_str = dir_to_open.to_string_lossy().to_string();
        std::process::Command::new("explorer")
            .arg(path_str)
            .spawn()
            .map_err(|e| format!("Failed to open explorer: {}", e))?;
    }

    Ok(true)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LipsyncStatus {
    pub has_close: bool,
    pub has_small: bool,
    pub has_mid: bool,
    pub has_open: bool,
    pub has_blink: bool,
    pub has_eye_half: bool,
    pub has_eye_close: bool,
    pub has_mouth_small: bool,
    pub has_mouth_mid: bool,
    pub has_mouth_open: bool,
    pub ready_mode: String, // "parts", "4step", "2step", or "incomplete"
    /// Issue #129 (案4 Phase 1b): avatars/lipsync/ 内の配置済み emotion_*.png 一覧
    #[serde(default)]
    pub emotion_part_files: Vec<String>,
}

fn validate_emotion_lipsync_delete_filename(raw: &str) -> Result<String, String> {
    let valid = validate_lipsync_filename(raw)?;
    if !valid.starts_with("emotion_") {
        return Err("基本パーツは削除できません。削除できるのは emotion_*.png の感情パーツのみです。".to_string());
    }
    Ok(valid)
}

fn collect_emotion_part_files(dir: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    for cat in ["happy", "gentle", "surprised", "sad", "serious"] {
        for part in ["base", "brow", "eye", "mouth_close", "mouth", "blush"] {
            let fname = format!("emotion_{}_{}.png", cat, part);
            if dir.join(&fname).is_file() {
                found.push(fname);
            }
        }
    }
    if dir.join("emotion_blush.png").is_file() {
        found.push("emotion_blush.png".to_string());
    }
    for mark in ["note", "bang", "sweat", "focus"] {
        let fname = format!("emotion_mark_{}.png", mark);
        if dir.join(&fname).is_file() {
            found.push(fname);
        }
    }
    found
}

fn validate_lipsync_filename(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Filename is empty".to_string());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err("Invalid filename path characters".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.ends_with(".png") || lower.len() <= 4 {
        return Err("Filename must end with .png".to_string());
    }
    let stem = &lower[..lower.len() - 4];
    if !stem
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("Filename contains unsupported characters".to_string());
    }
    Ok(lower)
}

fn decode_png_data_url(data_url: &str) -> Result<Vec<u8>, String> {
    const PREFIX: &str = "data:image/png;base64,";
    let trimmed = data_url.trim();
    let b64 = trimmed
        .strip_prefix(PREFIX)
        .ok_or_else(|| "Data URL must start with data:image/png;base64,".to_string())?;
    let bytes = BASE64_STANDARD
        .decode(b64)
        .map_err(|e| format!("Failed to decode base64 PNG: {}", e))?;
    if bytes.len() < 8 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("Decoded payload is not a valid PNG image".to_string());
    }
    Ok(bytes)
}

fn determine_lipsync_ready_mode(
    has_close: bool,
    has_small: bool,
    has_mid: bool,
    has_open: bool,
    has_mouth_small: bool,
    has_mouth_mid: bool,
    has_mouth_open: bool,
    has_eye_half: bool,
    has_eye_close: bool,
) -> String {
    let has_mouth_parts = has_mouth_open || has_mouth_mid || has_mouth_small;
    let has_eye_parts = has_eye_close || has_eye_half;
    if has_close && (has_mouth_parts || has_eye_parts) {
        "parts".to_string()
    } else if has_close && has_small && has_mid && has_open {
        "4step".to_string()
    } else if has_close && has_open {
        "2step".to_string()
    } else {
        "incomplete".to_string()
    }
}

fn inspect_lipsync_dir(dir: &std::path::Path) -> LipsyncStatus {
    let exists_any = |names: &[&str]| names.iter().any(|n| dir.join(n).is_file());
    let has_close = exists_any(&["close.png", "speak_close.png"]);
    let has_small = exists_any(&["small.png", "speak_small.png"]);
    let has_mid = exists_any(&["mid.png", "speak_mid.png"]);
    let has_open = exists_any(&["open.png", "speak_open.png"]);
    let has_blink = exists_any(&["blink.png"]);
    let has_eye_half = exists_any(&["eye_half.png"]);
    let has_eye_close = exists_any(&["eye_close.png"]);
    let has_mouth_small = exists_any(&["mouth_small.png"]);
    let has_mouth_mid = exists_any(&["mouth_mid.png", "mouth_half.png"]);
    let has_mouth_open = exists_any(&["mouth_open.png"]);

    let ready_mode = determine_lipsync_ready_mode(
        has_close,
        has_small,
        has_mid,
        has_open,
        has_mouth_small,
        has_mouth_mid,
        has_mouth_open,
        has_eye_half,
        has_eye_close,
    );

    let emotion_part_files = collect_emotion_part_files(dir);

    LipsyncStatus {
        has_close,
        has_small,
        has_mid,
        has_open,
        has_blink,
        has_eye_half,
        has_eye_close,
        has_mouth_small,
        has_mouth_mid,
        has_mouth_open,
        ready_mode,
        emotion_part_files,
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LipsyncPack {
    pub ready_mode: String, // "parts", "4step", "2step", or "incomplete"
    pub close: Option<String>,
    pub small: Option<String>,
    pub mid: Option<String>,
    pub open: Option<String>,
    pub blink: Option<String>,
    pub eye_half: Option<String>,
    pub eye_close: Option<String>,
    pub mouth_small: Option<String>,
    pub mouth_mid: Option<String>,
    pub mouth_open: Option<String>,
    /// Stage 3 (Issue #100) 案4 予約スロット: `emotion_<category>_<part>.png`（未配置時は空マップ）
    #[serde(default)]
    pub emotion_parts: std::collections::HashMap<String, String>,
}

fn load_lipsync_png_data_url(dir: &std::path::Path, candidates: &[&str]) -> Option<String> {
    for name in candidates {
        let path = dir.join(name);
        if path.is_file() {
            if let Ok(bytes) = fs::read(&path) {
                if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
                    return Some(format!(
                        "data:image/png;base64,{}",
                        BASE64_STANDARD.encode(&bytes)
                    ));
                }
            }
        }
    }
    None
}

fn load_lipsync_pack_from_dir(dir: &std::path::Path) -> LipsyncPack {
    let close = load_lipsync_png_data_url(dir, &["close.png", "speak_close.png"]);
    let small = load_lipsync_png_data_url(dir, &["small.png", "speak_small.png"]);
    let mid = load_lipsync_png_data_url(dir, &["mid.png", "speak_mid.png"]);
    let open = load_lipsync_png_data_url(dir, &["open.png", "speak_open.png"]);
    let blink = load_lipsync_png_data_url(dir, &["blink.png"]);
    let eye_half = load_lipsync_png_data_url(dir, &["eye_half.png"]);
    let eye_close = load_lipsync_png_data_url(dir, &["eye_close.png"]);
    let mouth_small = load_lipsync_png_data_url(dir, &["mouth_small.png"]);
    let mouth_mid = load_lipsync_png_data_url(dir, &["mouth_mid.png", "mouth_half.png"]);
    let mouth_open = load_lipsync_png_data_url(dir, &["mouth_open.png"]);

    // Stage 3 / Issue #128 案4: 感情別追加パーツ・共通頬赤み・自作感情符を自動検出して一括プリロード
    let mut emotion_parts = std::collections::HashMap::new();
    for cat in ["happy", "gentle", "surprised", "sad", "serious"] {
        for part in ["base", "brow", "eye", "mouth_close", "mouth", "blush"] {
            let key = format!("emotion_{}_{}", cat, part);
            let fname = format!("{}.png", key);
            if let Some(data_url) = load_lipsync_png_data_url(dir, &[fname.as_str()]) {
                emotion_parts.insert(key, data_url);
            }
        }
    }
    if let Some(data_url) = load_lipsync_png_data_url(dir, &["emotion_blush.png"]) {
        emotion_parts.insert("emotion_blush".to_string(), data_url);
    }
    for mark in ["note", "bang", "sweat", "focus"] {
        let key = format!("emotion_mark_{}", mark);
        let fname = format!("{}.png", key);
        if let Some(data_url) = load_lipsync_png_data_url(dir, &[fname.as_str()]) {
            emotion_parts.insert(key, data_url);
        }
    }

    let ready_mode = determine_lipsync_ready_mode(
        close.is_some(),
        small.is_some(),
        mid.is_some(),
        open.is_some(),
        mouth_small.is_some(),
        mouth_mid.is_some(),
        mouth_open.is_some(),
        eye_half.is_some(),
        eye_close.is_some(),
    );

    LipsyncPack {
        ready_mode,
        close,
        small,
        mid,
        open,
        blink,
        eye_half,
        eye_close,
        mouth_small,
        mouth_mid,
        mouth_open,
        emotion_parts,
    }
}

#[tauri::command]
fn get_lipsync_pack(app: AppHandle) -> Result<LipsyncPack, String> {
    ensure_avatar_seeds(&app);
    let dir = get_writable_avatar_dir(&app).join("lipsync");
    Ok(load_lipsync_pack_from_dir(&dir))
}

#[tauri::command]
fn get_lipsync_status(app: AppHandle) -> Result<LipsyncStatus, String> {
    ensure_avatar_seeds(&app);
    let dir = get_writable_avatar_dir(&app).join("lipsync");
    Ok(inspect_lipsync_dir(&dir))
}

fn validate_preview_emotion_category(raw: &str) -> Result<String, String> {
    let cat = raw.trim().to_ascii_lowercase();
    match cat.as_str() {
        "neutral" | "happy" | "gentle" | "surprised" | "sad" | "serious" => Ok(cat),
        _ => Err(format!("未対応の感情カテゴリです: {}", raw)),
    }
}

/// Issue #128 (案4 Phase 1a): 設定画面を開いている自プロバイダの main ウィンドウのみへ
/// TTS 発話・吹き出しを伴わない純粋な感情表示プレビューを送出する。
#[tauri::command]
fn preview_emotion_expression(
    app: AppHandle,
    category: String,
    duration_ms: Option<u64>,
    marks_enabled: Option<bool>,
    intensity: Option<u8>,
    lipsync_demo: Option<bool>,
) -> Result<bool, String> {
    let valid_cat = validate_preview_emotion_category(&category)?;
    let clamped_duration = duration_ms.unwrap_or(2400).clamp(500, 6000);
    let clamped_intensity = intensity.map(|v| v.min(100));
    if let Some(main_win) = app.get_webview_window("main") {
        let payload = serde_json::json!({
            "category": valid_cat,
            "duration_ms": clamped_duration,
            "marks_enabled": marks_enabled,
            "intensity": clamped_intensity,
            "lipsync_demo": lipsync_demo.unwrap_or(false),
        });
        let _ = main_win.emit("preview-emotion-expression", payload);
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
fn save_lipsync_image(
    app: AppHandle,
    file_name: String,
    data_url: String,
) -> Result<LipsyncStatus, String> {
    ensure_avatar_seeds(&app);
    let valid_name = validate_lipsync_filename(&file_name)?;
    let png_bytes = decode_png_data_url(&data_url)?;

    let dir = get_writable_avatar_dir(&app).join("lipsync");
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create lipsync dir: {}", e))?;

    let target_path = dir.join(&valid_name);
    let tmp_path = dir.join(format!("{}.tmp", valid_name));
    fs::write(&tmp_path, &png_bytes)
        .map_err(|e| format!("Failed to write temp PNG file: {}", e))?;
    if target_path.exists() {
        let _ = fs::remove_file(&target_path);
    }
    fs::rename(&tmp_path, &target_path)
        .map_err(|e| format!("Failed to finalize PNG file: {}", e))?;

    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("settings-updated", ());
    }

    Ok(inspect_lipsync_dir(&dir))
}

/// Issue #129 (案4 Phase 1b): 配置済みの感情パーツ（`emotion_*.png` のみ）を安全に個別削除する。
/// 基本パーツ（`close.png`・`mouth_*.png`・`eye_*.png` 等）の誤削除はバックエンド側で物理拒否する。
fn delete_emotion_lipsync_image_in_dir(dir: &std::path::Path, file_name: &str) -> Result<LipsyncStatus, String> {
    let valid_name = validate_emotion_lipsync_delete_filename(file_name)?;
    let target_path = dir.join(&valid_name);
    if target_path.is_file() {
        fs::remove_file(&target_path)
            .map_err(|e| format!("感情パーツの削除に失敗しました: {}", e))?;
    }
    Ok(inspect_lipsync_dir(dir))
}

#[tauri::command]
fn delete_emotion_lipsync_image(
    app: AppHandle,
    file_name: String,
) -> Result<LipsyncStatus, String> {
    ensure_avatar_seeds(&app);
    let dir = get_writable_avatar_dir(&app).join("lipsync");
    let status = delete_emotion_lipsync_image_in_dir(&dir, &file_name)?;
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("settings-updated", ());
    }
    Ok(status)
}

#[tauri::command]
async fn open_settings_window(app: AppHandle) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(true);
    }

    let spec = provider::current_provider();
    let mut builder = WebviewWindowBuilder::new(
        &app,
        "settings",
        WebviewUrl::App("settings.html".into()),
    )
    .title(spec.settings_window_title)
    .inner_size(640.0, 720.0)
    .min_inner_size(480.0, 540.0)
    .resizable(true)
    .visible(true)
    .center();

    // main ウィンドウと同一のプロバイダ専用 data_directory を明示指定（EBWebView 競合防止・環境オプション一致）
    if let Ok(data_dir) = provider::resolve_provider_data_dir(&app) {
        builder = builder.data_directory(data_dir);
    }

    let win = builder
        .build()
        .map_err(|e| format!("Failed to create settings window: {}", e))?;

    let _ = win.set_icon(tauri::include_image!("icons/128x128.png"));
    let _ = win.set_focus();
    Ok(true)
}

#[tauri::command]
async fn close_settings_window(app: AppHandle) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.destroy();
    }
    Ok(true)
}

pub fn load_avatar_video_pack_from_dirs(
    avatar_dirs: &[PathBuf],
    configs: PluginConfigsPayload,
) -> AvatarVideoPack {
    let load_one_opt = |name: &str| -> Option<String> {
        for dir in avatar_dirs {
            let file_path = dir.join(name);
            if file_path.exists() {
                if let Ok(bytes) = fs::read(&file_path) {
                    if !bytes.is_empty() {
                        return Some(format!(
                            "data:video/mp4;base64,{}",
                            BASE64_STANDARD.encode(&bytes)
                        ));
                    }
                }
            }
        }
        None
    };

    let idle = load_one_opt("idle.mp4").unwrap_or_default();
    let waking = load_one_opt("waking.mp4").unwrap_or_else(|| idle.clone());
    let working = load_one_opt("working.mp4").unwrap_or_else(|| idle.clone());
    let making_something = load_one_opt("making_something.mp4").unwrap_or_else(|| working.clone());
    let milestone_level_up = load_one_opt("milestone_level_up.mp4").unwrap_or_else(|| idle.clone());
    let plugins = collect_plugins_from_dirs(avatar_dirs);

    AvatarVideoPack {
        idle,
        waking,
        working,
        making_something,
        milestone_level_up,
        plugins,
        setting: configs.setting,
        quotes: configs.quotes,
    }
}

#[tauri::command]
fn get_avatar_video_pack(app: AppHandle) -> Result<AvatarVideoPack, String> {
    let avatar_dirs = collect_avatar_dirs(&app);
    let configs = load_plugin_configs_from_dirs(&avatar_dirs);
    Ok(load_avatar_video_pack_from_dirs(&avatar_dirs, configs))
}

#[tauri::command]
async fn get_avatar_data_url(
    app: AppHandle,
    force_refresh: Option<bool>,
) -> Result<String, String> {
    let cache_path = get_avatar_cache_path(&app)?;
    let force = force_refresh.unwrap_or(false);

    if !force && cache_path.exists() {
        if let Ok(content) = fs::read_to_string(&cache_path) {
            let trimmed = content.trim();
            if trimmed.starts_with("data:video/") {
                return Ok(trimmed.to_string());
            }
        }
    }

    // セッションからアバター動画 Base64 を取得
    let session = ensure_session_window(&app)?;
    let res = run_bridge_action(&session, "get_avatar", &serde_json::json!({}), 30000).await?;

    let data_url = res
        .as_str()
        .ok_or_else(|| "Avatar result is not a string".to_string())?;

    if data_url.starts_with("data:video/") {
        let _ = fs::write(&cache_path, data_url);
        Ok(data_url.to_string())
    } else {
        Err("Invalid avatar data URL received".to_string())
    }
}

#[tauri::command]
async fn get_chat_messages(
    app: AppHandle,
    limit: Option<usize>,
) -> Result<Vec<ChatMessage>, String> {
    let session = ensure_session_window(&app)?;
    let msg_limit = limit.unwrap_or(5);
    let res = run_bridge_action(
        &session,
        "get_messages",
        &serde_json::json!({ "limit": msg_limit }),
        8000,
    )
    .await?;

    let messages: Vec<ChatMessage> = serde_json::from_value(res)
        .map_err(|e| format!("Failed to parse chat messages: {}", e))?;
    Ok(messages)
}

#[tauri::command]
async fn get_delivery_status(app: AppHandle) -> Result<serde_json::Value, String> {
    let session = ensure_session_window(&app)?;
    let mut meta = run_bridge_action(
        &session,
        "get_messages_meta",
        &serde_json::json!({ "limit": 2, "includeMessages": false }),
        5000,
    )
    .await?;
    let is_focused = session.is_focused().unwrap_or(false);
    if let Some(obj) = meta.as_object_mut() {
        obj.insert("session_focused".to_string(), serde_json::json!(is_focused));
    }
    Ok(meta)
}

#[tauri::command]
async fn inspect_latest_message(app: AppHandle) -> Result<serde_json::Value, String> {
    let session = ensure_session_window(&app)?;
    let res = run_bridge_action(&session, "inspect_latest", &serde_json::json!({}), 20000).await;
    match res {
        Ok(val) => {
            if let Ok(dir) = provider::resolve_provider_data_dir(&app) {
                let dump_path = dir.join("latest_inspect.json");
                let _ = fs::write(&dump_path, serde_json::to_string_pretty(&val).unwrap_or_default());
            }
            Ok(val)
        }
        Err(e) => {
            if let Ok(dir) = provider::resolve_provider_data_dir(&app) {
                let dump_path = dir.join("latest_inspect_error.txt");
                let _ = fs::write(&dump_path, format!("inspect_latest error: {}", e));
            }
            Err(e)
        }
    }
}

pub(crate) async fn prepare_session_before_bridge_send(
    app: &AppHandle,
    session: &WebviewWindow,
    trigger: &str,
) -> PreSendPrepareOutcome {
    let total_limit = Duration::from_secs(PRE_SEND_RECOVERY_TOTAL_TIMEOUT_SECS);
    let reload_wait_limit = Duration::from_secs(PRE_SEND_RELOAD_WAIT_TIMEOUT_SECS);

    let fut = async {
        // 1. OS 復帰リロードが進行中であれば完了を最大 10 秒待機して衝突を防ぐ (Issue #92, #93)
        if SESSION_RELOADING.load(Ordering::Acquire) {
            let start = Instant::now();
            while SESSION_RELOADING.load(Ordering::Acquire) && start.elapsed() < reload_wait_limit {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            if SESSION_RELOADING.load(Ordering::Acquire) {
                append_recovery_log(
                    app,
                    "pre_send_resume_recovery_timeout",
                    &format!(
                        "trigger={}, phase=wait_reloading, limit_secs={}, total_limit_secs={}, unbounded_worst_case_secs=43",
                        trigger, PRE_SEND_RELOAD_WAIT_TIMEOUT_SECS, PRE_SEND_RECOVERY_TOTAL_TIMEOUT_SECS
                    ),
                );
                return PreSendPrepareOutcome::ReloadStillInProgress;
            }
        }

        // 2. スリープ復帰後の保留リカバリが残っており、セッションがフォアグラウンドでフォーカスを持っていない
        //    （非表示・最小化・他ウィンドウの裏側）なら送信直前に安全リロードを回収
        let pending = PENDING_POST_RESUME_RECOVERY.load(Ordering::Acquire);
        let is_visible = session.is_visible().unwrap_or(false);
        let is_minimized = session.is_minimized().unwrap_or(false);
        let is_focused = session.is_focused().unwrap_or(false);
        if should_run_pre_send_resume_recovery(pending, is_visible, is_minimized, is_focused) {
            append_recovery_log(
                app,
                "pre_send_resume_recovery",
                &format!(
                    "trigger={}, visible={}, minimized={}, focused={}, total_limit_secs={}",
                    trigger, is_visible, is_minimized, is_focused, PRE_SEND_RECOVERY_TOTAL_TIMEOUT_SECS
                ),
            );
            match reload_session_internal(
                app.clone(),
                format!("pre_send_resume_recovery({})", trigger),
                false,
                false,
            )
            .await
            {
                Ok(res) if res.success => {
                    PENDING_POST_RESUME_RECOVERY.store(false, Ordering::Release);
                    return PreSendPrepareOutcome::Reloaded;
                }
                Ok(res) if res.skipped_reason.as_deref() == Some("already_reloading") => {
                    append_recovery_log(
                        app,
                        "pre_send_resume_recovery_timeout",
                        &format!("trigger={}, phase=already_reloading_race", trigger),
                    );
                    return PreSendPrepareOutcome::ReloadStillInProgress;
                }
                _ => {
                    return PreSendPrepareOutcome::SkippedOrFailed;
                }
            }
        }

        PreSendPrepareOutcome::Ready
    };

    match tokio::time::timeout(total_limit, fut).await {
        Ok(outcome) => outcome,
        Err(_) => {
            append_recovery_log(
                app,
                "pre_send_resume_recovery_timeout",
                &format!(
                    "trigger={}, phase=total_timeout, limit_secs={}, budget_breakdown=wait_reloading(10s)+inspect(3s)+ready(15s)+url_restore(15s)=43s_capped_to_20s",
                    trigger, PRE_SEND_RECOVERY_TOTAL_TIMEOUT_SECS
                ),
            );
            PreSendPrepareOutcome::RecoveryTimedOut
        }
    }
}

/// フォーカスを奪わない一時可視化ウェイク (SW_SHOWNOACTIVATE) の閾値と状態管理 (Issue #134)
pub(crate) const NO_ACTIVATE_WAKE_PRE_SEND_GAP_SECS: u64 = 600;
pub(crate) const NO_ACTIVATE_WAKE_STALL_GAP_SECS: u64 = 300;
const NO_ACTIVATE_WAKE_SETTLE_DELAY_MS: u64 = 350;
const NO_ACTIVATE_WAKE_RESTORE_POLL_MS: u64 = 500;
const NO_ACTIVATE_WAKE_RESTORE_DEADLINE_SECS: u64 = 90;

/// 新規送信やユーザー操作で古い復元タスクを無効化する世代トークン (Issue #134)
static NOACTIVATE_WAKE_GENERATION: AtomicU64 = AtomicU64::new(0);
static ACTIVE_NOACTIVATE_WAKE_RESTORE: std::sync::Mutex<Option<NoActivateWakeRestore>> =
    std::sync::Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NoActivateWakeRestore {
    pub was_visible: bool,
    pub was_minimized: bool,
    pub was_focused: bool,
    pub show_ret: i32,
    pub generation: u64,
}

/// 連続送信や割り込み送信時に、元の復元状態（was_visible / was_minimized / was_focused）を失わずに世代を引き継ぐ
pub(crate) fn inherit_wake_restore_state(
    existing: Option<NoActivateWakeRestore>,
    new_generation: u64,
    fresh_show_ret: Option<i32>,
) -> Option<NoActivateWakeRestore> {
    let base = existing?;
    Some(NoActivateWakeRestore {
        was_visible: base.was_visible,
        was_minimized: base.was_minimized,
        was_focused: base.was_focused,
        show_ret: fresh_show_ret.unwrap_or(base.show_ret),
        generation: new_generation,
    })
}

fn take_or_clear_active_restore_if_gen(generation: u64) {
    if let Ok(mut guard) = ACTIVE_NOACTIVATE_WAKE_RESTORE.lock() {
        if guard.map(|r| r.generation) == Some(generation) {
            *guard = None;
        }
    }
}

fn set_active_restore(restore: NoActivateWakeRestore) {
    if let Ok(mut guard) = ACTIVE_NOACTIVATE_WAKE_RESTORE.lock() {
        *guard = Some(restore);
    }
}

fn peek_active_restore() -> Option<NoActivateWakeRestore> {
    ACTIVE_NOACTIVATE_WAKE_RESTORE.lock().ok().and_then(|g| *g)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RestorePollDecision {
    KeepWaiting,
    Restore(&'static str),
    Superseded,
    KeepForUser,
}

pub(crate) fn compute_send_gap_secs(
    secs_since_last_send: Option<u64>,
    secs_since_unfocused: Option<u64>,
    is_focused: bool,
) -> u64 {
    // 非フォーカス時は「前回送信からの秒数」と「フォーカス喪失後の秒数」の小さい方を採用し、
    // 直前に手動でセッション画面を触っていた場合の不要な可視化を防ぐ。
    // ただし最小化中に is_focused=true を返す誤検知ケースでは secs_since_last_send を採用する。
    if !is_focused {
        if let (Some(s), Some(u)) = (secs_since_last_send, secs_since_unfocused) {
            return s.min(u);
        }
    }
    secs_since_last_send.or(secs_since_unfocused).unwrap_or(0)
}

pub(crate) fn bump_noactivate_wake_generation() -> u64 {
    NOACTIVATE_WAKE_GENERATION.fetch_add(1, Ordering::AcqRel) + 1
}

pub(crate) fn evaluate_restore_poll_decision(
    my_generation: u64,
    current_generation: u64,
    user_interacted: bool,
    is_generating: bool,
    reply_tail_present: bool,
    deadline_reached: bool,
) -> RestorePollDecision {
    if my_generation != current_generation {
        return RestorePollDecision::Superseded;
    }
    if user_interacted {
        return RestorePollDecision::KeepForUser;
    }
    // 生成開始直後に再最小化するとストリーミング描画・完了検知が鈍る恐れがあるため、
    // 返信完了（生成終了かつ末尾 assistant 出現）を確認するか deadline 到達まで可視化を保つ。
    if !is_generating && reply_tail_present {
        return RestorePollDecision::Restore("reply_completed");
    }
    if deadline_reached {
        return RestorePollDecision::Restore("deadline");
    }
    RestorePollDecision::KeepWaiting
}

pub(crate) fn should_wake_before_send(
    gap_secs: u64,
    is_visible: bool,
    is_minimized: bool,
    _is_focused: bool,
    is_user_busy_fullscreen: bool,
) -> bool {
    // Windows では最小化・非表示のまま session.is_focused() が true を返すケースがある（2026-12-19 07:30 再現）。
    // ユーザーが実際に表示して見ている状態 (is_visible && !is_minimized) だけを除外する。
    !is_user_busy_fullscreen
        && (!is_visible || is_minimized)
        && gap_secs >= NO_ACTIVATE_WAKE_PRE_SEND_GAP_SECS
}

pub(crate) fn should_wake_on_stall_warning(
    already_attempted: bool,
    gap_secs: u64,
    is_visible: bool,
    is_minimized: bool,
    _is_focused: bool,
    is_user_busy_fullscreen: bool,
) -> bool {
    !already_attempted
        && !is_user_busy_fullscreen
        && (!is_visible || is_minimized)
        && gap_secs >= NO_ACTIVATE_WAKE_STALL_GAP_SECS
}

/// 一時可視化ウェイク（SW_SHOWNOACTIVATE）をスキップした理由を返す純粋判定（Issue #146）。
/// `None` のときはウェイク対象。
pub(crate) fn classify_wake_skip_reason(
    already_attempted: bool,
    gap_secs: u64,
    min_gap_secs: u64,
    is_visible: bool,
    is_minimized: bool,
    is_user_busy_fullscreen: bool,
) -> Option<&'static str> {
    if already_attempted {
        Some("already_attempted")
    } else if is_user_busy_fullscreen {
        Some("user_busy_fullscreen")
    } else if is_visible && !is_minimized {
        Some("already_visible")
    } else if gap_secs < min_gap_secs {
        Some("gap_below_threshold")
    } else {
        None
    }
}

pub(crate) fn should_restore_window_after_wake(
    was_visible: bool,
    was_minimized: bool,
    was_focused_at_wake: bool,
    is_focused_now: bool,
    is_foreground_now: bool,
) -> Option<&'static str> {
    if is_foreground_now || (!was_focused_at_wake && is_focused_now) {
        return None;
    }
    if was_minimized {
        Some("minimize")
    } else if !was_visible {
        Some("hide")
    } else {
        None
    }
}

#[cfg(windows)]
pub(crate) fn is_user_in_fullscreen_or_presentation() -> bool {
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    let mut state = 0i32;
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    if hr != 0 {
        return false;
    }
    matches!(
        state,
        x if x == QUNS_BUSY || x == QUNS_RUNNING_D3D_FULL_SCREEN || x == QUNS_PRESENTATION_MODE
    )
}

#[cfg(not(windows))]
pub(crate) fn is_user_in_fullscreen_or_presentation() -> bool {
    false
}

#[cfg(windows)]
pub(crate) fn is_session_foreground_win32(session: &WebviewWindow) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    match session.hwnd() {
        Ok(hwnd) => {
            let fg = unsafe { GetForegroundWindow() };
            !fg.is_null() && fg == hwnd.0 as _
        }
        Err(_) => false,
    }
}

#[cfg(not(windows))]
pub(crate) fn is_session_foreground_win32(_session: &WebviewWindow) -> bool {
    false
}

#[cfg(windows)]
pub(crate) fn try_show_session_noactivate(session: &WebviewWindow) -> Option<NoActivateWakeRestore> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
    let was_visible = session.is_visible().unwrap_or(false);
    let was_minimized = session.is_minimized().unwrap_or(false);
    let was_focused = session.is_focused().unwrap_or(false);
    let hwnd = session.hwnd().ok()?.0 as _;
    // HWND_BOTTOM へ送ると他ウィンドウ遮蔽でウェイク効果が消えたり次回手動表示まで最背面化が残るため、
    // まずは SW_SHOWNOACTIVATE 単体で元の Z オーダーを保ったまま描画エンジンを起こす (Issue #134)。
    let show_ret = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    let generation = bump_noactivate_wake_generation();
    let existing = peek_active_restore();
    let restore = inherit_wake_restore_state(existing, generation, Some(show_ret)).unwrap_or(
        NoActivateWakeRestore {
            was_visible,
            was_minimized,
            was_focused,
            show_ret,
            generation,
        },
    );
    set_active_restore(restore);
    Some(restore)
}

#[cfg(not(windows))]
pub(crate) fn try_show_session_noactivate(_session: &WebviewWindow) -> Option<NoActivateWakeRestore> {
    None
}

#[cfg(windows)]
pub(crate) fn apply_session_restore_action(session: &WebviewWindow, action: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, SW_SHOWMINNOACTIVE};
    let Ok(hwnd_raw) = session.hwnd() else {
        return false;
    };
    let hwnd = hwnd_raw.0 as _;
    match action {
        "minimize" => unsafe {
            ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
            true
        },
        "hide" => unsafe {
            ShowWindow(hwnd, SW_HIDE);
            true
        },
        _ => false,
    }
}

#[cfg(not(windows))]
pub(crate) fn apply_session_restore_action(_session: &WebviewWindow, _action: &str) -> bool {
    false
}

pub(crate) fn spawn_noactivate_wake_restore_task(
    app: AppHandle,
    session: WebviewWindow,
    restore: NoActivateWakeRestore,
    phase: &'static str,
) {
    tokio::spawn(async move {
        let deadline = Instant::now() + Duration::from_secs(NO_ACTIVATE_WAKE_RESTORE_DEADLINE_SECS);
        let mut observed_activity = false;
        let mut baseline_last_assistant: Option<i64> = None;
        let restore_reason: &'static str;

        loop {
            let now = Instant::now();
            if now < deadline {
                let remaining = deadline.saturating_duration_since(now);
                let sleep_dur = remaining.min(Duration::from_millis(NO_ACTIVATE_WAKE_RESTORE_POLL_MS));
                tokio::time::sleep(sleep_dur).await;
            }

            let cur_gen = NOACTIVATE_WAKE_GENERATION.load(Ordering::Acquire);
            let focused_now = session.is_focused().unwrap_or(false);
            let fg_now = is_session_foreground_win32(&session);
            let user_interacted = fg_now || (!restore.was_focused && focused_now);

            let mut is_gen = false;
            let mut reply_tail_present = false;
            if cur_gen == restore.generation && !user_interacted {
                let bridge_timeout_ms = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, 2500) as u64;
                if let Ok(meta_val) = run_bridge_action(
                    &session,
                    "get_messages_meta",
                    &serde_json::json!({ "limit": 2, "includeMessages": false }),
                    bridge_timeout_ms,
                )
                .await
                {
                    is_gen = meta_val
                        .get("is_generating")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let last_u = meta_val
                        .get("last_user_index")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(-1);
                    let last_a = meta_val
                        .get("last_assistant_index")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(-1);
                    if baseline_last_assistant.is_none() {
                        baseline_last_assistant = Some(last_a);
                    }
                    if is_gen || (last_u >= 0 && last_a > last_u) {
                        observed_activity = true;
                    }
                    let new_assistant_appeared = baseline_last_assistant
                        .map(|b| last_a > b && last_a > last_u)
                        .unwrap_or(false);
                    reply_tail_present = new_assistant_appeared
                        || (observed_activity && last_u >= 0 && last_a > last_u);
                }
            }

            let cur_gen_after = NOACTIVATE_WAKE_GENERATION.load(Ordering::Acquire);
            let focused_after = session.is_focused().unwrap_or(false);
            let fg_after = is_session_foreground_win32(&session);
            let user_interacted_after =
                user_interacted || fg_after || (!restore.was_focused && focused_after);
            let deadline_reached = Instant::now() >= deadline;

            match evaluate_restore_poll_decision(
                restore.generation,
                cur_gen_after,
                user_interacted_after,
                is_gen,
                reply_tail_present,
                deadline_reached,
            ) {
                RestorePollDecision::KeepWaiting => continue,
                RestorePollDecision::Superseded => {
                    append_recovery_log(
                        &app,
                        "noactivate_wake_superseded",
                        &format!(
                            "phase={}, gen={}, cur_gen={}",
                            phase, restore.generation, cur_gen_after
                        ),
                    );
                    return;
                }
                RestorePollDecision::KeepForUser => {
                    take_or_clear_active_restore_if_gen(restore.generation);
                    append_recovery_log(
                        &app,
                        "noactivate_wake_kept_by_user",
                        &format!(
                            "phase={}, gen={}, focused={}, fg={}",
                            phase, restore.generation, focused_after, fg_after
                        ),
                    );
                    return;
                }
                RestorePollDecision::Restore(reason) => {
                    restore_reason = reason;
                    break;
                }
            }
        }

        let focused_now = session.is_focused().unwrap_or(false);
        let fg_now = is_session_foreground_win32(&session);
        take_or_clear_active_restore_if_gen(restore.generation);
        match should_restore_window_after_wake(
            restore.was_visible,
            restore.was_minimized,
            restore.was_focused,
            focused_now,
            fg_now,
        ) {
            Some(action) => {
                let applied = apply_session_restore_action(&session, action);
                append_recovery_log(
                    &app,
                    "noactivate_wake_restored",
                    &format!(
                        "phase={}, gen={}, action={}, applied={}, reason={}",
                        phase, restore.generation, action, applied, restore_reason
                    ),
                );
            }
            None => {
                append_recovery_log(
                    &app,
                    "noactivate_wake_kept_by_user",
                    &format!(
                        "phase={}, gen={}, focused={}, fg={}, reason={}",
                        phase, restore.generation, focused_now, fg_now, restore_reason
                    ),
                );
            }
        }
    });
}

/// 診断・ウェイク連携用の詳細戻り値付きブリッジ送信ヘルパー (Issue #93, #113, #134)。
pub(crate) async fn send_message_via_bridge_with_diag(
    app: &AppHandle,
    session: &WebviewWindow,
    text: &str,
    trigger: &str,
) -> (Result<serde_json::Value, String>, bool, u64) {
    let _send_guard = bridge_send_lock().lock().await;
    let provider_key = provider::current_provider().key;
    let chars = text.chars().count();
    let is_visible = session.is_visible().unwrap_or(false);
    let is_minimized = session.is_minimized().unwrap_or(false);
    let is_focused = session.is_focused().unwrap_or(false);
    let now_secs = now_epoch_secs();
    let send_gap_opt = elapsed_secs_since_atomic(&LAST_BRIDGE_SEND_EPOCH_SECS, now_secs);
    let unfocused_gap_opt = if is_focused {
        Some(0)
    } else {
        elapsed_secs_since_atomic(&LAST_SESSION_UNFOCUSED_EPOCH_SECS, now_secs)
    };
    let gap_secs = compute_send_gap_secs(send_gap_opt, unfocused_gap_opt, is_focused);
    // 新規送信が始まった時点で世代を進め、前の復元タスクから所有権を引き継ぐ。
    // gap 不足等で今回新規ウェイクしない場合でも、元の最小化・非表示状態を失わないようにする (Issue #134)。
    let send_gen = bump_noactivate_wake_generation();
    let mut wake_restore: Option<NoActivateWakeRestore> =
        inherit_wake_restore_state(peek_active_restore(), send_gen, None);
    if let Some(inherited) = wake_restore {
        set_active_restore(inherited);
    }
    let secs_since_last_send = send_gap_opt
        .map(|s| s.to_string())
        .unwrap_or_else(|| "none".to_string());
    let secs_since_unfocused = unfocused_gap_opt
        .map(|s| s.to_string())
        .unwrap_or_else(|| "none".to_string());
    let started = Instant::now();

    append_recovery_log(
        app,
        "bridge_send_start",
        &format!(
            "provider={}, trigger={}, chars={}, visible={}, minimized={}, focused={}, secs_since_last_send={}, secs_since_unfocused={}",
            provider_key, trigger, chars, is_visible, is_minimized, is_focused, secs_since_last_send, secs_since_unfocused
        ),
    );

    let prep = prepare_session_before_bridge_send(app, session, trigger).await;
    let prep_label = prep.as_log_label();
    if let Some(err_msg) = prep.not_sent_retryable_error() {
        append_recovery_log(
            app,
            "bridge_send_err",
            &format!(
                "provider={}, trigger={}, chars={}, pre_send={}, elapsed_ms={}, phase=pre_send_prepare, error={}",
                provider_key,
                trigger,
                chars,
                prep_label,
                started.elapsed().as_millis(),
                err_msg
            ),
        );
        if let Some(restore) = wake_restore {
            spawn_noactivate_wake_restore_task(
                app.clone(),
                session.clone(),
                restore,
                "inherited_abort",
            );
        }
        return (Err(err_msg.to_string()), false, gap_secs);
    }

    // 候補2a (Issue #134): 非表示/最小化＋非フォーカス＋前回送信から10分以上なら
    // OS フォーカスを奪わずに SW_SHOWNOACTIVATE で一時可視化し、描画エンジンを起こしてから送信する。
    let fullscreen_busy = is_user_in_fullscreen_or_presentation();
    let mut pre_send_wake_attempted = false;
    if should_wake_before_send(gap_secs, is_visible, is_minimized, is_focused, fullscreen_busy) {
        let attempted_restore = try_show_session_noactivate(session);
        // 実際にウェイク適用できた場合のみ試行済みフラグを立て、失敗時は 18 秒警告時の再試行を許可する
        pre_send_wake_attempted = attempted_restore.is_some();
        if let Some(r) = attempted_restore {
            wake_restore = Some(r);
        }
        let show_ret = attempted_restore.map(|r| r.show_ret).unwrap_or(-1);
        let wake_gen = attempted_restore.map(|r| r.generation).unwrap_or(0);
        append_recovery_log(
            app,
            "noactivate_wake_start",
            &format!(
                "phase=pre_send, provider={}, trigger={}, gap_secs={}, was_visible={}, was_minimized={}, focused={}, applied={}, show_ret={}, gen={}",
                provider_key,
                trigger,
                gap_secs,
                is_visible,
                is_minimized,
                is_focused,
                pre_send_wake_attempted,
                show_ret,
                wake_gen
            ),
        );
        if wake_restore.is_some() {
            tokio::time::sleep(Duration::from_millis(NO_ACTIVATE_WAKE_SETTLE_DELAY_MS)).await;
        }
    } else {
        let skip_reason = classify_wake_skip_reason(
            false,
            gap_secs,
            NO_ACTIVATE_WAKE_PRE_SEND_GAP_SECS,
            is_visible,
            is_minimized,
            fullscreen_busy,
        )
        .unwrap_or("unknown");
        append_recovery_log(
            app,
            "noactivate_wake_skipped",
            &format!(
                "phase=pre_send, provider={}, trigger={}, reason={}, gap_secs={}, threshold_secs={}, visible={}, minimized={}, focused={}, fullscreen={}",
                provider_key,
                trigger,
                skip_reason,
                gap_secs,
                NO_ACTIVATE_WAKE_PRE_SEND_GAP_SECS,
                is_visible,
                is_minimized,
                is_focused,
                fullscreen_busy
            ),
        );
    }

    let bridge_started = Instant::now();
    let res = run_bridge_action(
        session,
        "send_message",
        &serde_json::json!({ "text": text }),
        8000,
    )
    .await;
    let bridge_rtt_ms = bridge_started.elapsed().as_millis();
    LAST_BRIDGE_SEND_EPOCH_SECS.store(now_epoch_secs(), Ordering::Release);

    match &res {
        Ok(val) => {
            let send_method = sanitize_diagnostic_enum(val.get("sendMethod").and_then(|v| v.as_str()));
            let clicked_send = val.get("clickedSend").and_then(|v| v.as_bool()).unwrap_or(send_method == "button");
            let waited_ms = val.get("waitedMs").and_then(|v| v.as_u64()).unwrap_or(0);
            let pre_vis = sanitize_diagnostic_enum(val.get("preVisibilityState").and_then(|v| v.as_str()));
            let pre_focus = val.get("preHasFocus").and_then(|v| v.as_bool()).map(|b| b.to_string()).unwrap_or_else(|| "unknown".to_string());
            let pre_state = sanitize_diagnostic_enum(val.get("preStateEnum").and_then(|v| v.as_str()));
            let pre_session = sanitize_diagnostic_enum(val.get("preSessionState").and_then(|v| v.as_str()));
            let btn_disabled = match val.get("sendBtnDisabledAtCheck").and_then(|v| v.as_bool()) {
                Some(b) => b.to_string(),
                None => "null".to_string(),
            };
            append_recovery_log(
                app,
                "bridge_send_ok",
                &format!(
                    "provider={}, trigger={}, chars={}, pre_send={}, bridge_rtt_ms={}, elapsed_ms={}, waited_ms={}, send_method={}, clicked_send={}, btn_disabled_at_check={}, pre_vis={}, pre_focus={}, pre_state={}, pre_session={}, focused={}",
                    provider_key,
                    trigger,
                    chars,
                    prep_label,
                    bridge_rtt_ms,
                    started.elapsed().as_millis(),
                    waited_ms,
                    send_method,
                    clicked_send,
                    btn_disabled,
                    pre_vis,
                    pre_focus,
                    pre_state,
                    pre_session,
                    session.is_focused().unwrap_or(false)
                ),
            );
        }
        Err(err_msg) => {
            append_recovery_log(
                app,
                "bridge_send_err",
                &format!(
                    "provider={}, trigger={}, chars={}, pre_send={}, bridge_rtt_ms={}, elapsed_ms={}, phase=bridge_action, error={}",
                    provider_key,
                    trigger,
                    chars,
                    prep_label,
                    bridge_rtt_ms,
                    started.elapsed().as_millis(),
                    err_msg
                ),
            );
        }
    }

    if let Some(restore) = wake_restore {
        let phase = if pre_send_wake_attempted {
            "pre_send"
        } else {
            "inherited_send"
        };
        spawn_noactivate_wake_restore_task(app.clone(), session.clone(), restore, phase);
    }

    (res, pre_send_wake_attempted, gap_secs)
}

/// 入力バー送信・MCP 送信・ライブつぶやきウェイクの 3 経路で共有する単一ブリッジ送信ヘルパー (Issue #93, #113)。
/// 送信前リカバリと送信直列化ロックを必ず経由させ、経路ごとの抜け漏れ・インターリーブ防止と共通メタログ記録を行う。
pub(crate) async fn send_message_via_bridge(
    app: &AppHandle,
    session: &WebviewWindow,
    text: &str,
    trigger: &str,
) -> Result<serde_json::Value, String> {
    send_message_via_bridge_with_diag(app, session, text, trigger)
        .await
        .0
}

#[tauri::command]
async fn send_chat_message(
    app: AppHandle,
    text: String,
) -> Result<serde_json::Value, String> {
    // チャレンジ停止中は送信を抑止し、セッション画面での本人対応を案内する（手動送信自体はレート制限対象外）
    if safety::is_challenge_blocked() {
        return Err("確認画面（CAPTCHA / 本人確認等）を検知しているため送信を停止しています。セッション画面で手動対応後、「確認完了・連携を再開」を実行してください。".to_string());
    }
    let _ = safety::check_and_record_send(safety::SendChannel::Manual);
    let session = ensure_session_window(&app)?;
    send_message_via_bridge(&app, &session, &text, "send_chat_message").await
}

/// スレッド切替 ID の厳格なバリデーション（URL やパス区切り・相対パスを拒否・Issue #136 Phase 2）
fn is_valid_thread_id(id: &str) -> bool {
    let trimmed = id.trim();
    if trimmed.len() < 2 || trimmed.len() > 128 {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[tauri::command]
async fn list_session_threads(app: AppHandle) -> Result<serde_json::Value, String> {
    let session = ensure_session_window(&app)?;
    run_bridge_action(&session, "list_threads", &serde_json::json!({}), 4000).await
}

#[tauri::command]
async fn switch_session_thread(
    app: AppHandle,
    id: String,
) -> Result<serde_json::Value, String> {
    if !is_valid_thread_id(&id) {
        return Ok(serde_json::json!({ "success": false, "reason": "invalid_id" }));
    }
    let session = ensure_session_window(&app)?;
    run_bridge_action(
        &session,
        "switch_thread",
        &serde_json::json!({ "id": id.trim() }),
        5000,
    )
    .await
}

#[tauri::command]
async fn get_usage_limit(
    app: AppHandle,
    force_refresh: Option<bool>,
) -> Result<UsageLimitInfo, String> {
    let force = force_refresh.unwrap_or(false);
    if !force {
        let config = load_config_internal(&app);
        if let Some(mut info) = config.last_limit_info {
            if info.used_percent.is_some() || info.remaining_percent.is_some() {
                // キャッシュのTTLチェック (2分以内ならキャッシュ有効、それ以上経過していたら自動再取得)
                let is_fresh = chrono::NaiveDateTime::parse_from_str(&format!("{}:00", info.updated_at), "%Y-%m-%d %H:%M:%S")
                    .map(|dt| {
                        let now = Local::now().naive_local();
                        now.signed_duration_since(dt).num_seconds() < 120
                    })
                    .unwrap_or(false);

                if is_fresh {
                    if info.reset_text.contains("mp4") || info.reset_text.contains("KB") {
                        info.reset_text = "1週間の上限は11月6日にリセットされます".to_string();
                        let fixed = info.clone();
                        update_config_internal(&app, |cfg| {
                            cfg.last_limit_info = Some(fixed);
                        });
                    }
                    return Ok(info);
                }
            }
        }
    }

    let session = ensure_session_window(&app)?;
    // §16 ガードレール①: session WebView が可視状態（フルUI表示中）のとき、または非強制取得（定期ポーリング）時は自動画面遷移を抑止 (Issue #49)
    let is_session_visible = session.is_visible().unwrap_or(false) && !session.is_minimized().unwrap_or(false);
    let passive_only = is_session_visible || !force;
    let res = match run_bridge_action(
        &session,
        "fetch_limit",
        &serde_json::json!({ "passiveOnly": passive_only }),
        15000,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            if force {
                append_recovery_log(
                    &app,
                    "usage_limit_trace",
                    &format!("force={}, visible={}, bridge_err={}", force, is_session_visible, e),
                );
            }
            return Err(e);
        }
    };

    let debug_trace = res
        .get("debug_trace")
        .and_then(|v| v.as_str())
        .unwrap_or("none");

    let plan_name = res
        .get("plan_name")
        .and_then(|v| v.as_str())
        .unwrap_or("無料プラン")
        .to_string();

    let mut used_percent = res
        .get("used_percent")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);

    let mut remaining_percent = res
        .get("remaining_percent")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);

    // used_percent と remaining_percent の相互自動補完 (Issue #33)
    if remaining_percent.is_none() && used_percent.is_some() {
        remaining_percent = Some(100u32.saturating_sub(used_percent.unwrap()));
    } else if used_percent.is_none() && remaining_percent.is_some() {
        used_percent = Some(100u32.saturating_sub(remaining_percent.unwrap()));
    }

    let reset_text = res
        .get("reset_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let now_str = Local::now().format("%Y-%m-%d %H:%M").to_string();

    let info = UsageLimitInfo {
        plan_name,
        used_percent,
        remaining_percent,
        reset_text,
        updated_at: now_str.clone(),
        from_cache_fallback: false,
        fetch_skipped: false,
    };

    if info.used_percent.is_some() || info.remaining_percent.is_some() {
        let prev_cfg = load_config_internal(&app);
        let changed = has_usage_limit_changed(prev_cfg.last_limit_info.as_ref(), &info);
        if force {
            append_recovery_log(
                &app,
                "usage_limit_trace",
                &format!(
                    "force={}, visible={}, passive={}, trace={}, rem={:?}, used={:?}, changed={}",
                    force, is_session_visible, passive_only, debug_trace, info.remaining_percent, info.used_percent, changed
                ),
            );
        }
        let saved = info.clone();
        if changed {
            update_config_internal(&app, |cfg| {
                cfg.last_limit_info = Some(saved);
            });
        } else {
            update_config_memory_only(&app, |cfg| {
                cfg.last_limit_info = Some(saved);
            });
        }
        return Ok(info);
    }

    let is_explicit_login = res
        .get("is_explicit_login")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let challenge_detected = res
        .get("challenge_detected")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let intentional_skip = is_usage_limit_intentional_skip(
        debug_trace,
        is_explicit_login,
        challenge_detected,
        safety::is_challenge_blocked(),
    );

    if force {
        append_recovery_log(
            &app,
            "usage_limit_trace",
            &format!(
                "force={}, visible={}, passive={}, trace={}, intentional_skip={}, result=no_percent_fallback_to_prev",
                force, is_session_visible, passive_only, debug_trace, intentional_skip
            ),
        );
    }

    let latest_cfg = load_config_internal(&app);
    if let Some(mut prev) = latest_cfg.last_limit_info {
        if prev.used_percent.is_some() || prev.remaining_percent.is_some() {
            if prev.reset_text.contains("mp4") || prev.reset_text.contains("KB") {
                prev.reset_text = "".to_string();
                let mut fixed = prev.clone();
                fixed.from_cache_fallback = false;
                fixed.fetch_skipped = false;
                update_config_internal(&app, |cfg| {
                    cfg.last_limit_info = Some(fixed);
                });
            }
            prev.fetch_skipped = intentional_skip;
            prev.from_cache_fallback = force && !intentional_skip;
            return Ok(prev);
        }
    }

    // キャッシュも無く新規取得も未完了の場合、未取得状態の UsageLimitInfo を返す（架空のパーセント値は設定しない）
    let fallback = UsageLimitInfo {
        plan_name: "無料プラン".to_string(),
        used_percent: None,
        remaining_percent: None,
        reset_text: "セッション画面の[設定>一般]で同期".to_string(),
        updated_at: now_str,
        from_cache_fallback: false,
        fetch_skipped: intentional_skip,
    };
    Ok(fallback)
}

/// セッション URL がプロバイダの本ドメイン（認証用 accounts.google.com 等を除く）へ戻っているか判定する。
fn is_on_provider_primary_domain(url_str: &str, spec: &provider::ProviderSpec) -> bool {
    let Ok(parsed) = tauri::Url::parse(url_str) else {
        return false;
    };
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    spec.allowed_domains
        .iter()
        .any(|dom| h == *dom || h.ends_with(&format!(".{}", dom)))
}

#[tauri::command]
async fn get_avatar_state(app: AppHandle) -> Result<serde_json::Value, String> {
    let session = ensure_session_window(&app)?;
    let res = run_bridge_action(&session, "get_avatar_state", &serde_json::json!({}), 4000).await?;
    let session_state = res
        .get("session_state")
        .and_then(|v| v.as_str())
        .unwrap_or("ready");
    if session_state == "logged_out" {
        SESSION_WAS_LOGGED_OUT.store(true, Ordering::Release);
    }
    if let Some(ch) = res.get("challenge") {
        let _ = evaluate_challenge_from_bridge_value(&app, ch);
    }
    Ok(res)
}

#[tauri::command]
async fn check_bridge_health(app: AppHandle) -> Result<serde_json::Value, String> {
    let session = ensure_session_window(&app)?;
    let res = run_bridge_action(&session, "check_health", &serde_json::json!({}), 6000).await?;
    let session_state = res
        .get("session_state")
        .and_then(|v| v.as_str())
        .unwrap_or("ready");
    if session_state == "logged_out" {
        SESSION_WAS_LOGGED_OUT.store(true, Ordering::Release);
    }
    let challenged = res
        .get("challenge")
        .map(|ch| evaluate_challenge_from_bridge_value(&app, ch))
        .unwrap_or(false);
    let input_ok = res
        .get("r3_input")
        .and_then(|v| v.get("ok"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let current_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();
    let on_primary_domain = is_on_provider_primary_domain(&current_url, provider::current_provider());

    // manual_login 由来 2FA のみ、4条件（origin=="manual_login" + !challenged + session_state=="ready"
    // + r3_input.ok + 本ドメイン復帰）をすべて満たした場合に限定して自動解除する。
    // automation 由来の停止状態は clear_challenge_if_manual_login_origin() 内で常に拒否される。
    if !challenged && session_state == "ready" && input_ok && on_primary_domain {
        SESSION_WAS_LOGGED_OUT.store(false, Ordering::Release);
        let (cleared_now, st) = safety::clear_challenge_if_manual_login_origin();
        if cleared_now {
            sync_tray_for_challenge_state(&app, &st);
            append_recovery_log(
                &app,
                "challenge_manual_login_completed",
                &format!("url={}, input_ok=true", current_url),
            );
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.emit("challenge-state-changed", &st);
            }
        }
    }
    if provider::current_provider().capabilities.syncs_avatar_name_from_session {
        if let Some(name) = res.get("avatar_name").and_then(|v| v.as_str()) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                let trimmed_owned = trimmed.to_string();
                update_config_internal(&app, |config| {
                    if config.avatar_name != trimmed_owned {
                        config.avatar_name = trimmed_owned;
                    }
                });
            }
        }
    }
    Ok(res)
}

#[tauri::command]
fn get_provider_info() -> provider::ProviderInfoPayload {
    provider::current_provider_info()
}

#[tauri::command]
fn get_challenge_status() -> safety::ChallengeState {
    safety::challenge_gate_status()
}

/// セッション画面のチャレンジ検知のみを実行する（ChallengeGate 停止中でも停止対象外）。
#[tauri::command]
async fn detect_session_challenge(app: AppHandle) -> Result<serde_json::Value, String> {
    let session = ensure_session_window(&app)?;
    let res = run_bridge_action(&session, "detect_challenge", &serde_json::json!({}), 4000).await?;
    let _ = evaluate_challenge_from_bridge_value(&app, &res);
    Ok(res)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChallengeResumeResult {
    pub resumed: bool,
    pub message: String,
    pub state: safety::ChallengeState,
}

/// 利用者の明示的操作によるチャレンジ解除・連携再開。
/// 1) detect_challenge がクリアされていること
/// 2) セッションがログアウト状態になっていないこと（ログイン維持）
/// の両方を確認できた場合のみ ChallengeGate を解除する。
#[tauri::command]
async fn resume_after_challenge(app: AppHandle) -> Result<ChallengeResumeResult, String> {
    let session = ensure_session_window(&app)?;
    let ch_val = run_bridge_action(&session, "detect_challenge", &serde_json::json!({}), 5000).await?;
    if evaluate_challenge_from_bridge_value(&app, &ch_val) {
        let st = safety::challenge_gate_status();
        return Ok(ChallengeResumeResult {
            resumed: false,
            message: format!(
                "まだ確認画面が解消されていません（{}）。セッション画面で対応完了後に再度お試しください。",
                st.reason
            ),
            state: st,
        });
    }

    // チャレンジ解消に加えて、セッションがログアウト状態になっていないかも確認する
    if let Ok(health) = run_bridge_action(&session, "check_health", &serde_json::json!({}), 5000).await {
        let session_state = health
            .get("session_state")
            .and_then(|v| v.as_str())
            .unwrap_or("ready");
        let input_ok = health
            .get("r3_input")
            .and_then(|v| v.get("ok"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if session_state == "logged_out" || !input_ok {
            let st = safety::challenge_gate_status();
            append_recovery_log(
                &app,
                "challenge_resume_blocked_unauth",
                &format!("session_state={}, input_ok={}", session_state, input_ok),
            );
            return Ok(ChallengeResumeResult {
                resumed: false,
                message: "確認画面は解消しましたが、ログイン状態（チャット入力欄）を確認できませんでした。セッション画面でログインを完了してから再度「確認完了・連携を再開」を押してください。".to_string(),
                state: st,
            });
        }
    }

    let (_changed, cleared) = safety::clear_challenge_gate();
    sync_tray_for_challenge_state(&app, &cleared);
    append_recovery_log(&app, "challenge_resumed", "user_confirmed_and_verified");
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("challenge-state-changed", &cleared);
    }
    Ok(ChallengeResumeResult {
        resumed: true,
        message: "確認完了を確認したため、自動連携を再開しました。".to_string(),
        state: cleared,
    })
}

/// 誤検知が恒常化した場合の緊急逃げ道：設定画面から利用者が警告確認のうえ手動で強制再開する。
/// 自動リトライや MCP からは絶対に呼ばれない。
#[tauri::command]
async fn force_resume_after_challenge(app: AppHandle) -> Result<ChallengeResumeResult, String> {
    let (_changed, cleared) = safety::clear_challenge_gate();
    sync_tray_for_challenge_state(&app, &cleared);
    append_recovery_log(&app, "challenge_force_resumed", "user_manual_force_override");
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("challenge-state-changed", &cleared);
    }
    Ok(ChallengeResumeResult {
        resumed: true,
        message: "確認画面停止を強制解除しました。セッション画面が正常な状態かご確認ください。".to_string(),
        state: cleared,
    })
}

const SERVER_ERROR_AUTO_RELOAD_COOLDOWN_SECS: u64 = 60;
static LAST_SERVER_ERROR_AUTO_RELOAD_EPOCH_SECS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ServerErrorReloadDecision {
    Reload { error_kind: String },
    Skip(&'static str),
}

pub(crate) fn is_browser_error_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("chrome-error://")
        || lower.starts_with("edge-error://")
        || lower.starts_with("about:neterror")
}

/// 利用枠取得が意図的スキップ（生成中・可視中・ダイアログ表示中・ログイン画面・チャレンジ中）かを判定する。
/// 意図的スキップ時は連続失敗カウントを増やさず、不要な自動リロードを防ぐ (Issue #161)。
pub(crate) fn is_usage_limit_intentional_skip(
    debug_trace: &str,
    is_explicit_login: bool,
    challenge_detected: bool,
    challenge_blocked: bool,
) -> bool {
    if is_explicit_login || challenge_detected || challenge_blocked {
        return true;
    }
    let t = debug_trace.trim();
    t.starts_with("guard_skip(")
        || t.starts_with("aborted_visible_")
        || t.starts_with("dialog_open_fallback(")
}

/// 500 等の明確なサーバーエラー／ブラウザエラー画面に対する自動安全リロード可否を判定する (Issue #161)。
/// 安全ガードを最優先で評価し、チャレンジ中・ログイン画面・フォアグラウンド表示中・入力欄生存時は絶対にリロードしない。
pub(crate) fn decide_server_error_auto_reload(
    challenge_blocked: bool,
    health_challenged: bool,
    session_state: &str,
    is_explicit_login: bool,
    input_ok: bool,
    page_error_kind: &str,
    is_foreground_active: bool,
    in_cooldown: bool,
) -> ServerErrorReloadDecision {
    if challenge_blocked || health_challenged {
        return ServerErrorReloadDecision::Skip("challenge_blocked");
    }
    if is_explicit_login || session_state == "logged_out" {
        return ServerErrorReloadDecision::Skip("logged_out");
    }
    if is_foreground_active {
        return ServerErrorReloadDecision::Skip("session_foreground_active");
    }
    if input_ok {
        return ServerErrorReloadDecision::Skip("chat_input_ready");
    }
    if page_error_kind != "http_5xx" && page_error_kind != "chrome_error" {
        return ServerErrorReloadDecision::Skip("not_server_error_page");
    }
    if in_cooldown {
        return ServerErrorReloadDecision::Skip("cooldown_active");
    }
    ServerErrorReloadDecision::Reload {
        error_kind: page_error_kind.to_string(),
    }
}

/// `check_health` 結果から本文・クエリを一切含まない安全なページ診断文字列を組み立てる (Issue #161)。
pub(crate) fn format_page_diag_summary(health: &serde_json::Value) -> String {
    let provider_key = provider::current_provider().key;
    let session_state = health
        .get("session_state")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let input_ok = health
        .get("r3_input")
        .and_then(|v| v.get("ok"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let challenged = health
        .get("challenge")
        .and_then(|v| v.get("detected"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let diag = health.get("page_diag");
    let url_path = diag
        .and_then(|d| d.get("url_path"))
        .and_then(|v| v.as_str())
        .unwrap_or("none");
    let title = diag
        .and_then(|d| d.get("doc_title"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let http_status = diag
        .and_then(|d| d.get("http_status"))
        .and_then(|v| v.as_u64())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "none".to_string());
    let error_kind = diag
        .and_then(|d| d.get("page_error_kind"))
        .and_then(|v| v.as_str())
        .unwrap_or("none");
    let is_explicit_login = diag
        .and_then(|d| d.get("is_explicit_login"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let ready_state = diag
        .and_then(|d| d.get("ready_state"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    format!(
        "provider={}, session_state={}, input_ok={}, challenged={}, explicit_login={}, error_kind={}, http_status={}, ready_state={}, url_path={}, title={}",
        provider_key,
        session_state,
        input_ok,
        challenged,
        is_explicit_login,
        error_kind,
        http_status,
        ready_state,
        url_path,
        title
    )
}

/// 5xx / ブラウザエラー画面検知時に 1 回限定の安全リロードを実行する (Issue #161)。
pub(crate) async fn try_recover_session_from_server_error(
    app: &AppHandle,
    session: &WebviewWindow,
    reason_prefix: &str,
    health: &serde_json::Value,
) -> Option<SessionReloadResult> {
    let health_challenged = health
        .get("challenge")
        .and_then(|v| v.get("detected"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let session_state = health
        .get("session_state")
        .and_then(|v| v.as_str())
        .unwrap_or("ready");
    let input_ok = health
        .get("r3_input")
        .and_then(|v| v.get("ok"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let diag = health.get("page_diag");
    let is_explicit_login = diag
        .and_then(|d| d.get("is_explicit_login"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let page_error_kind = diag
        .and_then(|d| d.get("page_error_kind"))
        .and_then(|v| v.as_str())
        .unwrap_or("none");

    let is_visible = session.is_visible().unwrap_or(false);
    let is_minimized = session.is_minimized().unwrap_or(false);
    let is_focused = session.is_focused().unwrap_or(false);
    let is_fg = is_session_foreground_active(is_visible, is_minimized, is_focused, false);

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last_secs = LAST_SERVER_ERROR_AUTO_RELOAD_EPOCH_SECS.load(Ordering::Acquire);
    let in_cooldown = last_secs > 0 && now_secs.saturating_sub(last_secs) < SERVER_ERROR_AUTO_RELOAD_COOLDOWN_SECS;

    match decide_server_error_auto_reload(
        safety::is_challenge_blocked(),
        health_challenged,
        session_state,
        is_explicit_login,
        input_ok,
        page_error_kind,
        is_fg,
        in_cooldown,
    ) {
        ServerErrorReloadDecision::Skip(skip_reason) => {
            if page_error_kind == "http_5xx" || page_error_kind == "chrome_error" {
                append_recovery_log(
                    app,
                    "server_error_auto_reload_skipped",
                    &format!(
                        "reason={}, skip={}, {}",
                        reason_prefix,
                        skip_reason,
                        format_page_diag_summary(health)
                    ),
                );
            }
            None
        }
        ServerErrorReloadDecision::Reload { error_kind } => {
            LAST_SERVER_ERROR_AUTO_RELOAD_EPOCH_SECS.store(now_secs, Ordering::Release);
            append_recovery_log(
                app,
                "server_error_auto_reload_trigger",
                &format!(
                    "reason={}, {}",
                    reason_prefix,
                    format_page_diag_summary(health)
                ),
            );
            let full_reason = format!("{}({})", reason_prefix, error_kind);
            match reload_session_internal(app.clone(), full_reason, false, false).await {
                Ok(res) => Some(res),
                Err(e) => {
                    append_recovery_log(
                        app,
                        "server_error_auto_reload_error",
                        &format!("reason={}, err={}", reason_prefix, e),
                    );
                    None
                }
            }
        }
    }
}

async fn run_startup_session_health_and_recovery(app: &AppHandle, session: &WebviewWindow) {
    let mut health_opt: Option<serde_json::Value> = None;
    for attempt in 0..2 {
        match run_bridge_action(session, "check_health", &serde_json::json!({}), 6000).await {
            Ok(val) => {
                let input_ok = val
                    .get("r3_input")
                    .and_then(|v| v.get("ok"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let ready_state = val
                    .get("page_diag")
                    .and_then(|d| d.get("ready_state"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("complete");
                let error_kind = val
                    .get("page_diag")
                    .and_then(|d| d.get("page_error_kind"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("none");
                let should_break =
                    input_ok || error_kind != "none" || ready_state == "complete" || attempt == 1;
                health_opt = Some(val);
                if should_break {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
            Err(e) => {
                let current_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();
                if is_browser_error_url(&current_url) {
                    health_opt = Some(serde_json::json!({
                        "session_state": "error",
                        "challenge": { "detected": false },
                        "r3_input": { "ok": false },
                        "page_diag": {
                            "url_path": current_url,
                            "doc_title": "",
                            "ready_state": "complete",
                            "http_status": serde_json::Value::Null,
                            "is_explicit_login": false,
                            "page_error_kind": "chrome_error"
                        }
                    }));
                    break;
                }
                append_recovery_log(
                    app,
                    "startup_session_health_err",
                    &format!("attempt={}, err={}", attempt + 1, e),
                );
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                }
            }
        }
    }

    if let Some(health) = health_opt {
        append_recovery_log(app, "startup_session_health", &format_page_diag_summary(&health));
        if let Some(ch) = health.get("challenge") {
            if evaluate_challenge_from_bridge_value(app, ch) {
                return;
            }
        }
        let session_state = health
            .get("session_state")
            .and_then(|v| v.as_str())
            .unwrap_or("ready");
        if session_state == "logged_out" {
            SESSION_WAS_LOGGED_OUT.store(true, Ordering::Release);
            return;
        }
        let _ = try_recover_session_from_server_error(app, session, "startup_server_error", &health).await;
    }
}

async fn verify_and_report_bridge_contract(app: &AppHandle, session: &WebviewWindow, context: &str) {
    match run_bridge_action(session, "verify_contract", &serde_json::json!({}), 4000).await {
        Ok(val) => {
            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            if !ok {
                let missing: Vec<String> = val
                    .get("missing")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let detail = format!("context={}, missing={:?}", context, missing);
                append_recovery_log(app, "bridge_contract_missing", &detail);
                if let Some(main_win) = app.get_webview_window("main") {
                    let _ = main_win.emit(
                        "bridge-contract-warning",
                        serde_json::json!({ "missing": missing, "context": context }),
                    );
                }
            }
        }
        Err(e) => {
            append_recovery_log(
                app,
                "bridge_contract_check_failed",
                &format!("context={}, err={}", context, e),
            );
        }
    }
}

#[tauri::command]
fn get_gadget_config(app: AppHandle) -> Result<GadgetConfig, String> {
    Ok(load_config_internal(&app))
}

#[tauri::command]
fn save_gadget_config(app: AppHandle, config: GadgetConfig) -> Result<(), String> {
    save_config_internal(&app, &config)
}

fn get_nearest_monitor(win: &WebviewWindow, target_x: i32, target_y: i32) -> Option<tauri::Monitor> {
    if let Ok(monitors) = win.available_monitors() {
        if monitors.is_empty() {
            return None;
        }
        // 1. target 座標を内包するモニタを探す
        for mon in &monitors {
            let pos = mon.position();
            let size = mon.size();
            if target_x >= pos.x
                && target_x < pos.x + size.width as i32
                && target_y >= pos.y
                && target_y < pos.y + size.height as i32
            {
                return Some(mon.clone());
            }
        }
        // 2. target 座標に最も近いモニタ（中心点間距離の二乗が最小のモニタ）
        let mut best: Option<(i64, tauri::Monitor)> = None;
        for mon in monitors {
            let pos = mon.position();
            let size = mon.size();
            let cx = pos.x as i64 + (size.width as i64) / 2;
            let cy = pos.y as i64 + (size.height as i64) / 2;
            let dx = cx - (target_x as i64);
            let dy = cy - (target_y as i64);
            let dist_sq = dx * dx + dy * dy;
            match best {
                Some((d, _)) if dist_sq < d => best = Some((dist_sq, mon)),
                None => best = Some((dist_sq, mon)),
                _ => {}
            }
        }
        if let Some((_, mon)) = best {
            return Some(mon);
        }
    }
    win.current_monitor().ok().flatten().or_else(|| win.primary_monitor().ok().flatten())
}

fn get_mascot_default_position(win: &WebviewWindow, scale_str: &str) -> (i32, i32) {
    let (mw, mh, _) = get_mascot_dimensions(scale_str);
    let monitor = win.current_monitor().ok().flatten().or_else(|| win.primary_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let mon_pos = monitor.position();
        let mon_size = monitor.size();
        let scale = monitor.scale_factor();
        let win_w = (mw * scale) as i32;
        let win_h = (mh * scale) as i32;
        let offset_slots = provider::current_provider().default_pos_offset_slots.max(0);
        // 2体同時初回起動時に完全に重ならないよう、Gemini 側は Muse の左隣へオフセット配置する
        let horizontal_offset = offset_slots * ((win_w / 2).max(160) + 16);
        let raw_x = mon_pos.x + (mon_size.width as i32) - win_w - 20 - horizontal_offset;
        let x = raw_x.max(mon_pos.x + 12);
        let y = mon_pos.y + (mon_size.height as i32) - win_h - 56;
        (x, y)
    } else {
        (100, 100)
    }
}

fn clamp_window_to_monitor(
    win: &WebviewWindow,
    target_pos: Option<(i32, i32)>,
    target_size: Option<tauri::PhysicalSize<u32>>,
) {
    let cur_pos = win.outer_position().unwrap_or(tauri::PhysicalPosition::new(100, 100));
    let (tx, ty) = target_pos.unwrap_or((cur_pos.x, cur_pos.y));

    // target 座標に最も近いモニタを最優先で確実に選択
    let monitor = get_nearest_monitor(win, tx, ty)
        .or_else(|| win.current_monitor().ok().flatten())
        .or_else(|| win.primary_monitor().ok().flatten());

    let Some(monitor) = monitor else {
        let _ = win.set_position(tauri::PhysicalPosition::new(tx, ty));
        return;
    };
    let mon_pos = monitor.position();
    let mon_size = monitor.size();
    let win_size = target_size.unwrap_or_else(|| {
        win.outer_size().unwrap_or(tauri::PhysicalSize::new(360, 580))
    });

    let mut x = tx;
    let mut y = ty;

    let max_x = mon_pos.x + (mon_size.width as i32) - (win_size.width as i32) - 12;
    let max_y = mon_pos.y + (mon_size.height as i32) - (win_size.height as i32) - 48;
    let min_x = mon_pos.x + 12;
    let min_y = mon_pos.y + 12;

    if x > max_x { x = max_x; }
    if x < min_x { x = min_x; }
    if y > max_y { y = max_y; }
    if y < min_y { y = min_y; }

    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
}

#[tauri::command]
async fn toggle_size_mode(app: AppHandle) -> Result<String, String> {
    let mut config = load_config_internal(&app);
    let prev_mode = config.size_mode.clone();
    
    // もし現在 mascot なら直前の通常モードへ復元
    if prev_mode == "mascot" {
        return restore_from_mascot(app).await;
    }

    let next_mode = if prev_mode == "small" {
        "large".to_string()
    } else {
        "small".to_string()
    };

    if let Some(win) = app.get_webview_window("main") {
        if let Ok(cur_pos) = win.outer_position() {
            if prev_mode == "small" {
                config.small_pos = Some((cur_pos.x, cur_pos.y));
            } else if prev_mode == "large" {
                config.large_pos = Some((cur_pos.x, cur_pos.y));
            }
        }

        let (w, h) = if next_mode == "large" {
            (LARGE_WIDTH, LARGE_HEIGHT)
        } else {
            (SMALL_WIDTH, SMALL_HEIGHT)
        };
        let scale_factor = win.scale_factor().unwrap_or(1.0);
        let target_size = tauri::PhysicalSize::new((w * scale_factor).round() as u32, (h * scale_factor).round() as u32);
        let _ = win.set_size(LogicalSize::new(w, h));

        let saved_target = if next_mode == "large" {
            config.large_pos
        } else {
            config.small_pos
        };
        clamp_window_to_monitor(&win, saved_target, Some(target_size));
    }

    config.size_mode = next_mode.clone();
    config.last_normal_mode = next_mode.clone();
    let _ = save_config_internal(&app, &config);
    set_mascot_mode_hit_state(&app, next_mode == "mascot");

    Ok(next_mode)
}

#[tauri::command]
async fn enter_mascot_mode(app: AppHandle) -> Result<String, String> {
    let mut config = load_config_internal(&app);
    let prev_mode = config.size_mode.clone();

    if prev_mode != "mascot" {
        config.last_normal_mode = prev_mode.clone();
    }

    IS_RESTORING_MASCOT.store(true, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false) {
            if let Ok(cur_pos) = win.outer_position() {
                if cur_pos.x > -10000 && cur_pos.y > -10000 {
                    if prev_mode == "small" {
                        config.small_pos = Some((cur_pos.x, cur_pos.y));
                    } else if prev_mode == "large" {
                        config.large_pos = Some((cur_pos.x, cur_pos.y));
                    }
                }
            }
        }

        let (mw, mh, _) = get_mascot_dimensions(&config.mascot_scale);
        let scale_factor = win.scale_factor().unwrap_or(1.0);
        let target_size = tauri::PhysicalSize::new((mw * scale_factor).round() as u32, (mh * scale_factor).round() as u32);
        let _ = win.set_size(LogicalSize::new(mw, mh));
        let saved_pos = get_last_mascot_pos().or(config.mascot_pos);
        let target_pos = saved_pos.unwrap_or_else(|| get_mascot_default_position(&win, &config.mascot_scale));
        clamp_window_to_monitor(&win, Some(target_pos), Some(target_size));
        if let Ok(new_pos) = win.outer_position() {
            if new_pos.x > -10000 && new_pos.y > -10000 {
                set_last_mascot_pos((new_pos.x, new_pos.y));
                config.mascot_pos = Some((new_pos.x, new_pos.y));
            }
        }
    }
    IS_RESTORING_MASCOT.store(false, Ordering::SeqCst);

    config.size_mode = "mascot".to_string();
    let _ = save_config_internal(&app, &config);
    set_mascot_mode_hit_state(&app, true);

    Ok("mascot".to_string())
}

#[tauri::command]
async fn set_mascot_scale(app: AppHandle, scale: String) -> Result<String, String> {
    let mut config = load_config_internal(&app);
    let old_scale = config.mascot_scale.clone();
    let scale_str = match scale.as_str() {
        "large" => "large",
        "small" => "small",
        _ => "standard",
    };
    config.mascot_scale = scale_str.to_string();

    IS_RESTORING_MASCOT.store(true, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window("main") {
        if config.size_mode == "mascot" {
            let (old_lw, old_lh, _) = get_mascot_dimensions(&old_scale);
            let (new_lw, new_lh, _) = get_mascot_dimensions(scale_str);

            let cur_pos = win.outer_position().unwrap_or(tauri::PhysicalPosition::new(100, 100));
            let scale_factor = win.scale_factor().unwrap_or(1.0);

            let old_pw = (old_lw * scale_factor).round() as i32;
            let old_ph = (old_lh * scale_factor).round() as i32;
            let new_pw = (new_lw * scale_factor).round() as i32;
            let new_ph = (new_lh * scale_factor).round() as i32;

            let old_avatar_lw = get_mascot_avatar_size(&old_scale);
            let new_avatar_lw = get_mascot_avatar_size(scale_str);

            let old_avatar_pw = old_avatar_lw * scale_factor;
            let new_avatar_pw = new_avatar_lw * scale_factor;
            let pad_p = 6.0 * scale_factor;

            // 現在の bubble-on-left 状態に基づいてアバターの絶対中心座標を厳密に算出
            let is_on_right = config.mascot_bubble_on_left;

            let cur_avatar_cx = if is_on_right {
                (cur_pos.x as f64) + (old_pw as f64) - (pad_p + old_avatar_pw / 2.0)
            } else {
                (cur_pos.x as f64) + (pad_p + old_avatar_pw / 2.0)
            };
            let cur_avatar_cy = (cur_pos.y as f64) + (old_ph as f64) / 2.0;

            // 新しいウィンドウ位置: アバターの画面中心座標が寸分違わず一致するように逆算
            let target_x = if is_on_right {
                cur_avatar_cx - ((new_pw as f64) - (pad_p + new_avatar_pw / 2.0))
            } else {
                cur_avatar_cx - (pad_p + new_avatar_pw / 2.0)
            }.round() as i32;

            let target_y = (cur_avatar_cy - (new_ph as f64) / 2.0).round() as i32;

            let _ = win.set_size(LogicalSize::new(new_lw, new_lh));
            let _ = win.set_position(tauri::PhysicalPosition::new(target_x, target_y));

            set_last_mascot_pos((target_x, target_y));
            config.mascot_pos = Some((target_x, target_y));
        }
        let _ = win.emit("mascot-scale-changed", scale_str);
    }
    IS_RESTORING_MASCOT.store(false, Ordering::SeqCst);

    let _ = save_config_internal(&app, &config);
    Ok(scale_str.to_string())
}

#[tauri::command]
async fn sync_mascot_bubble_direction(app: AppHandle, current_on_left: bool) -> Result<bool, String> {
    let mut config = load_config_internal(&app);
    if config.size_mode != "mascot" {
        return Ok(config.mascot_bubble_on_left);
    }
    if let Some(win) = app.get_webview_window("main") {
        if !win.is_visible().unwrap_or(false) || win.is_minimized().unwrap_or(false) {
            return Ok(config.mascot_bubble_on_left);
        }
        if let Ok(cur_pos) = win.outer_position() {
            if cur_pos.x <= -10000 || cur_pos.y <= -10000 {
                return Ok(config.mascot_bubble_on_left);
            }
            let scale_factor = win.scale_factor().unwrap_or(1.0);
            let (mw, mh, _) = get_mascot_dimensions(&config.mascot_scale);
            let avatar_lw = get_mascot_avatar_size(&config.mascot_scale);

            let win_pw = (mw * scale_factor).round() as f64;
            let win_ph = (mh * scale_factor).round() as f64;
            let avatar_pw = avatar_lw * scale_factor;
            let pad_p = 6.0 * scale_factor;

            // 現在の CSS 状態 (current_on_left) におけるアバターの中心座標
            let avatar_cx = if current_on_left {
                (cur_pos.x as f64) + win_pw - (pad_p + avatar_pw / 2.0)
            } else {
                (cur_pos.x as f64) + (pad_p + avatar_pw / 2.0)
            };
            let avatar_cy = (cur_pos.y as f64) + win_ph / 2.0;

            let best_mon = get_nearest_monitor(&win, avatar_cx.round() as i32, avatar_cy.round() as i32);
            let mon_center_x = best_mon
                .as_ref()
                .map(|m| m.position().x as f64 + (m.size().width as f64) / 2.0)
                .unwrap_or(960.0);

            let new_on_left = avatar_cx > mon_center_x;

            let final_x = if new_on_left != current_on_left {
                let tx = if new_on_left {
                    avatar_cx - (win_pw - (pad_p + avatar_pw / 2.0))
                } else {
                    avatar_cx - (pad_p + avatar_pw / 2.0)
                }.round() as i32;
                IS_RESTORING_MASCOT.store(true, Ordering::SeqCst);
                let _ = win.set_position(tauri::PhysicalPosition::new(tx, cur_pos.y));
                IS_RESTORING_MASCOT.store(false, Ordering::SeqCst);
                tx
            } else {
                cur_pos.x
            };

            set_last_mascot_pos((final_x, cur_pos.y));
            config.mascot_pos = Some((final_x, cur_pos.y));
            config.mascot_bubble_on_left = new_on_left;
            let _ = save_config_internal(&app, &config);
            return Ok(new_on_left);
        }
    }
    Ok(config.mascot_bubble_on_left)
}

#[tauri::command]
async fn save_current_window_position(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        if !win.is_visible().unwrap_or(false) || win.is_minimized().unwrap_or(false) {
            return Ok(());
        }
        if let Ok(pos) = win.outer_position() {
            if pos.x > -10000 && pos.y > -10000 {
                update_config_internal(&app, |config| {
                    if config.size_mode == "mascot" {
                        set_last_mascot_pos((pos.x, pos.y));
                        config.mascot_pos = Some((pos.x, pos.y));
                    } else if config.size_mode == "large" {
                        config.large_pos = Some((pos.x, pos.y));
                    } else {
                        config.small_pos = Some((pos.x, pos.y));
                    }
                });
            }
        }
    }
    Ok(())
}

#[tauri::command]
async fn restore_from_mascot(app: AppHandle) -> Result<String, String> {
    let mut config = load_config_internal(&app);
    let target_mode = if config.last_normal_mode == "large" {
        "large"
    } else {
        "small"
    };

    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false) {
            if let Ok(cur_pos) = win.outer_position() {
                if cur_pos.x > -10000 && cur_pos.y > -10000 && config.size_mode == "mascot" {
                    set_last_mascot_pos((cur_pos.x, cur_pos.y));
                    config.mascot_pos = Some((cur_pos.x, cur_pos.y));
                }
            }
        }

        let (w, h) = if target_mode == "large" {
            (LARGE_WIDTH, LARGE_HEIGHT)
        } else {
            (SMALL_WIDTH, SMALL_HEIGHT)
        };
        let scale_factor = win.scale_factor().unwrap_or(1.0);
        let target_size = tauri::PhysicalSize::new((w * scale_factor).round() as u32, (h * scale_factor).round() as u32);
        let _ = win.set_size(LogicalSize::new(w, h));

        let saved_target = if target_mode == "large" {
            config.large_pos
        } else {
            config.small_pos
        };
        clamp_window_to_monitor(&win, saved_target, Some(target_size));
    }

    config.size_mode = target_mode.to_string();
    let _ = save_config_internal(&app, &config);
    set_mascot_mode_hit_state(&app, false);

    Ok(target_mode.to_string())
}

#[tauri::command]
async fn open_in_browser(app: AppHandle) -> Result<(), String> {
    let spec = provider::current_provider();
    let cfg = load_config_internal(&app);
    let target_url = if spec.capabilities.supports_custom_session_url {
        resolve_session_start_url_for_spec(&cfg, spec)
    } else {
        spec.browser_url.to_string()
    };
    let _ = app.opener().open_url(target_url, None::<&str>);
    Ok(())
}

#[tauri::command]
fn set_avatar_name(app: AppHandle, name: String) -> Result<String, String> {
    let trimmed = name.trim();
    let effective = if trimmed.is_empty() {
        default_avatar_name()
    } else {
        trimmed.chars().take(24).collect::<String>()
    };
    update_config_internal(&app, |cfg| {
        cfg.avatar_name = effective.clone();
    });
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("avatar-name-changed", &effective);
    }
    Ok(effective)
}

#[tauri::command]
fn set_default_session_url(app: AppHandle, url: String) -> Result<String, String> {
    let spec = provider::current_provider();
    let normalized = validate_and_normalize_default_session_url_for_spec(&url, spec)?;
    let updated = update_config_internal(&app, |cfg| {
        cfg.default_session_url = normalized.clone();
    });
    Ok(resolve_session_start_url_for_spec(&updated, spec))
}

#[tauri::command]
fn launch_other_provider(app: AppHandle) -> Result<(), String> {
    let spec = provider::current_provider();
    append_recovery_log(
        &app,
        "launch_other_provider",
        &format!("from={}, target={}", spec.key, spec.other_provider_key),
    );
    ipc_sync::spawn_other_provider_process(spec.other_provider_key)
}

async fn restore_mascot_window(app: &AppHandle, focus: bool) {
    // 舞台参加リース中はバックグラウンドイベント等から勝手に単体マスコットを再表示しない
    // （トレイ操作・ホットキー等の明示的な手動復帰は事前に force_exit_stage_participation を呼ぶ）
    if stage_bridge::is_stage_participating() {
        return;
    }
    if let Some(main_win) = app.get_webview_window("main") {
        let mut cfg = load_config_internal(app);
        if cfg.size_mode != "mascot" {
            let _ = enter_mascot_mode(app.clone()).await;
            cfg = load_config_internal(app);
        }
        let (mw, mh, _) = get_mascot_dimensions(&cfg.mascot_scale);
        let scale_factor = main_win.scale_factor().unwrap_or(1.0);
        let target_size = tauri::PhysicalSize::new((mw * scale_factor).round() as u32, (mh * scale_factor).round() as u32);
        let _ = main_win.set_size(LogicalSize::new(mw, mh));

        let target_pos = get_last_mascot_pos()
            .or(cfg.mascot_pos)
            .unwrap_or_else(|| get_mascot_default_position(&main_win, &cfg.mascot_scale));

        IS_RESTORING_MASCOT.store(true, Ordering::SeqCst);
        clamp_window_to_monitor(&main_win, Some(target_pos), Some(target_size));
        let _ = main_win.show();
        let _ = main_win.unminimize();
        let _ = main_win.set_always_on_top(true);
        clamp_window_to_monitor(&main_win, Some(target_pos), Some(target_size));
        if let Ok(new_pos) = main_win.outer_position() {
            if new_pos.x > -10000 && new_pos.y > -10000 {
                set_last_mascot_pos((new_pos.x, new_pos.y));
                update_config_internal(app, |c| {
                    if c.size_mode == "mascot" {
                        c.mascot_pos = Some((new_pos.x, new_pos.y));
                    }
                });
            }
        }
        IS_RESTORING_MASCOT.store(false, Ordering::SeqCst);
        set_mascot_mode_hit_state(app, true);
        let _ = main_win.emit("session-visibility-changed", false);
        if focus {
            let _ = main_win.set_focus();
        }
    }
}

#[tauri::command]
async fn reset_mascot_position(app: AppHandle) -> Result<(), String> {
    if let Some(main_win) = app.get_webview_window("main") {
        let cfg = load_config_internal(&app);
        let def_pos = get_mascot_default_position(&main_win, &cfg.mascot_scale);
        let (mw, mh, _) = get_mascot_dimensions(&cfg.mascot_scale);
        let scale_factor = main_win.scale_factor().unwrap_or(1.0);
        let target_size = tauri::PhysicalSize::new((mw * scale_factor).round() as u32, (mh * scale_factor).round() as u32);
        
        IS_RESTORING_MASCOT.store(true, Ordering::SeqCst);
        clamp_window_to_monitor(&main_win, Some(def_pos), Some(target_size));
        let _ = main_win.show();
        let _ = main_win.unminimize();
        let _ = main_win.set_always_on_top(true);
        if let Ok(new_pos) = main_win.outer_position() {
            set_last_mascot_pos((new_pos.x, new_pos.y));
            update_config_internal(&app, |c| {
                c.mascot_pos = Some((new_pos.x, new_pos.y));
            });
        }
        IS_RESTORING_MASCOT.store(false, Ordering::SeqCst);
        let _ = main_win.set_focus();
    }
    Ok(())
}

#[tauri::command]
async fn open_or_show_session(app: AppHandle) -> Result<SessionStatus, String> {
    let session = ensure_session_window(&app)?;
    
    // セッション表示時はマスコットへ未読クリアを通知し、現在位置を保存して非表示にする
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("clear-unread", ());
        let _ = main_win.emit("session-visibility-changed", true);
        if main_win.is_visible().unwrap_or(false) && !main_win.is_minimized().unwrap_or(false) {
            if let Ok(pos) = main_win.outer_position() {
                if pos.x > -10000 && pos.y > -10000 {
                    set_last_mascot_pos((pos.x, pos.y));
                    update_config_internal(&app, |cfg| {
                        if cfg.size_mode == "mascot" {
                            cfg.mascot_pos = Some((pos.x, pos.y));
                        }
                    });
                }
            }
        }
        let _ = main_win.hide();
    }

    let _ = session.eval("window.__MASCOT_SESSION_VISIBLE__ = true; window.__MUSE_SESSION_VISIBLE__ = true;");
    // 表示直前に配置先モニタ基準でサイズ・位置を再適用（非表示中の異種DPI膨張対策）(Issue #78)
    if !session.is_maximized().unwrap_or(false) {
        let cfg = load_config_internal(&app);
        apply_session_window_bounds(&session, &cfg);
    }
    let _ = session.show();
    let _ = session.unminimize();
    let _ = session.set_focus();

    let title = session.title().ok();
    let url = session.url().ok().map(|u| u.to_string());
    Ok(SessionStatus {
        exists: true,
        visible: true,
        focused: true,
        minimized: false,
        title,
        url,
    })
}

#[tauri::command]
async fn hide_session(app: AppHandle) -> Result<SessionStatus, String> {
    if let Some(session) = app.get_webview_window("session") {
        if !session.is_minimized().unwrap_or(false)
            && !session.is_maximized().unwrap_or(false)
            && session.is_visible().unwrap_or(false)
        {
            let pos_opt = session
                .outer_position()
                .ok()
                .filter(|p| p.x > -10000 && p.y > -10000)
                .map(|p| (p.x, p.y));
            let size_opt = session.inner_size().ok().and_then(|p_size| {
                let scale = session.scale_factor().unwrap_or(1.0);
                let w = p_size.width as f64 / scale;
                let h = p_size.height as f64 / scale;
                if w >= 250.0 && h >= 250.0 {
                    Some((w, h))
                } else {
                    None
                }
            });
            update_config_internal(&app, |config| {
                if let Some(p) = pos_opt {
                    config.session_pos = Some(p);
                }
                if let Some(s) = size_opt {
                    config.session_size = Some(s);
                }
            });
        }

        let _ = session.eval("window.__MASCOT_SESSION_VISIBLE__ = false; window.__MUSE_SESSION_VISIBLE__ = false;");
        let _ = session.hide();

        // セッション非表示時はマスコットモードを表示（位置をリセットせず既存位置で復元）
        // ただし舞台参加リース中は単体マスコットを再表示しない
        if !stage_bridge::is_stage_participating() {
            restore_mascot_window(&app, true).await;
        }

        let title = session.title().ok();
        let url = session.url().ok().map(|u| u.to_string());
        let minimized = session.is_minimized().unwrap_or(false);
        Ok(SessionStatus {
            exists: true,
            visible: false,
            focused: false,
            minimized,
            title,
            url,
        })
    } else {
        Ok(SessionStatus {
            exists: false,
            visible: false,
            focused: false,
            minimized: false,
            title: None,
            url: None,
        })
    }
}

#[tauri::command]
async fn toggle_minimize_restore(app: AppHandle) -> Result<String, String> {
    let session = ensure_session_window(&app)?;
    let is_visible = session.is_visible().unwrap_or(false);
    let is_focused = session.is_focused().unwrap_or(false);
    let is_minimized = session.is_minimized().unwrap_or(false);

    if is_visible && is_focused && !is_minimized {
        stage_bridge::force_exit_stage_participation(&app, "user_manual_restore");
        let _ = hide_session(app).await;
        Ok("mascot".to_string())
    } else if !is_visible {
        // セッション非表示時: マスコットが最小化・非表示になっていたらマスコットを優先復帰
        if let Some(main_win) = app.get_webview_window("main") {
            let main_visible = main_win.is_visible().unwrap_or(false);
            let main_minimized = main_win.is_minimized().unwrap_or(false);
            if !main_visible || main_minimized {
                stage_bridge::force_exit_stage_participation(&app, "user_manual_restore");
                restore_mascot_window(&app, true).await;
                return Ok("mascot".to_string());
            }
        }
        let _ = open_or_show_session(app).await;
        Ok("session".to_string())
    } else {
        let _ = open_or_show_session(app).await;
        Ok("session".to_string())
    }
}

#[tauri::command]
async fn open_mascot_devtools(app: AppHandle) -> Result<bool, String> {
    if let Some(main_win) = app.get_webview_window("main") {
        main_win.open_devtools();
        Ok(true)
    } else {
        Err("main window not found".to_string())
    }
}

#[tauri::command]
async fn open_session_devtools(app: AppHandle) -> Result<bool, String> {
    let session = ensure_session_window(&app)?;
    session.open_devtools();
    Ok(true)
}

#[tauri::command]
async fn get_session_status(app: AppHandle) -> Result<SessionStatus, String> {
    let session = ensure_session_window(&app)?;
    let raw_visible = session.is_visible().unwrap_or(false);
    let raw_minimized = session.is_minimized().unwrap_or(false);
    let raw_focused = session.is_focused().unwrap_or(false);
    let (visible, focused, minimized) =
        resolve_session_status_flags(raw_visible, raw_minimized, raw_focused);
    let title = session.title().ok();
    let url = session.url().ok().map(|u| u.to_string());
    Ok(SessionStatus {
        exists: true,
        visible,
        focused,
        minimized,
        title,
        url,
    })
}

#[tauri::command]
fn log_session_recovery_event(app: AppHandle, event: String, detail: String) -> bool {
    append_recovery_log(&app, &event, &detail);
    true
}

/// フロントエンドの 3 分心拍ジャンプ経由スリープ検知時に、送信前リカバリ用の保留フラグを立てる (Issue #93)。
/// OS 電源イベント（WM_POWERBROADCAST 等）を取りこぼした環境でも次回の入力バー／MCP 送信時に安全リカバリを回収する。
#[tauri::command]
fn mark_pending_post_resume_recovery(app: AppHandle, reason: Option<String>) -> bool {
    PENDING_POST_RESUME_RECOVERY.store(true, Ordering::Release);
    let reason_str = reason
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("frontend_sleep_resume");
    append_recovery_log(
        &app,
        "pending_post_resume_marked",
        &format!("reason={}", reason_str),
    );
    true
}

#[tauri::command]
async fn inspect_session_reload_safety(app: AppHandle) -> Result<serde_json::Value, String> {
    if mcp_server::has_pending_job() {
        return Ok(serde_json::json!({
            "safe": false,
            "isGenerating": true,
            "reason": "mcp_job_pending"
        }));
    }
    let session = ensure_session_window(&app)?;
    run_bridge_action(&session, "inspect_reload_safety", &serde_json::json!({}), 3000).await
}

#[tauri::command]
async fn reload_session(
    app: AppHandle,
    reason: Option<String>,
    force: Option<bool>,
) -> Result<SessionReloadResult, String> {
    let reason_str = reason.unwrap_or_else(|| "manual".to_string());
    let is_force = force.unwrap_or(false);
    reload_session_internal(app, reason_str, is_force, false).await
}

async fn reload_session_internal(
    app: AppHandle,
    reason_str: String,
    is_force: bool,
    allow_stale_generating_override: bool,
) -> Result<SessionReloadResult, String> {

    if SESSION_RELOADING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        append_recovery_log(
            &app,
            "reload_skipped",
            &format!("reason={}, guard=already_reloading", reason_str),
        );
        return Ok(SessionReloadResult {
            executed: false,
            success: false,
            reason: reason_str,
            skipped_reason: Some("already_reloading".to_string()),
            before_url: String::new(),
            after_url: String::new(),
            url_matched: false,
            ready: false,
        });
    }
    let _reload_guard = SessionReloadGuard;

    let session = ensure_session_window(&app)?;
    let before_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();

    if !is_force && safety::is_challenge_blocked() {
        append_recovery_log(
            &app,
            "reload_skipped",
            &format!("reason={}, guard=challenge_blocked, url={}", reason_str, before_url),
        );
        return Ok(SessionReloadResult {
            executed: false,
            success: false,
            reason: reason_str,
            skipped_reason: Some("challenge_blocked".to_string()),
            before_url: before_url.clone(),
            after_url: before_url,
            url_matched: true,
            ready: false,
        });
    }

    if !is_force && mcp_server::has_pending_job() {
        append_recovery_log(
            &app,
            "reload_skipped",
            &format!("reason={}, guard=mcp_job_pending, url={}", reason_str, before_url),
        );
        return Ok(SessionReloadResult {
            executed: false,
            success: false,
            reason: reason_str,
            skipped_reason: Some("mcp_job_pending".to_string()),
            before_url: before_url.clone(),
            after_url: before_url,
            url_matched: true,
            ready: false,
        });
    }

    let is_server_error_reload = reason_str.starts_with("startup_server_error")
        || reason_str.starts_with("pre_send_server_error");
    let before_is_browser_err = is_browser_error_url(&before_url);

    if !is_force && !is_server_error_reload && !before_is_browser_err && SESSION_WAS_LOGGED_OUT.load(Ordering::Acquire) {
        append_recovery_log(
            &app,
            "reload_skipped",
            &format!("reason={}, guard=session_logged_out, url={}", reason_str, before_url),
        );
        return Ok(SessionReloadResult {
            executed: false,
            success: false,
            reason: reason_str,
            skipped_reason: Some("session_logged_out".to_string()),
            before_url: before_url.clone(),
            after_url: before_url,
            url_matched: true,
            ready: false,
        });
    }

    if !is_force {
        let is_visible = session.is_visible().unwrap_or(false);
        let is_minimized = session.is_minimized().unwrap_or(false);
        let is_focused = session.is_focused().unwrap_or(false);
        if is_session_foreground_active(is_visible, is_minimized, is_focused, false) {
            append_recovery_log(
                &app,
                "reload_skipped",
                &format!(
                    "reason={}, guard=session_visible, focused=true, url={}",
                    reason_str, before_url
                ),
            );
            return Ok(SessionReloadResult {
                executed: false,
                success: false,
                reason: reason_str,
                skipped_reason: Some("session_visible".to_string()),
                before_url: before_url.clone(),
                after_url: before_url,
                url_matched: true,
                ready: false,
            });
        }

        // WebView2 のブラウザエラーページ (chrome-error:// 等) かつ非表示時は下書き・生成中が存在し得ないため
        // inspect_reload_safety 不可による足止めを回避して初期 URL へ安全復帰する (Issue #161)
        if !(before_is_browser_err && !is_visible) {
            match run_bridge_action(&session, "inspect_reload_safety", &serde_json::json!({}), 3000).await {
                Ok(val) => {
                    let doc_has_focus = val
                        .get("hasFocus")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if is_session_foreground_active(is_visible, is_minimized, is_focused, doc_has_focus)
                    {
                        append_recovery_log(
                            &app,
                            "reload_skipped",
                            &format!(
                                "reason={}, guard=session_visible, doc_has_focus=true, url={}",
                                reason_str, before_url
                            ),
                        );
                        return Ok(SessionReloadResult {
                            executed: false,
                            success: false,
                            reason: reason_str,
                            skipped_reason: Some("session_visible".to_string()),
                            before_url: before_url.clone(),
                            after_url: before_url,
                            url_matched: true,
                            ready: false,
                        });
                    }
                    if !allow_stale_generating_override
                        && val.get("isGenerating").and_then(|v| v.as_bool()).unwrap_or(false)
                    {
                        append_recovery_log(
                            &app,
                            "reload_skipped",
                            &format!("reason={}, guard=session_generating, url={}", reason_str, before_url),
                        );
                        return Ok(SessionReloadResult {
                            executed: false,
                            success: false,
                            reason: reason_str,
                            skipped_reason: Some("session_generating".to_string()),
                            before_url: before_url.clone(),
                            after_url: before_url,
                            url_matched: true,
                            ready: false,
                        });
                    }
                    if val.get("hasDraft").and_then(|v| v.as_bool()).unwrap_or(false) {
                        append_recovery_log(
                            &app,
                            "reload_skipped",
                            &format!("reason={}, guard=session_draft_present, url={}", reason_str, before_url),
                        );
                        return Ok(SessionReloadResult {
                            executed: false,
                            success: false,
                            reason: reason_str,
                            skipped_reason: Some("session_draft_present".to_string()),
                            before_url: before_url.clone(),
                            after_url: before_url,
                            url_matched: true,
                            ready: false,
                        });
                    }
                }
                Err(err) => {
                    append_recovery_log(
                        &app,
                        "reload_skipped",
                        &format!("reason={}, guard=safety_check_unavailable ({}), url={}", reason_str, err, before_url),
                    );
                    return Ok(SessionReloadResult {
                        executed: false,
                        success: false,
                        reason: reason_str,
                        skipped_reason: Some("safety_check_unavailable".to_string()),
                        before_url: before_url.clone(),
                        after_url: before_url,
                        url_matched: true,
                        ready: false,
                    });
                }
            }
        }
    }

    append_recovery_log(
        &app,
        "reload_start",
        &format!("reason={}, force={}, before_url={}", reason_str, is_force, before_url),
    );

    let spec = provider::current_provider();
    if is_force {
        POST_LOGIN_AUTO_RETURN_COUNT.store(0, Ordering::Release);
    }
    // 手動リロード時の本ドメイン外復帰、またはブラウザエラーページ (chrome-error://) からの安全復帰時は
    // プロバイダの開始 URL へ明示的に戻す
    let mut expected_target_url = before_url.clone();
    if before_is_browser_err || (is_force && !is_on_provider_primary_domain(&before_url, spec)) {
        let cfg = load_config_internal(&app);
        let home_url = resolve_session_start_url_for_spec(&cfg, spec);
        append_recovery_log(
            &app,
            "reload_return_to_home",
            &format!("reason={}, before_url={}, target={}", reason_str, before_url, home_url),
        );
        if let Ok(parsed_home) = home_url.parse::<tauri::Url>() {
            if let Err(e) = session.navigate(parsed_home) {
                let msg = format!("Session navigate to home failed: {}", e);
                append_recovery_log(
                    &app,
                    "reload_failed",
                    &format!("reason={}, error={}, before_url={}", reason_str, msg, before_url),
                );
                return Err(msg);
            }
            expected_target_url = home_url;
        }
    } else if let Err(e) = session.reload() {
        let msg = format!("Session reload failed: {}", e);
        append_recovery_log(
            &app,
            "reload_failed",
            &format!("reason={}, error={}, before_url={}", reason_str, msg, before_url),
        );
        return Err(msg);
    }

    let mut final_ready = wait_for_chat_ready(&session, None, 15000, true)
        .await
        .unwrap_or(false);
    let mut after_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();
    let mut url_matched = is_same_chat_url(&expected_target_url, &after_url);

    // 5xx サーバーエラー自動リロードで同一 URL の再読み込みだけでは復旧しなかった場合（破損スレッド URL 等）は
    // 1 回だけプロバイダ開始 URL へフォールバック遷移して復旧を試みる (Issue #161)
    if !final_ready && is_server_error_reload {
        let cfg = load_config_internal(&app);
        let home_url = resolve_session_start_url_for_spec(&cfg, spec);
        if !is_same_chat_url(&home_url, &after_url) {
            append_recovery_log(
                &app,
                "reload_server_error_fallback_home",
                &format!("reason={}, after_url={}, target={}", reason_str, after_url, home_url),
            );
            if let Ok(parsed_home) = home_url.parse::<tauri::Url>() {
                if session.navigate(parsed_home).is_ok() {
                    final_ready = wait_for_chat_ready(&session, Some(&home_url), 15000, true)
                        .await
                        .unwrap_or(false);
                    after_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();
                    expected_target_url = home_url;
                    url_matched = is_same_chat_url(&expected_target_url, &after_url);
                }
            }
        }
    }

    if !url_matched && expected_target_url.starts_with("https://") {
        append_recovery_log(
            &app,
            "reload_url_mismatch",
            &format!(
                "reason={}, expected_url={}, after_url={} (attempting restore)",
                reason_str, expected_target_url, after_url
            ),
        );
        if let Ok(parsed_url) = expected_target_url.parse::<tauri::Url>() {
            if session.navigate(parsed_url).is_ok() {
                final_ready = wait_for_chat_ready(&session, Some(&expected_target_url), 15000, true)
                    .await
                    .unwrap_or(false);
                after_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();
                url_matched = is_same_chat_url(&expected_target_url, &after_url);
            }
        }
    }

    let success = final_ready && url_matched;
    append_recovery_log(
        &app,
        if success { "reload_success" } else { "reload_incomplete" },
        &format!(
            "reason={}, ready={}, url_matched={}, before_url={}, after_url={}",
            reason_str, final_ready, url_matched, before_url, after_url
        ),
    );

    let res = SessionReloadResult {
        executed: true,
        success,
        reason: reason_str,
        skipped_reason: None,
        before_url,
        after_url,
        url_matched,
        ready: final_ready,
    };

    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("session-reloaded", &res);
    }

    if res.success {
        PENDING_POST_RESUME_RECOVERY.store(false, Ordering::Release);
        verify_and_report_bridge_contract(&app, &session, &format!("reload:{}", res.reason)).await;
    }

    Ok(res)
}

async fn handle_os_power_resume(app: AppHandle, source: String) {
    let mut attempt = 0usize;
    while let Some(delay_ms) = plan_power_resume_retry_delay_ms(attempt) {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        if !PENDING_POST_RESUME_RECOVERY.load(Ordering::Acquire) {
            return;
        }

        let res = match reload_session_internal(
            app.clone(),
            format!("os_power_resume({})", source),
            false,
            false,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                append_recovery_log(
                    &app,
                    "os_power_resume_retry",
                    &format!("attempt={}, error={}", attempt + 1, e),
                );
                attempt += 1;
                continue;
            }
        };

        if res.success {
            PENDING_POST_RESUME_RECOVERY.store(false, Ordering::Release);
            return;
        }

        match res.skipped_reason.as_deref() {
            // 表示中・下書きあり時は非破壊保護のためリロードせず終了（フラグは保持）
            Some("session_visible") | Some("session_draft_present") => {
                return;
            }
            // 生成中固着（スリープ中のソケット断）チェック：15秒後にテキスト不変なら固着解除リロード
            Some("session_generating") => {
                let Some(session) = app.get_webview_window("session") else {
                    return;
                };
                let before_text = run_bridge_action(
                    &session,
                    "get_messages",
                    &serde_json::json!({ "limit": 5 }),
                    3000,
                )
                .await
                .ok()
                .and_then(|v| extract_latest_assistant_text(&v));

                tokio::time::sleep(Duration::from_millis(OS_POWER_RESUME_STALE_GEN_WAIT_MS)).await;

                let is_visible = session.is_visible().unwrap_or(false);
                let is_minimized = session.is_minimized().unwrap_or(false);
                let is_focused = session.is_focused().unwrap_or(false);
                let mcp_pending = mcp_server::has_pending_job();
                let safety = run_bridge_action(
                    &session,
                    "inspect_reload_safety",
                    &serde_json::json!({}),
                    3000,
                )
                .await
                .ok();
                let doc_has_focus = safety
                    .as_ref()
                    .and_then(|v| v.get("hasFocus"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let is_foreground_active = is_session_foreground_active(
                    is_visible,
                    is_minimized,
                    is_focused,
                    doc_has_focus,
                );
                let is_generating_after = safety
                    .as_ref()
                    .and_then(|v| v.get("isGenerating"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let has_draft = safety
                    .as_ref()
                    .and_then(|v| v.get("hasDraft"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let after_text = run_bridge_action(
                    &session,
                    "get_messages",
                    &serde_json::json!({ "limit": 5 }),
                    3000,
                )
                .await
                .ok()
                .and_then(|v| extract_latest_assistant_text(&v));

                if is_stale_generating_after_resume(
                    before_text.as_deref(),
                    after_text.as_deref(),
                    is_generating_after,
                    has_draft,
                    is_foreground_active,
                    mcp_pending,
                ) {
                    append_recovery_log(
                        &app,
                        "os_power_resume_stale_gen_override",
                        &format!("source={}, retrying reload", source),
                    );
                    if let Ok(r2) = reload_session_internal(
                        app.clone(),
                        format!("os_power_resume_stale_gen({})", source),
                        false,
                        true,
                    )
                    .await
                    {
                        if r2.success {
                            PENDING_POST_RESUME_RECOVERY.store(false, Ordering::Release);
                        }
                    }
                }
                return;
            }
            _ => {
                // Wi-Fi 未復帰・一時ビジー等は次のバックオフで再試行
                attempt += 1;
            }
        }
    }
}

fn on_os_power_resume_signal(source: &'static str) {
    let now_ms = now_epoch_ms();
    let prev_ms = LAST_OS_POWER_RESUME_MS.load(Ordering::Acquire);
    if !should_accept_power_resume_event(prev_ms, now_ms, OS_POWER_RESUME_DEBOUNCE_MS) {
        return;
    }
    LAST_OS_POWER_RESUME_MS.store(now_ms, Ordering::Release);
    PENDING_POST_RESUME_RECOVERY.store(true, Ordering::Release);

    if let Some(app) = POWER_RESUME_APP_HANDLE.get().cloned() {
        append_recovery_log(
            &app,
            "os_power_resume",
            &format!("source={}, debounce_ms={}", source, OS_POWER_RESUME_DEBOUNCE_MS),
        );
        tauri::async_runtime::spawn(handle_os_power_resume(app, source.to_string()));
    }
}

#[cfg(windows)]
fn register_os_power_resume_listeners(app: &AppHandle) {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Power::{
        PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
        WM_POWERBROADCAST,
    };

    const POWER_SUBCLASS_ID: usize = 0x4D55_5345; // "MUSE"

    unsafe extern "system" fn power_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _ref_data: usize,
    ) -> LRESULT {
        if msg == WM_POWERBROADCAST {
            let event = wparam as u32;
            if event == PBT_APMRESUMEAUTOMATIC {
                on_os_power_resume_signal("wm_resume_automatic");
            } else if event == PBT_APMRESUMESUSPEND {
                on_os_power_resume_signal("wm_resume_suspend");
            } else if event == PBT_APMSUSPEND {
                if let Some(app) = POWER_RESUME_APP_HANDLE.get() {
                    append_recovery_log(app, "os_power_suspend", "source=wm_suspend");
                }
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    unsafe extern "system" fn power_notify_callback(
        _context: *const c_void,
        event_type: u32,
        _setting: *const c_void,
    ) -> u32 {
        if event_type == PBT_APMRESUMEAUTOMATIC {
            on_os_power_resume_signal("modern_resume_automatic");
        } else if event_type == PBT_APMRESUMESUSPEND {
            on_os_power_resume_signal("modern_resume_suspend");
        }
        0
    }

    let _ = POWER_RESUME_APP_HANDLE.set(app.clone());

    if let Some(main_win) = app.get_webview_window("main") {
        if let Ok(hwnd) = main_win.hwnd() {
            unsafe {
                let _ = SetWindowSubclass(
                    hwnd.0 as HWND,
                    Some(power_subclass_proc),
                    POWER_SUBCLASS_ID,
                    0,
                );
            }
        }
    }

    // Modern Standby (S0ix) 向けの電源通知登録（アプリ終了まで常駐）
    let params = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(power_notify_callback),
        Context: std::ptr::null_mut(),
    });
    let params_ptr = Box::into_raw(params);
    let mut reg_handle: *mut c_void = std::ptr::null_mut();
    unsafe {
        let rc = PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            params_ptr as *mut c_void,
            &mut reg_handle,
        );
        if rc != 0 {
            let _ = Box::from_raw(params_ptr);
        }
    }
}

#[cfg(not(windows))]
fn register_os_power_resume_listeners(_app: &AppHandle) {}

#[tauri::command]
fn drag_window(window: tauri::Window) {
    let _ = window.start_dragging();
}

#[tauri::command]
fn minimize_window(window: tauri::Window) {
    let _ = window.minimize();
}

#[tauri::command]
fn close_window(app: AppHandle) {
    app.exit(0);
}

pub fn parse_stable_semver(tag_or_ver: &str) -> Option<(u64, u64, u64)> {
    let trimmed = tag_or_ver.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    if stripped.is_empty() || stripped.contains('-') || stripped.contains('+') {
        return None;
    }
    let mut parts = stripped.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn normalize_semver_str(tag_or_ver: &str) -> Option<String> {
    parse_stable_semver(tag_or_ver).map(|(ma, mi, pa)| format!("{}.{}.{}", ma, mi, pa))
}

pub fn is_newer_semver(current: &str, candidate: &str) -> bool {
    match (parse_stable_semver(current), parse_stable_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

fn find_next_tag_block<'a>(xml: &'a str, tag_name: &str) -> Option<(&'a str, &'a str)> {
    let open_prefix = format!("<{}", tag_name);
    let close_tag = format!("</{}>", tag_name);
    let mut search_from = 0usize;
    while let Some(rel_start) = xml[search_from..].find(&open_prefix) {
        let start = search_from + rel_start;
        let after_name = &xml[start + open_prefix.len()..];
        match after_name.chars().next() {
            Some(c) if c == '>' || c.is_whitespace() => {
                let gt_rel = after_name.find('>')?;
                let content_start = start + open_prefix.len() + gt_rel + 1;
                if gt_rel > 0 && after_name.as_bytes()[gt_rel - 1] == b'/' {
                    search_from = content_start;
                    continue;
                }
                let end_rel = xml[content_start..].find(&close_tag)?;
                let content_end = content_start + end_rel;
                let rest = &xml[content_end + close_tag.len()..];
                return Some((&xml[content_start..content_end], rest));
            }
            _ => {
                search_from = start + open_prefix.len();
            }
        }
    }
    None
}

fn is_prerelease_or_build_semver(candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if let Some((base, _)) = trimmed.split_once(['-', '+']) {
        parse_stable_semver(base).is_some()
    } else {
        false
    }
}

pub fn extract_latest_stable_version_from_atom(atom_xml: &str) -> Option<String> {
    let mut best: Option<(u64, u64, u64)> = None;
    let mut rest = atom_xml;

    while let Some((entry, next_rest)) = find_next_tag_block(rest, "entry") {
        rest = next_rest;

        // 1) /releases/tag/ の直後から " / ? / < / / まで
        let tag_cand = entry.find("/releases/tag/").map(|idx| {
            let after = &entry[idx + "/releases/tag/".len()..];
            let end = after
                .find(|c: char| matches!(c, '"' | '\'' | '?' | '<' | '/') || c.is_whitespace())
                .unwrap_or(after.len());
            after[..end].trim()
        });
        if let Some(cand) = tag_cand {
            if let Some(ver) = parse_stable_semver(cand) {
                best = Some(best.map_or(ver, |b| b.max(ver)));
                continue;
            }
            if is_prerelease_or_build_semver(cand) {
                continue;
            }
        }

        // 2) <id> タグ内の最後の / から </id> まで
        let id_cand = find_next_tag_block(entry, "id").and_then(|(id_inner, _)| {
            id_inner.rfind('/').map(|pos| id_inner[pos + 1..].trim())
        });
        if let Some(cand) = id_cand {
            if let Some(ver) = parse_stable_semver(cand) {
                best = Some(best.map_or(ver, |b| b.max(ver)));
                continue;
            }
            if is_prerelease_or_build_semver(cand) {
                continue;
            }
        }

        // 3) <title> タグ内の最初の空白までのトークン
        let title_cand = find_next_tag_block(entry, "title")
            .and_then(|(title_inner, _)| title_inner.trim().split_whitespace().next());
        if let Some(cand) = title_cand {
            if let Some(ver) = parse_stable_semver(cand) {
                best = Some(best.map_or(ver, |b| b.max(ver)));
            }
        }
    }

    best.map(|(ma, mi, pa)| format!("{}.{}.{}", ma, mi, pa))
}

pub fn evaluate_update_status(
    cfg: &GadgetConfig,
    current_version: &str,
    now_epoch: i64,
) -> UpdateCheckResponse {
    let cur_norm = normalize_semver_str(current_version).unwrap_or_else(|| {
        let trimmed = current_version.trim();
        trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed)
            .to_string()
    });
    let latest_norm = cfg
        .update_latest_version
        .as_deref()
        .and_then(normalize_semver_str);
    let update_available = latest_norm
        .as_deref()
        .map(|lat| is_newer_semver(&cur_norm, lat))
        .unwrap_or(false);

    let (show_badge, show_bubble) = if !cfg.update_notify_enabled || !update_available {
        (false, false)
    } else {
        let notified_norm = cfg
            .update_notified_version
            .as_deref()
            .and_then(normalize_semver_str);
        let skipped_norm = cfg
            .update_skipped_version
            .as_deref()
            .and_then(normalize_semver_str);
        let notified_same = latest_norm.is_some() && notified_norm == latest_norm;
        let skipped_same = latest_norm.is_some() && skipped_norm == latest_norm;
        let snoozed = cfg
            .update_snooze_until_epoch
            .map(|u| now_epoch < u)
            .unwrap_or(false);
        (true, !notified_same && !skipped_same && !snoozed)
    };

    UpdateCheckResponse {
        update_available,
        current_version: cur_norm,
        latest_version: latest_norm,
        show_badge,
        show_bubble,
        distribution_url: RELEASE_DISTRIBUTION_URL.to_string(),
        notify_enabled: cfg.update_notify_enabled,
    }
}

fn should_fetch_update(
    cfg: &GadgetConfig,
    force_check: Option<bool>,
    now_epoch: i64,
    last_attempt_epoch: i64,
) -> bool {
    if !cfg.update_notify_enabled {
        return false;
    }
    if force_check == Some(true) {
        return true;
    }
    let elapsed_ok = cfg
        .update_last_checked_epoch
        .map(|last| now_epoch.saturating_sub(last) >= UPDATE_CHECK_INTERVAL_SEC)
        .unwrap_or(true);
    let cooldown_ok = last_attempt_epoch <= 0
        || now_epoch.saturating_sub(last_attempt_epoch) >= UPDATE_RETRY_COOLDOWN_SEC;
    elapsed_ok && cooldown_ok
}

fn apply_update_notification_action_to_config(
    cfg: &mut GadgetConfig,
    action: &str,
    version: Option<&str>,
    now_epoch: i64,
) {
    let target_ver = version
        .and_then(normalize_semver_str)
        .or_else(|| cfg.update_latest_version.as_deref().and_then(normalize_semver_str));

    match action {
        "shown" | "dismiss" | "open" => {
            if let Some(v) = target_ver {
                cfg.update_notified_version = Some(v);
            }
        }
        "skip" => {
            if let Some(v) = target_ver {
                cfg.update_notified_version = Some(v.clone());
                cfg.update_skipped_version = Some(v);
            }
        }
        "snooze" => {
            cfg.update_snooze_until_epoch = Some(now_epoch + UPDATE_SNOOZE_DURATION_SEC);
            if let Some(ref tv) = target_ver {
                if cfg
                    .update_notified_version
                    .as_deref()
                    .and_then(normalize_semver_str)
                    .as_deref()
                    == Some(tv.as_str())
                {
                    cfg.update_notified_version = None;
                }
                if cfg
                    .update_skipped_version
                    .as_deref()
                    .and_then(normalize_semver_str)
                    .as_deref()
                    == Some(tv.as_str())
                {
                    cfg.update_skipped_version = None;
                }
            }
        }
        _ => {}
    }
}

fn fetch_releases_atom_xml() -> Result<String, String> {
    let mut cmd = std::process::Command::new("curl.exe");
    cmd.args(["-sSL", "--max-time", "10", RELEASES_ATOM_URL]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("Failed to execute curl.exe: {}", e))?;
    if !output.status.success() {
        return Err(format!("curl.exe exited with status: {}", output.status));
    }
    String::from_utf8(output.stdout)
        .map_err(|e| format!("Invalid UTF-8 in releases atom response: {}", e))
}

#[tauri::command]
async fn check_for_app_update(
    app: AppHandle,
    force_check: Option<bool>,
) -> Result<UpdateCheckResponse, String> {
    let now_epoch = chrono::Utc::now().timestamp();
    let mut cfg = load_config_internal(&app);
    let last_attempt = LAST_UPDATE_ATTEMPT_EPOCH.load(Ordering::Relaxed);
    let spec = provider::current_provider();

    // 更新チェック代表制: Muse と同時起動中の Gemini 側では重複チェック・重複通知を抑止する
    // （Gemini 単独起動時のみフォールバックでチェックを実行。同一版の別プロファイル間重複通知は仕様上許容）
    if spec.id == provider::ProviderId::Gemini
        && !force_check.unwrap_or(false)
        && ipc_sync::is_provider_instance_running("muse")
    {
        return Ok(UpdateCheckResponse {
            update_available: false,
            current_version: env!("CARGO_PKG_VERSION").to_string(),
            latest_version: cfg.update_latest_version.clone(),
            show_badge: false,
            show_bubble: false,
            distribution_url: RELEASE_DISTRIBUTION_URL.to_string(),
            notify_enabled: cfg.update_notify_enabled,
        });
    }

    if should_fetch_update(&cfg, force_check, now_epoch, last_attempt) {
        LAST_UPDATE_ATTEMPT_EPOCH.store(now_epoch, Ordering::SeqCst);
        let fetched = tokio::task::spawn_blocking(|| {
            let Some(_update_lock) = ipc_sync::try_lock_update_check() else {
                return Err("update check locked by another process".to_string());
            };
            fetch_releases_atom_xml()
        })
        .await;
        if let Ok(Ok(xml)) = fetched {
            if let Some(latest_ver) = extract_latest_stable_version_from_atom(&xml) {
                let checked_epoch = chrono::Utc::now().timestamp();
                cfg = update_config_internal(&app, |c| {
                    c.update_last_checked_epoch = Some(checked_epoch);
                    c.update_latest_version = Some(latest_ver);
                });
                return Ok(evaluate_update_status(
                    &cfg,
                    env!("CARGO_PKG_VERSION"),
                    checked_epoch,
                ));
            }
        }
        cfg = load_config_internal(&app);
    }

    Ok(evaluate_update_status(
        &cfg,
        env!("CARGO_PKG_VERSION"),
        now_epoch,
    ))
}

#[tauri::command]
async fn handle_update_notification_action(
    app: AppHandle,
    action: String,
    version: Option<String>,
) -> Result<UpdateCheckResponse, String> {
    let now_epoch = chrono::Utc::now().timestamp();
    let cfg = update_config_internal(&app, |c| {
        apply_update_notification_action_to_config(c, &action, version.as_deref(), now_epoch);
    });
    if action == "open" {
        spawn_open_external_url(&app, "open_release_distribution_url", RELEASE_DISTRIBUTION_URL);
    }
    Ok(evaluate_update_status(
        &cfg,
        env!("CARGO_PKG_VERSION"),
        now_epoch,
    ))
}

#[tauri::command]
async fn open_release_page(app: AppHandle) -> Result<(), String> {
    spawn_open_external_url(&app, "open_release_distribution_url", RELEASE_DISTRIBUTION_URL);
    Ok(())
}

const STT_BRIDGE_DOWNLOAD_URL: &str = "https://mowthow-works.com/local-stt-bridge/";
const TTS_BRIDGE_DOWNLOAD_URL: &str = "https://mowthow-works.com/local-tts-bridge/";

#[tauri::command]
async fn open_stt_bridge_download_page(app: AppHandle) -> Result<(), String> {
    spawn_open_external_url(&app, "open_stt_bridge_download_page", STT_BRIDGE_DOWNLOAD_URL);
    Ok(())
}

#[tauri::command]
async fn open_tts_bridge_download_page(app: AppHandle) -> Result<(), String> {
    spawn_open_external_url(&app, "open_tts_bridge_download_page", TTS_BRIDGE_DOWNLOAD_URL);
    Ok(())
}

#[tauri::command]
async fn set_update_notify_enabled(
    app: AppHandle,
    enabled: bool,
) -> Result<UpdateCheckResponse, String> {
    let now_epoch = chrono::Utc::now().timestamp();
    let cfg = update_config_internal(&app, |c| {
        c.update_notify_enabled = enabled;
    });
    let status = evaluate_update_status(&cfg, env!("CARGO_PKG_VERSION"), now_epoch);
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("update-notify-config-changed", &status);
    }
    Ok(status)
}

const TTS_DEFAULT_TIMEOUT_SEC: u64 = 30;
const TTS_MIN_TIMEOUT_SEC: u64 = 2;
const TTS_MAX_TIMEOUT_SEC: u64 = 60;

pub(crate) fn validate_tts_endpoint_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("TTS endpoint URL is empty".to_string());
    }
    let parsed = tauri::Url::parse(trimmed)
        .map_err(|e| format!("Invalid TTS endpoint URL: {}", e))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(format!(
                "Unsupported TTS endpoint URL scheme: {}",
                other
            ));
        }
    }
    if parsed.host_str().is_none() {
        return Err("TTS endpoint URL must include a host".to_string());
    }
    Ok(parsed.to_string())
}

fn clamp_tts_timeout_sec(timeout_sec: Option<u64>) -> u64 {
    timeout_sec
        .unwrap_or(TTS_DEFAULT_TIMEOUT_SEC)
        .clamp(TTS_MIN_TIMEOUT_SEC, TTS_MAX_TIMEOUT_SEC)
}

fn detect_audio_mime_type(bytes: &[u8]) -> &'static str {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return "audio/wav";
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"OggS" {
        return "audio/ogg";
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"fLaC" {
        return "audio/flac";
    }
    "audio/mpeg"
}

#[derive(Debug, Clone, Default)]
struct TtsRequestOptions {
    voice: Option<String>,
    caption: Option<String>,
    speaker: Option<i64>,
    priority: Option<String>,
    max_wait_sec: Option<f64>,
    client_id: Option<String>,
}

/// TTS リクエスト JSON ペイロードを構築する（未設定・空文字は省略してブリッジ既定使用、"none" はそのまま送信）。
pub fn build_tts_request_json(
    text: &str,
    voice: Option<&str>,
    caption: Option<&str>,
    speaker: Option<i64>,
    priority: Option<&str>,
    max_wait_sec: Option<f64>,
    client_id: Option<&str>,
) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert("text".to_string(), serde_json::Value::String(text.to_string()));
    if let Some(v) = voice.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        map.insert("voice".to_string(), serde_json::Value::String(v.to_string()));
    }
    if let Some(c) = caption.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        map.insert("caption".to_string(), serde_json::Value::String(c.to_string()));
    }
    if let Some(sp) = speaker {
        map.insert("speaker".to_string(), serde_json::Value::Number(sp.into()));
    }
    if let Some(p) = priority.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        map.insert("priority".to_string(), serde_json::Value::String(p.to_string()));
    }
    if let Some(mw) = max_wait_sec.filter(|v| v.is_finite() && *v > 0.0) {
        if let Some(num) = serde_json::Number::from_f64(mw) {
            map.insert("max_wait_sec".to_string(), serde_json::Value::Number(num));
        }
    }
    if let Some(cid) = client_id.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        map.insert("client_id".to_string(), serde_json::Value::String(cid.to_string()));
    }
    serde_json::Value::Object(map)
}

pub(crate) fn fetch_tts_audio_bytes_with_options(
    endpoint_url: &str,
    text: &str,
    timeout_sec: u64,
    opts: &TtsRequestOptions,
) -> Result<Option<Vec<u8>>, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let payload_val = build_tts_request_json(
        text,
        opts.voice.as_deref(),
        opts.caption.as_deref(),
        opts.speaker,
        opts.priority.as_deref(),
        opts.max_wait_sec,
        opts.client_id.as_deref(),
    );
    let payload_bytes = serde_json::to_vec(&payload_val)
        .map_err(|e| format!("Failed to serialize TTS payload: {}", e))?;

    let mut cmd = Command::new("curl.exe");
    cmd.args([
        "-sS",
        "--connect-timeout",
        "3",
        "--max-time",
        &timeout_sec.to_string(),
        "-X",
        "POST",
        "-H",
        "Content-Type: application/json; charset=utf-8",
        "--data-binary",
        "@-",
        "-w",
        &format!("{}{}", STT_HTTP_MARKER, "%{http_code}"),
        endpoint_url,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn curl.exe for TTS: {}", e))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&payload_bytes)
            .map_err(|e| format!("Failed to write TTS payload to stdin: {}", e))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed to wait for curl.exe TTS response: {}", e))?;

    // バイナリ末尾の "\n__STT_HTTP_CODE__:<status>" をバイト境界で安全に分離
    let marker = STT_HTTP_MARKER.as_bytes();
    let (body_bytes, http_code) = if let Some(pos) = output
        .stdout
        .windows(marker.len())
        .rposition(|w| w == marker)
    {
        let code_str = String::from_utf8_lossy(&output.stdout[pos + marker.len()..]);
        let code = code_str.trim().parse::<u16>().unwrap_or(0);
        (&output.stdout[..pos], code)
    } else {
        (output.stdout.as_slice(), 0)
    };

    if http_code == 204 {
        // 鮮度切れ破棄（monologue 待機超過）または感情タグ単体スキップ → 無音継続
        return Ok(None);
    }

    if http_code == 0 {
        let stderr_msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr_msg.is_empty() {
            "TTS request failed: connection error".to_string()
        } else {
            format!("TTS request failed: {}", stderr_msg)
        });
    }

    if http_code < 200 || http_code >= 300 {
        let err_body = String::from_utf8_lossy(body_bytes).trim().to_string();
        return Err(if err_body.is_empty() {
            format!("TTS request failed with HTTP {}", http_code)
        } else {
            format!("TTS request failed (HTTP {}): {}", http_code, err_body)
        });
    }

    if body_bytes.is_empty() {
        return Err("TTS server returned empty audio body".to_string());
    }

    Ok(Some(body_bytes.to_vec()))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TtsPlaybackTurnResult {
    /// "acquired" | "skipped" | "fallback_play" | "fallback_mutex" | "bypassed"
    pub status: String,
    pub lease_id: Option<String>,
    pub expires_in_sec: Option<f64>,
    pub preempted: bool,
    pub fallback_play: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TtsPlaybackRenewResult {
    pub ok: bool,
    pub preempted: bool,
    pub expires_in_sec: Option<f64>,
}

fn post_tts_control_json(
    url: &str,
    payload: &serde_json::Value,
    timeout_sec: u64,
) -> Result<(u16, String), String> {
    use std::io::Write;
    let payload_bytes =
        serde_json::to_vec(payload).map_err(|e| format!("JSON serialize error: {}", e))?;
    let args = vec![
        "-sS".to_string(),
        "--connect-timeout".to_string(),
        "3".to_string(),
        "--max-time".to_string(),
        timeout_sec.clamp(2, 130).to_string(),
        "-X".to_string(),
        "POST".to_string(),
        "-H".to_string(),
        "Content-Type: application/json; charset=utf-8".to_string(),
        "--data-binary".to_string(),
        "@-".to_string(),
        "-w".to_string(),
        format!("{}{}", STT_HTTP_MARKER, "%{http_code}"),
        url.to_string(),
    ];
    let mut child = spawn_curl_with_no_window(&args)?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&payload_bytes)
            .map_err(|e| format!("TTS control write failed: {}", e))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("TTS control wait failed: {}", e))?;
    let (body, code) = split_curl_body_and_code(&output.stdout);
    Ok((code, body))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TtsHealthResponse {
    pub state: String, // "ready" | "starting" | "engine_not_ready" | "offline" | "error"
    pub http_status: u16,
    pub backend: Option<String>,
    pub backend_ready: Option<bool>,
    pub irodori_loaded: Option<bool>,
    pub backend_error: Option<String>,
    pub version: Option<String>,
    pub message: String,
}

fn normalize_tts_base_url(raw: &str) -> Result<String, String> {
    let valid = validate_tts_endpoint_url(raw)?;
    let mut base = valid.trim_end_matches('/').to_string();
    for suffix in ["/tts", "/health"] {
        if base.ends_with(suffix) {
            base = base[..base.len() - suffix.len()]
                .trim_end_matches('/')
                .to_string();
        }
    }
    Ok(base)
}

fn parse_tts_health_response(http_code: u16, body: &str) -> TtsHealthResponse {
    let parsed_json = serde_json::from_str::<serde_json::Value>(body).ok();
    let backend = parsed_json
        .as_ref()
        .and_then(|v| v.get("backend"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let backend_ready = parsed_json
        .as_ref()
        .and_then(|v| v.get("backend_ready"))
        .and_then(|v| v.as_bool());
    let irodori_loaded = parsed_json
        .as_ref()
        .and_then(|v| v.get("irodori_loaded"))
        .and_then(|v| v.as_bool());
    let backend_error = parsed_json
        .as_ref()
        .and_then(|v| v.get("backend_error"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let version = parsed_json
        .as_ref()
        .and_then(|v| v.get("version"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    if http_code == 200 {
        let status_ok = parsed_json
            .as_ref()
            .and_then(|v| v.get("status"))
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("ok") || s.eq_ignore_ascii_case("ready"))
            .unwrap_or(false);
        if !status_ok {
            return TtsHealthResponse {
                state: "error".to_string(),
                http_status: 200,
                backend,
                backend_ready,
                irodori_loaded,
                backend_error,
                version,
                message: "別サービスが応答しています（LocalTTSBridge の応答形式ではありません）"
                    .to_string(),
            };
        }

        if backend_ready == Some(false) {
            let reason = backend_error
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("音声エンジンが未起動または未導入です");
            let message = format!(
                "エンジン未準備（{}）。LocalTTSBridge のトレイメニューから導入ウィザード／エンジン設定を確認してください",
                reason
            );
            return TtsHealthResponse {
                state: "engine_not_ready".to_string(),
                http_status: 200,
                backend,
                backend_ready,
                irodori_loaded,
                backend_error,
                version,
                message,
            };
        }

        if backend.as_deref() == Some("irodori") && irodori_loaded == Some(false) {
            return TtsHealthResponse {
                state: "starting".to_string(),
                http_status: 200,
                backend,
                backend_ready,
                irodori_loaded,
                backend_error,
                version,
                message: "準備中（Irodori-TTS モデルを読み込み中です。しばらくしてから再検出してください）"
                    .to_string(),
            };
        }

        let detail = match (&backend, backend_ready) {
            (Some(b), Some(true)) => format!("稼働中 (backend: {})", b),
            (Some(b), None) => format!(
                "ブリッジ検出 (backend: {} / 外部接続状態はテスト再生で確認してください)",
                b
            ),
            (None, Some(true)) => "稼働中".to_string(),
            (None, None) => "ブリッジ検出（テスト再生で音声を確認してください）".to_string(),
            _ => "稼働中".to_string(),
        };
        return TtsHealthResponse {
            state: "ready".to_string(),
            http_status: 200,
            backend,
            backend_ready,
            irodori_loaded,
            backend_error,
            version,
            message: detail,
        };
    }

    if http_code == 0 {
        return TtsHealthResponse {
            state: "offline".to_string(),
            http_status: 0,
            backend: None,
            backend_ready: None,
            irodori_loaded: None,
            backend_error: None,
            version: None,
            message: "未検出（LocalTTSBridge が応答していません）".to_string(),
        };
    }

    TtsHealthResponse {
        state: "error".to_string(),
        http_status: http_code,
        backend,
        backend_ready,
        irodori_loaded,
        backend_error,
        version,
        message: format!(
            "TTS ブリッジから異常な応答が返りました（HTTP {}）",
            http_code
        ),
    }
}

fn fetch_tts_health(base_url: &str, timeout_sec: u64) -> TtsHealthResponse {
    let health_url = format!("{}/health", base_url);
    let max_t = timeout_sec.min(10).max(3).to_string();
    let args = vec![
        "-sS".to_string(),
        "--connect-timeout".to_string(),
        "3".to_string(),
        "--max-time".to_string(),
        max_t,
        "-w".to_string(),
        format!("{}{}", STT_HTTP_MARKER, "%{http_code}"),
        health_url,
    ];
    let child = match spawn_curl_with_no_window(&args) {
        Ok(c) => c,
        Err(e) => {
            return TtsHealthResponse {
                state: "error".to_string(),
                http_status: 0,
                backend: None,
                backend_ready: None,
                irodori_loaded: None,
                backend_error: None,
                version: None,
                message: e,
            };
        }
    };
    match child.wait_with_output() {
        Ok(output) => {
            let (body, code) = split_curl_body_and_code(&output.stdout);
            if code == 0 {
                return TtsHealthResponse {
                    state: "offline".to_string(),
                    http_status: 0,
                    backend: None,
                    backend_ready: None,
                    irodori_loaded: None,
                    backend_error: None,
                    version: None,
                    message: "未検出（LocalTTSBridge が応答していません）".to_string(),
                };
            }
            parse_tts_health_response(code, &body)
        }
        Err(e) => TtsHealthResponse {
            state: "error".to_string(),
            http_status: 0,
            backend: None,
            backend_ready: None,
            irodori_loaded: None,
            backend_error: None,
            version: None,
            message: format!("接続確認に失敗しました: {}", e),
        },
    }
}

#[tauri::command]
async fn check_tts_bridge_health(
    endpoint_url: String,
    timeout_sec: Option<u64>,
) -> Result<TtsHealthResponse, String> {
    let base_url = normalize_tts_base_url(&endpoint_url)?;
    let timeout = clamp_tts_timeout_sec(timeout_sec);
    tokio::task::spawn_blocking(move || fetch_tts_health(&base_url, timeout))
        .await
        .map_err(|e| format!("TTS health task failed: {}", e))
}

#[tauri::command]
async fn synthesize_tts_audio(
    text: String,
    endpoint_url: Option<String>,
    timeout_sec: Option<u64>,
    voice: Option<String>,
    caption: Option<String>,
    speaker: Option<i64>,
    priority: Option<String>,
    max_wait_sec: Option<f64>,
    client_id: Option<String>,
    coordination_enabled: Option<bool>,
    engine: Option<String>,
    speech_model: Option<String>,
    speech_device: Option<String>,
) -> Result<String, String> {
    let clean_text = text.trim().to_string();
    if clean_text.is_empty() {
        return Err("TTS text is empty".to_string());
    }
    let coord_on = coordination_enabled.unwrap_or(true);
    let effective_client = client_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| provider::current_provider().key.to_string());

    // 内蔵 speech.cpp 共有ホスト（--speech-host）経由
    if engine.as_deref() == Some("speech_cpp") {
        let prio = if coord_on {
            speech_core::TtsPriority::from_str_lossy(priority.as_deref())
        } else {
            speech_core::TtsPriority::Reply
        };
        let (voice, voice_path) = resolve_request_voice(voice);
        let req = speech_core::SpeakRequest {
            request_id: None,
            client_id: effective_client,
            caller_kind: speech_core::CallerKind::InternalMascot,
            priority: prio,
            text: clean_text,
            voice,
            instructions: caption,
            max_wait_sec: if coord_on { max_wait_sec } else { None },
            seed: None,
            voice_path,
            voice_caption: None,
        };
        let audio_opt = tokio::task::spawn_blocking(move || {
            speech_host::client_synthesize(&req, speech_model.as_deref(), speech_device.as_deref())
        })
        .await
        .map_err(|e| format!("speech.cpp TTS task failed: {}", e))??;

        let Some(audio_bytes) = audio_opt else {
            return Ok(String::new());
        };
        let mime = detect_audio_mime_type(&audio_bytes);
        return Ok(format!(
            "data:{};base64,{}",
            mime,
            BASE64_STANDARD.encode(&audio_bytes)
        ));
    }

    // 外部ブリッジ互換（LocalTTSBridge：VOICEVOX / Irodori v4.1 等）
    let raw_url = endpoint_url.unwrap_or_default();
    let valid_url = validate_tts_endpoint_url(&raw_url)?;
    let timeout = clamp_tts_timeout_sec(timeout_sec);

    let opts = TtsRequestOptions {
        voice,
        caption,
        speaker,
        priority: if coord_on { priority } else { None },
        max_wait_sec: if coord_on { max_wait_sec } else { None },
        client_id: Some(effective_client),
    };

    let audio_opt = tokio::task::spawn_blocking(move || {
        fetch_tts_audio_bytes_with_options(&valid_url, &clean_text, timeout, &opts)
    })
    .await
    .map_err(|e| format!("TTS worker task failed: {}", e))??;

    // HTTP 204（monologue 鮮度切れ破棄 / 感情タグ単体スキップ）は空文字返却で無音スキップ
    let Some(audio_bytes) = audio_opt else {
        return Ok(String::new());
    };

    let mime = detect_audio_mime_type(&audio_bytes);
    Ok(format!(
        "data:{};base64,{}",
        mime,
        BASE64_STANDARD.encode(&audio_bytes)
    ))
}

#[derive(Serialize, Clone, Debug)]
struct TtsPcmChunkPayload {
    stream_id: String,
    event_type: String, // "meta" | "chunk" | "end" | "skipped" | "error"
    sample_rate: Option<u32>,
    seq: Option<u64>,
    pcm_b64: Option<String>,
    total_pcm_bytes: Option<usize>,
    message: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct TtsStreamSummary {
    sample_rate: u32,
    chunk_count: u64,
    total_pcm_bytes: usize,
    audio_duration_ms: f64,
    elapsed_ms: f64,
    first_chunk_ms: Option<f64>,
    skipped: bool,
}

#[tauri::command]
async fn synthesize_tts_stream(
    app: AppHandle,
    stream_id: String,
    text: String,
    priority: Option<String>,
    client_id: Option<String>,
    coordination_enabled: Option<bool>,
    voice: Option<String>,
    caption: Option<String>,
    speech_model: Option<String>,
    speech_device: Option<String>,
    request_id: Option<String>,
) -> Result<TtsStreamSummary, String> {
    let clean_text = text.trim().to_string();
    if clean_text.is_empty() {
        return Ok(TtsStreamSummary {
            sample_rate: 48000,
            chunk_count: 0,
            total_pcm_bytes: 0,
            audio_duration_ms: 0.0,
            elapsed_ms: 0.0,
            first_chunk_ms: None,
            skipped: true,
        });
    }

    let coord_on = coordination_enabled.unwrap_or(true);
    let effective_client = client_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| provider::current_provider().key.to_string());
    let prio_enum = if coord_on {
        speech_core::TtsPriority::from_str_lossy(priority.as_deref())
    } else {
        speech_core::TtsPriority::Reply
    };

    let (voice, voice_path) = resolve_request_voice(voice);
    let req = speech_core::SpeakRequest {
        request_id: request_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        client_id: effective_client,
        caller_kind: speech_core::CallerKind::InternalMascot,
        priority: prio_enum,
        text: clean_text,
        voice,
        instructions: caption,
        max_wait_sec: None,
        seed: None,
        voice_path,
        voice_caption: None,
    };

    let app_clone = app.clone();
    let sid_clone = stream_id.clone();

    tokio::task::spawn_blocking(move || {
        let started = std::time::Instant::now();
        let mut sample_rate: u32 = 48000;
        let mut chunk_count: u64 = 0;
        let mut total_pcm_bytes: usize = 0;
        let mut first_chunk_ms: Option<f64> = None;
        let mut skipped = false;
        let mut stream_err: Option<String> = None;

        speech_host::client_synthesize_stream(
            &req,
            speech_model.as_deref(),
            speech_device.as_deref(),
            |ev| {
                match ev {
                    speech_core::SpeechStreamEvent::Meta { sample_rate: sr, .. } => {
                        sample_rate = sr.max(8000);
                        let _ = app_clone.emit(
                            "tts-pcm-chunk",
                            TtsPcmChunkPayload {
                                stream_id: sid_clone.clone(),
                                event_type: "meta".to_string(),
                                sample_rate: Some(sample_rate),
                                seq: None,
                                pcm_b64: None,
                                total_pcm_bytes: None,
                                message: None,
                            },
                        );
                    }
                    speech_core::SpeechStreamEvent::Chunk { seq, pcm } => {
                        if first_chunk_ms.is_none() {
                            first_chunk_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
                        }
                        chunk_count = chunk_count.saturating_add(1);
                        let _ = app_clone.emit(
                            "tts-pcm-chunk",
                            TtsPcmChunkPayload {
                                stream_id: sid_clone.clone(),
                                event_type: "chunk".to_string(),
                                sample_rate: Some(sample_rate),
                                seq: Some(seq),
                                pcm_b64: Some(pcm),
                                total_pcm_bytes: None,
                                message: None,
                            },
                        );
                    }
                    speech_core::SpeechStreamEvent::End { total_pcm_bytes: total, .. } => {
                        total_pcm_bytes = total;
                        let _ = app_clone.emit(
                            "tts-pcm-chunk",
                            TtsPcmChunkPayload {
                                stream_id: sid_clone.clone(),
                                event_type: "end".to_string(),
                                sample_rate: Some(sample_rate),
                                seq: None,
                                pcm_b64: None,
                                total_pcm_bytes: Some(total),
                                message: None,
                            },
                        );
                    }
                    speech_core::SpeechStreamEvent::Skipped => {
                        skipped = true;
                        let _ = app_clone.emit(
                            "tts-pcm-chunk",
                            TtsPcmChunkPayload {
                                stream_id: sid_clone.clone(),
                                event_type: "skipped".to_string(),
                                sample_rate: Some(sample_rate),
                                seq: None,
                                pcm_b64: None,
                                total_pcm_bytes: None,
                                message: None,
                            },
                        );
                    }
                    speech_core::SpeechStreamEvent::Error { message } => {
                        stream_err = Some(message.clone());
                        let _ = app_clone.emit(
                            "tts-pcm-chunk",
                            TtsPcmChunkPayload {
                                stream_id: sid_clone.clone(),
                                event_type: "error".to_string(),
                                sample_rate: Some(sample_rate),
                                seq: None,
                                pcm_b64: None,
                                total_pcm_bytes: None,
                                message: Some(message),
                            },
                        );
                    }
                }
                Ok(())
            },
        )?;

        if let Some(err_msg) = stream_err {
            return Err(err_msg);
        }

        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let audio_duration_ms = if sample_rate > 0 {
            ((total_pcm_bytes as f64) / 2.0 / (sample_rate as f64)) * 1000.0
        } else {
            0.0
        };
        Ok(TtsStreamSummary {
            sample_rate,
            chunk_count,
            total_pcm_bytes,
            audio_duration_ms,
            elapsed_ms,
            first_chunk_ms,
            skipped,
        })
    })
    .await
    .map_err(|e| format!("speech.cpp TTS stream task failed: {}", e))?
}

#[tauri::command]
async fn acquire_tts_playback_turn(
    app: AppHandle,
    endpoint_url: Option<String>,
    priority: Option<String>,
    lease_sec: Option<f64>,
    max_wait_sec: Option<f64>,
    coordination_enabled: Option<bool>,
    engine: Option<String>,
    speech_model: Option<String>,
    speech_device: Option<String>,
) -> Result<TtsPlaybackTurnResult, String> {
    if coordination_enabled == Some(false) {
        return Ok(TtsPlaybackTurnResult {
            status: "bypassed".to_string(),
            lease_id: None,
            expires_in_sec: None,
            preempted: false,
            fallback_play: true,
        });
    }

    let prio = priority
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "reply".to_string());
    let lease = lease_sec.unwrap_or(15.0).clamp(1.0, 30.0);
    // Issue #119: reply / notice の既定待機上限を 60 秒へ引き上げ（長文発話の重なり防止＋鮮度上限）
    let max_wait = max_wait_sec.unwrap_or(if prio == "monologue" { 30.0 } else { 60.0 });
    let client_id = provider::current_provider().key.to_string();

    if engine.as_deref() == Some("speech_cpp") {
        let prio_enum = speech_core::TtsPriority::from_str_lossy(Some(&prio));
        let prio_clone = prio.clone();
        let req = speech_core::PlaybackAcquireRequest {
            client_id,
            priority: prio_enum,
            lease_sec: Some(lease),
            max_wait_sec: Some(max_wait),
        };
        let app_clone = app.clone();
        return tokio::task::spawn_blocking(move || {
            match speech_host::client_acquire_playback_turn(
                &req,
                speech_model.as_deref(),
                speech_device.as_deref(),
            ) {
                Ok(g) => Ok(TtsPlaybackTurnResult {
                    status: g.status,
                    lease_id: g.lease_id,
                    expires_in_sec: g.expires_in_sec,
                    preempted: g.preempted,
                    fallback_play: g.fallback_play,
                }),
                Err(e) => {
                    // Issue #119: fallback_play は speech-host 接続・起動不能（トランスポート異常）時のみ許可し、ログへ記録する
                    append_recovery_log(
                        &app_clone,
                        "speech_playback_acquire_fallback",
                        &format!("priority={} error={}", prio_clone, e),
                    );
                    let allow_fb = prio_clone != "monologue";
                    Ok(TtsPlaybackTurnResult {
                        status: if allow_fb { "fallback_play" } else { "skipped" }.to_string(),
                        lease_id: None,
                        expires_in_sec: None,
                        preempted: false,
                        fallback_play: allow_fb,
                    })
                }
            }
        })
        .await
        .map_err(|e| format!("speech.cpp playback acquire failed: {}", e))?;
    }

    let base_url = normalize_tts_base_url(&endpoint_url.unwrap_or_default())?;
    let acquire_url = format!("{}/tts/playback/acquire", base_url);

    let payload = serde_json::json!({
        "client_id": client_id,
        "priority": prio,
        "lease_sec": lease,
        "max_wait_sec": max_wait,
    });
    let curl_timeout = (max_wait.ceil() as u64).saturating_add(5).clamp(5, 65);
    let prio_clone = prio.clone();

    tokio::task::spawn_blocking(move || {
        match post_tts_control_json(&acquire_url, &payload, curl_timeout) {
            Ok((200, body)) => {
                let parsed: serde_json::Value =
                    serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({}));
                let lease_id = parsed
                    .get("lease_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let expires_in_sec = parsed.get("expires_in_sec").and_then(|v| v.as_f64());
                Ok(TtsPlaybackTurnResult {
                    status: "acquired".to_string(),
                    lease_id,
                    expires_in_sec,
                    preempted: false,
                    fallback_play: false,
                })
            }
            Ok((204, _)) => Ok(TtsPlaybackTurnResult {
                status: "skipped".to_string(),
                lease_id: None,
                expires_in_sec: None,
                preempted: false,
                fallback_play: false,
            }),
            Ok((503, body)) => {
                let parsed: serde_json::Value =
                    serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({}));
                let fb = parsed
                    .get("fallback_play")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(prio_clone == "reply");
                Ok(TtsPlaybackTurnResult {
                    status: if fb { "fallback_play" } else { "skipped" }.to_string(),
                    lease_id: None,
                    expires_in_sec: None,
                    preempted: false,
                    fallback_play: fb,
                })
            }
            Ok((404, _)) | Ok((405, _)) => {
                // 旧 LocalTTSBridge (v0.3.1 以前) フォールバック: Windows Named Mutex で直列再生を担保
                let wait_ms = if prio_clone == "monologue" { 3000 } else { 8000 };
                if ipc_sync::acquire_tts_fallback_lock(wait_ms) {
                    Ok(TtsPlaybackTurnResult {
                        status: "fallback_mutex".to_string(),
                        lease_id: Some("__FALLBACK_MUTEX__".to_string()),
                        expires_in_sec: None,
                        preempted: false,
                        fallback_play: false,
                    })
                } else if prio_clone == "monologue" {
                    Ok(TtsPlaybackTurnResult {
                        status: "skipped".to_string(),
                        lease_id: None,
                        expires_in_sec: None,
                        preempted: false,
                        fallback_play: false,
                    })
                } else {
                    Ok(TtsPlaybackTurnResult {
                        status: "fallback_play".to_string(),
                        lease_id: None,
                        expires_in_sec: None,
                        preempted: false,
                        fallback_play: true,
                    })
                }
            }
            _ => {
                // ブリッジ一時応答不可時は reply なら無ロック再生へフォールバック、monologue はスキップ
                let allow_fb = prio_clone != "monologue";
                Ok(TtsPlaybackTurnResult {
                    status: if allow_fb { "fallback_play" } else { "skipped" }.to_string(),
                    lease_id: None,
                    expires_in_sec: None,
                    preempted: false,
                    fallback_play: allow_fb,
                })
            }
        }
    })
    .await
    .map_err(|e| format!("TTS acquire task failed: {}", e))?
}

#[tauri::command]
async fn renew_tts_playback_turn(
    endpoint_url: Option<String>,
    lease_id: String,
    extend_sec: Option<f64>,
    engine: Option<String>,
) -> Result<TtsPlaybackRenewResult, String> {
    if lease_id == "__FALLBACK_MUTEX__" || lease_id.trim().is_empty() {
        return Ok(TtsPlaybackRenewResult {
            ok: true,
            preempted: false,
            expires_in_sec: None,
        });
    }
    if engine.as_deref() == Some("speech_cpp") {
        let req = speech_core::PlaybackRenewRequest {
            lease_id,
            extend_sec: Some(extend_sec.unwrap_or(12.0).clamp(1.0, 30.0)),
        };
        return tokio::task::spawn_blocking(move || {
            // Issue #119: トランスポート障害を ok:true として握り潰さず Err で返し、
            // フロントエンドの2連続失敗フェイルセーフで安全停止できるようにする。
            speech_host::client_renew_playback_turn(&req).map(|r| TtsPlaybackRenewResult {
                ok: r.ok,
                preempted: r.preempted,
                expires_in_sec: r.expires_in_sec,
            })
        })
        .await
        .map_err(|e| format!("speech.cpp playback renew failed: {}", e))?;
    }

    let base_url = normalize_tts_base_url(&endpoint_url.unwrap_or_default())?;
    let renew_url = format!("{}/tts/playback/renew", base_url);
    let payload = serde_json::json!({
        "lease_id": lease_id,
        "extend_sec": extend_sec.unwrap_or(12.0).clamp(1.0, 30.0),
    });

    tokio::task::spawn_blocking(move || match post_tts_control_json(&renew_url, &payload, 4) {
        Ok((200, body)) => {
            let parsed: serde_json::Value =
                serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({}));
            Ok(TtsPlaybackRenewResult {
                ok: parsed.get("ok").and_then(|v| v.as_bool()).unwrap_or(true),
                preempted: parsed
                    .get("preempted")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                expires_in_sec: parsed.get("expires_in_sec").and_then(|v| v.as_f64()),
            })
        }
        Ok((410, _)) => Ok(TtsPlaybackRenewResult {
            ok: false,
            preempted: true,
            expires_in_sec: Some(0.0),
        }),
        _ => Ok(TtsPlaybackRenewResult {
            ok: true,
            preempted: false,
            expires_in_sec: None,
        }),
    })
    .await
    .map_err(|e| format!("TTS renew task failed: {}", e))?
}

#[tauri::command]
async fn release_tts_playback_turn(
    endpoint_url: Option<String>,
    lease_id: String,
    engine: Option<String>,
) -> Result<bool, String> {
    if lease_id == "__FALLBACK_MUTEX__" {
        ipc_sync::release_tts_fallback_lock();
        return Ok(true);
    }
    if lease_id.trim().is_empty() {
        return Ok(true);
    }
    if engine.as_deref() == Some("speech_cpp") {
        let _ = tokio::task::spawn_blocking(move || speech_host::client_release_playback_turn(&lease_id)).await;
        return Ok(true);
    }
    let base_url = normalize_tts_base_url(&endpoint_url.unwrap_or_default())?;
    let release_url = format!("{}/tts/playback/release", base_url);
    let payload = serde_json::json!({ "lease_id": lease_id });
    let _ = tokio::task::spawn_blocking(move || post_tts_control_json(&release_url, &payload, 3)).await;
    Ok(true)
}

#[tauri::command]
async fn watch_tts_playback_turn(
    lease_id: String,
    timeout_sec: Option<f64>,
) -> Result<speech_core::PlaybackLeaseWatchResult, String> {
    if lease_id == "__FALLBACK_MUTEX__" || lease_id.trim().is_empty() {
        return Ok(speech_core::PlaybackLeaseWatchResult {
            status: "expired".to_string(),
            preempted: false,
            expires_in_sec: None,
        });
    }
    let timeout = timeout_sec.unwrap_or(speech_core::DEFAULT_PLAYBACK_WATCH_TIMEOUT_SEC);
    tokio::task::spawn_blocking(move || speech_host::client_watch_playback_turn(&lease_id, timeout))
        .await
        .map_err(|e| format!("speech.cpp playback watch task failed: {}", e))?
}

// ==========================================
// 内蔵 speech.cpp セットアップ・環境確認・参照音声管理コマンド（Issue #117 Phase 1）
// ==========================================

static SPEECH_SETUP_CANCEL_FLAG: OnceLock<std::sync::Arc<AtomicBool>> = OnceLock::new();

fn speech_setup_cancel_flag() -> std::sync::Arc<AtomicBool> {
    SPEECH_SETUP_CANCEL_FLAG
        .get_or_init(|| std::sync::Arc::new(AtomicBool::new(false)))
        .clone()
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SpeechCppEnvironmentInfo {
    pub binary_installed: bool,
    pub binary_path: Option<String>,
    pub binary_version: Option<String>,
    pub pinned_version: String,
    pub vulkan_available: bool,
    pub devices: Vec<speech_core::SpeechDevice>,
    pub recommended_device: Option<String>,
    pub fetched_models: Vec<String>,
    #[serde(default)]
    pub voice_design_model: String,
    #[serde(default)]
    pub voice_design_model_fetched: bool,
    pub voices: Vec<String>,
    #[serde(default)]
    pub voice_entries: Vec<speech_core::VoiceEntryInfo>,
    pub voices_dir: String,
    pub legacy_voices: Vec<String>,
    pub host_running: bool,
    pub host_status: Option<speech_core::SpeechHostStatus>,
    pub protocol_mismatch_error: Option<String>,
    pub vulkan_warning: Option<String>,
    pub vram_free_mib: Option<u64>,
    pub vram_total_mib: Option<u64>,
    pub vram_required_mib: u64,
    pub local_tts_bridge_running: bool,
    pub vram_warning: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SpeechCppSetupResult {
    pub ok: bool,
    pub binary_path: String,
    pub model: String,
    pub devices: Vec<speech_core::SpeechDevice>,
    pub recommended_device: Option<String>,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ImportLegacyVoicesResult {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
}

#[tauri::command]
async fn get_speech_cpp_environment(
    preferred_device: Option<String>,
    selected_model: Option<String>,
) -> Result<SpeechCppEnvironmentInfo, String> {
    tokio::task::spawn_blocking(move || {
        let exe_opt = speech_core::resolve_speech_exe_path();
        let vulkan_loader = speech_core::is_vulkan_loader_available();
        let (binary_version, devices, fetched_models, enum_err) = if let Some(ref exe) = exe_opt {
            let ver = speech_core::query_speech_binary_version(exe);
            let models = speech_core::query_fetched_speech_models(exe);
            let (devs, e_err) = if vulkan_loader {
                match speech_core::enumerate_speech_devices(exe) {
                    Ok(d) => (d, None),
                    Err(e) => (Vec::new(), Some(e)),
                }
            } else {
                (Vec::new(), None)
            };
            (ver, devs, models, e_err)
        } else {
            (None, Vec::new(), Vec::new(), None)
        };

        let has_vulkan_gpu = devices
            .iter()
            .any(|d| d.kind.eq_ignore_ascii_case("gpu") || d.kind.eq_ignore_ascii_case("igpu"));
        let vulkan_available = vulkan_loader && (exe_opt.is_none() || has_vulkan_gpu);
        let selected_dev =
            speech_core::select_best_speech_device(&devices, preferred_device.as_deref());
        let recommended_device = selected_dev.as_ref().map(|d| d.name.clone());

        let vulkan_warning = if !vulkan_loader {
            Some(
                "Vulkan ランタイム（vulkan-1.dll）が見つかりません。内蔵 speech.cpp を利用するには GPU ドライバを更新してください。CPU のみ／VOICEVOX をお使いの場合は、下の「外部ブリッジ互換（LocalTTSBridge）」へ切り替えてご利用ください。"
                    .to_string(),
            )
        } else if exe_opt.is_some() && !has_vulkan_gpu {
            Some(format!(
                "Vulkan 対応 GPU が検出されませんでした{}。CPU のみでは合成が遅いため、GPU ドライバの更新、または「外部ブリッジ互換（LocalTTSBridge：VOICEVOX 等）」への切り替えをおすすめします。",
                enum_err.map(|e| format!("（{}）", e)).unwrap_or_default()
            ))
        } else {
            None
        };

        let voices_dir = speech_core::profile_voices_dir();
        let voice_entries = speech_core::list_voice_entries();
        let voices: Vec<String> = voice_entries.iter().map(|e| e.name.clone()).collect();
        let legacy_voices: Vec<String> = speech_core::list_legacy_bridge_wav_voices()
            .into_iter()
            .map(|(name, _)| name)
            .collect();

        let (host_running, host_status, protocol_mismatch_error) =
            match speech_host::client_get_status_if_running() {
                Ok(Some(st)) => (true, Some(st), None),
                Ok(None) => (false, None, None),
                Err(e) => (false, None, Some(e)),
            };

        let normalized_model = speech_core::validate_and_normalize_speech_model(
            selected_model
                .as_deref()
                .or_else(|| host_status.as_ref().map(|s| s.model.as_str())),
        )
        .unwrap_or_else(|_| speech_core::DEFAULT_SPEECH_MODEL.to_string());
        let vram_required_mib = speech_core::required_vram_mib_for_model(&normalized_model);
        let (vram_free_mib, vram_total_mib) =
            speech_core::query_live_gpu_vram_mib(selected_dev.as_ref());
        let local_tts_bridge_running = speech_core::is_local_tts_bridge_running();
        let loaded_model = host_status
            .as_ref()
            .filter(|s| s.worker_state == "ready")
            .map(|s| s.model.as_str());
        let vram_warning = if vulkan_warning.is_none() {
            speech_core::evaluate_speech_vram_warning(
                &normalized_model,
                vram_free_mib,
                vram_total_mib,
                local_tts_bridge_running,
                loaded_model,
            )
        } else {
            None
        };

        let voice_design_model_fetched = fetched_models
            .iter()
            .any(|m| m == speech_core::VOICE_DESIGN_SPEECH_MODEL);

        Ok(SpeechCppEnvironmentInfo {
            binary_installed: exe_opt.is_some(),
            binary_path: exe_opt.map(|p| p.to_string_lossy().to_string()),
            binary_version,
            pinned_version: speech_core::SPEECH_CPP_PINNED_VERSION.to_string(),
            vulkan_available,
            devices,
            recommended_device,
            fetched_models,
            voice_design_model: speech_core::VOICE_DESIGN_SPEECH_MODEL.to_string(),
            voice_design_model_fetched,
            voices,
            voice_entries,
            voices_dir: voices_dir.to_string_lossy().to_string(),
            legacy_voices,
            host_running,
            host_status,
            protocol_mismatch_error,
            vulkan_warning,
            vram_free_mib,
            vram_total_mib,
            vram_required_mib,
            local_tts_bridge_running,
            vram_warning,
        })
    })
    .await
    .map_err(|e| format!("speech.cpp 環境取得タスク失敗: {}", e))?
}

#[tauri::command]
async fn setup_speech_cpp(
    app: AppHandle,
    model: Option<String>,
    device: Option<String>,
) -> Result<SpeechCppSetupResult, String> {
    let normalized_model = speech_core::validate_and_normalize_speech_model(model.as_deref())?;
    let cancel_flag = speech_setup_cancel_flag();
    cancel_flag.store(false, Ordering::Release);

    let app_clone = app.clone();
    tokio::task::spawn_blocking(move || {
        let emit_progress = |stage: &str, percent: u8, message: &str| {
            let _ = app_clone.emit(
                "speech-setup-progress",
                serde_json::json!({
                    "stage": stage,
                    "percent": percent,
                    "message": message,
                }),
            );
        };

        emit_progress("init", 5, "speech.cpp 導入環境を確認中...");
        let exe_path = if let Some(existing) = speech_core::resolve_speech_exe_path() {
            emit_progress("binary", 100, "既存の speech.exe を検出しました");
            existing
        } else {
            speech_core::download_and_install_pinned_speech_binary(
                &cancel_flag,
                |stage, pct, msg| emit_progress(stage, pct, msg),
            )?
        };

        let fetched = speech_core::query_fetched_speech_models(&exe_path);
        if fetched.iter().any(|m| m == &normalized_model) {
            emit_progress("model", 100, &format!("モデル {} は取得済みです", normalized_model));
        } else {
            speech_core::pull_speech_model_with_cancel(
                &exe_path,
                &normalized_model,
                &cancel_flag,
                |stage, pct, msg| emit_progress(stage, pct, msg),
            )?;
        }

        let devices = speech_core::enumerate_speech_devices(&exe_path).unwrap_or_default();
        let recommended_device =
            speech_core::select_best_speech_device(&devices, device.as_deref()).map(|d| d.name);

        let _ = speech_host::client_reconfigure_if_running(
            Some(normalized_model.clone()),
            device.clone(),
        );

        emit_progress("done", 100, "speech.cpp のセットアップが完了しました");
        Ok(SpeechCppSetupResult {
            ok: true,
            binary_path: exe_path.to_string_lossy().to_string(),
            model: normalized_model,
            devices,
            recommended_device,
            message: "speech.cpp のセットアップが完了しました".to_string(),
        })
    })
    .await
    .map_err(|e| format!("speech.cpp セットアップタスク失敗: {}", e))?
}

#[tauri::command]
fn cancel_speech_cpp_setup() -> Result<bool, String> {
    speech_setup_cancel_flag().store(true, Ordering::Release);
    Ok(true)
}

#[tauri::command]
async fn import_legacy_tts_voices(
    model: Option<String>,
) -> Result<ImportLegacyVoicesResult, String> {
    let normalized_model = speech_core::validate_and_normalize_speech_model(model.as_deref())?;
    tokio::task::spawn_blocking(move || {
        let exe = speech_core::resolve_speech_exe_path().ok_or_else(|| {
            "speech.cpp バイナリが未導入です。先に「speech.cpp をセットアップ」を実行してください。"
                .to_string()
        })?;
        let dest_dir = speech_core::profile_voices_dir();
        let legacy = speech_core::list_legacy_bridge_wav_voices();
        let mut imported = Vec::new();
        let mut skipped = Vec::new();
        let mut failed = Vec::new();

        for (name, wav_path) in legacy {
            // プロファイル専用・共有フォルダのいずれかに同名があればスキップ（重複取り込み防止）
            if speech_core::resolve_voice(&name).is_some() {
                skipped.push(name);
                continue;
            }
            match speech_core::convert_wav_to_voice_gguf(
                &exe,
                &normalized_model,
                &name,
                &wav_path,
                &dest_dir,
            ) {
                Ok(_) => {
                    register_voice_with_host(&name);
                    imported.push(name);
                }
                Err(e) => {
                    failed.push(format!("{}: {}", name, e));
                }
            }
        }

        Ok(ImportLegacyVoicesResult {
            imported,
            skipped,
            failed,
        })
    })
    .await
    .map_err(|e| format!("旧参照音声インポート失敗: {}", e))?
}

#[tauri::command]
async fn import_speech_voice_file(
    voice_name: String,
    file_data_base64: String,
    model: Option<String>,
) -> Result<String, String> {
    let normalized_model = speech_core::validate_and_normalize_speech_model(model.as_deref())?;
    tokio::task::spawn_blocking(move || {
        let clean_name: String = voice_name
            .trim()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if clean_name.is_empty() || clean_name.eq_ignore_ascii_case("none") {
            return Err("音声名は英数字・ハイフン・アンダースコアで指定してください（none 不可）".to_string());
        }
        let raw_b64 = file_data_base64
            .split_once(",")
            .map(|(_, b)| b)
            .unwrap_or(&file_data_base64);
        let bytes = BASE64_STANDARD
            .decode(raw_b64.trim())
            .map_err(|e| format!("音声データのデコードに失敗しました: {}", e))?;
        if bytes.len() < 44 || bytes.len() > 30 * 1024 * 1024 {
            return Err("音声ファイルサイズが不正です（WAV 形式・30MB 以下）".to_string());
        }

        let dest_dir = speech_core::profile_voices_dir();
        fs::create_dir_all(&dest_dir)
            .map_err(|e| format!("音声保存フォルダの作成に失敗しました: {}", e))?;

        let tmp_wav = std::env::temp_dir().join(format!(
            "mascot_voice_import_{}.wav",
            uuid::Uuid::new_v4().simple()
        ));
        fs::write(&tmp_wav, &bytes)
            .map_err(|e| format!("一時 WAV ファイルの保存に失敗しました: {}", e))?;

        let result = if let Some(exe) = speech_core::resolve_speech_exe_path() {
            match speech_core::convert_wav_to_voice_gguf(
                &exe,
                &normalized_model,
                &clean_name,
                &tmp_wav,
                &dest_dir,
            ) {
                Ok(_) => {
                    register_voice_with_host(&clean_name);
                    Ok(clean_name.clone())
                }
                Err(e) => Err(e),
            }
        } else {
            let wav_dest = dest_dir.join(format!("{}.wav", clean_name));
            fs::copy(&tmp_wav, &wav_dest)
                .map_err(|e| format!("WAV ファイルのコピーに失敗しました: {}", e))?;
            Ok(clean_name.clone())
        };

        let _ = fs::remove_file(&tmp_wav);
        result
    })
    .await
    .map_err(|e| format!("参照音声ファイル取り込み失敗: {}", e))?
}

/// 設定上の参照音声名を、speech worker へ渡す voice ID とファイルパスへ解決する (Issue #122)。
/// プロファイル専用フォルダを優先し、無ければ旧共有フォルダを参照する。解決できない名前はそのまま返す（ホスト側が none へ縮退）。
pub(crate) fn resolve_request_voice(voice: Option<String>) -> (Option<String>, Option<String>) {
    let Some(name) = voice
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return (voice, None);
    };
    if name.eq_ignore_ascii_case("none") {
        return (Some(name), None);
    }
    match speech_core::resolve_voice(&name) {
        Some(rv) => (
            Some(rv.worker_id),
            Some(rv.path.to_string_lossy().to_string()),
        ),
        None => (Some(name), None),
    }
}

/// 稼働中の共有ホストへ参照音声を先読み登録する（失敗しても発話時に遅延登録されるため無視）。
fn register_voice_with_host(name: &str) {
    if let Some(rv) = speech_core::resolve_voice(name) {
        let _ = speech_host::client_add_voice_if_running(&rv.worker_id, &rv.path);
    }
}

const VOICE_CREATOR_MAX_VOICE_CAPTION_CHARS: usize = 200;
const VOICE_CREATOR_MAX_INSTRUCTIONS_CHARS: usize = 200;
const VOICE_CREATOR_MAX_MATERIAL_CHARS: usize = 300;

static VOICE_DESIGN_SETUP_CANCEL_FLAG: OnceLock<std::sync::Arc<AtomicBool>> = OnceLock::new();

fn voice_design_setup_cancel_flag() -> std::sync::Arc<AtomicBool> {
    VOICE_DESIGN_SETUP_CANCEL_FLAG
        .get_or_init(|| std::sync::Arc::new(AtomicBool::new(false)))
        .clone()
}

#[derive(Serialize, Clone, Debug)]
struct ReferenceVoiceTake {
    seed: u64,
    wav_data_url: String,
    duration_sec: f64,
    model_name: String,
    estimated_f0_hz: Option<f64>,
}

#[derive(Serialize, Clone, Debug)]
struct SavedReferenceVoice {
    name: String,
    scope: speech_core::VoiceScope,
}

/// 声質設計用モデル（`irodori-tts-v5:q8_0`・約 1.66 GB）をオンデマンド取得する (Issue #122)。
#[tauri::command]
async fn setup_voice_design_model(app: AppHandle) -> Result<String, String> {
    let cancel_flag = voice_design_setup_cancel_flag();
    cancel_flag.store(false, Ordering::Release);
    let app_clone = app.clone();

    tokio::task::spawn_blocking(move || {
        let emit_progress = |stage: &str, percent: u8, message: &str| {
            let _ = app_clone.emit(
                "voice-design-setup-progress",
                serde_json::json!({
                    "stage": stage,
                    "percent": percent,
                    "message": message,
                }),
            );
        };
        let exe_path = speech_core::resolve_speech_exe_path().ok_or_else(|| {
            "speech.cpp バイナリが未導入です。先に上の「speech.cpp ＆ モデルをセットアップ」を完了してください。"
                .to_string()
        })?;
        let fetched = speech_core::query_fetched_speech_models(&exe_path);
        if fetched
            .iter()
            .any(|m| m == speech_core::VOICE_DESIGN_SPEECH_MODEL)
        {
            emit_progress(
                "done",
                100,
                "声質設計モデル（irodori-tts-v5:q8_0）は取得済みです",
            );
            return Ok(speech_core::VOICE_DESIGN_SPEECH_MODEL.to_string());
        }
        speech_core::pull_speech_model_with_cancel(
            &exe_path,
            speech_core::VOICE_DESIGN_SPEECH_MODEL,
            &cancel_flag,
            |stage, pct, msg| emit_progress(stage, pct, msg),
        )?;
        emit_progress(
            "done",
            100,
            "声質設計モデル（irodori-tts-v5:q8_0）の取得が完了しました",
        );
        Ok(speech_core::VOICE_DESIGN_SPEECH_MODEL.to_string())
    })
    .await
    .map_err(|e| format!("声質設計モデル取得タスク失敗: {}", e))?
}

#[tauri::command]
fn cancel_voice_design_model_setup() -> Result<bool, String> {
    voice_design_setup_cancel_flag().store(true, Ordering::Release);
    Ok(true)
}

/// 声質設計用モデル（`irodori-tts-v5:q8_0`）を削除して 1.66 GB のディスク容量を解放する。
/// 作成済みの参照音声（`.voice.gguf` / `.wav`）はそのまま残る。
#[tauri::command]
async fn remove_voice_design_model() -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let exe_path = speech_core::resolve_speech_exe_path().ok_or_else(|| {
            "speech.cpp バイナリが見つかりません。".to_string()
        })?;
        // 共有ホストが声質設計モデルをロード中なら先にアンロードしてファイルロックを解放する
        let _ = speech_host::client_finish_voice_design_if_running();
        speech_core::remove_speech_model(&exe_path, speech_core::VOICE_DESIGN_SPEECH_MODEL)?;
        Ok(true)
    })
    .await
    .map_err(|e| format!("声質設計モデル削除タスク失敗: {}", e))?
}

/// 参照音声作成用の 1 テイクを共有ホストの `irodori-tts-v5:q8_0`（一時切替）で生成する (Issue #122)。
/// `voice_caption`（声質設計）と任意 `instructions`（話し方スタイル）を分離して渡す。
#[tauri::command]
async fn generate_reference_voice_take(
    request_id: String,
    voice_caption: String,
    instructions: Option<String>,
    material_text: String,
    seed: u64,
    speech_model: Option<String>,
    speech_device: Option<String>,
) -> Result<Option<ReferenceVoiceTake>, String> {
    let vc = voice_caption.trim().to_string();
    if vc.is_empty() {
        return Err("作りたい声の説明（声質）を入力してください。".to_string());
    }
    if vc.chars().count() > VOICE_CREATOR_MAX_VOICE_CAPTION_CHARS {
        return Err(format!(
            "作りたい声の説明は {} 文字以内にしてください。",
            VOICE_CREATOR_MAX_VOICE_CAPTION_CHARS
        ));
    }
    let material = material_text.trim().to_string();
    if material.is_empty() {
        return Err("生成用の素材文を入力してください。".to_string());
    }
    if material.chars().count() > VOICE_CREATOR_MAX_MATERIAL_CHARS {
        return Err(format!(
            "素材文は {} 文字以内にしてください。",
            VOICE_CREATOR_MAX_MATERIAL_CHARS
        ));
    }
    let inst = instructions.unwrap_or_default().trim().to_string();
    if inst.chars().count() > VOICE_CREATOR_MAX_INSTRUCTIONS_CHARS {
        return Err(format!(
            "話し方の指示は {} 文字以内にしてください。",
            VOICE_CREATOR_MAX_INSTRUCTIONS_CHARS
        ));
    }
    let clean_request_id = request_id.trim().to_string();
    let used_seed = seed.min(speech_core::MAX_SYNTH_SEED);
    speech_core::append_voice_design_trace(
        "tauri_cmd",
        &format!(
            "provider={}, req_id={}, seed={}, voice_caption={:?}, instructions={:?}, material_chars={}, speech_model={:?}, speech_device={:?}",
            provider::current_provider().key,
            clean_request_id,
            used_seed,
            vc,
            if inst.is_empty() { None } else { Some(inst.as_str()) },
            material.chars().count(),
            speech_model,
            speech_device
        ),
    );
    let req = speech_core::VoiceDesignTakeRequest {
        request_id: Some(clean_request_id).filter(|s| !s.is_empty()),
        client_id: format!("{}-voice-creator", provider::current_provider().key),
        text: material,
        voice_caption: vc,
        instructions: if inst.is_empty() { None } else { Some(inst) },
        seed: Some(used_seed),
        max_wait_sec: Some(120.0),
    };

    let wav_with_model = tokio::task::spawn_blocking(move || {
        // 自動ダウンロードは行わず、声質設計モデル取得済みを事前確認する
        let exe = speech_core::resolve_speech_exe_path().ok_or_else(|| {
            "speech.cpp バイナリが未導入です。先にセットアップを完了してください。".to_string()
        })?;
        let fetched = speech_core::query_fetched_speech_models(&exe);
        if !fetched
            .iter()
            .any(|m| m == speech_core::VOICE_DESIGN_SPEECH_MODEL)
        {
            return Err(
                "声質設計モデル（irodori-tts-v5:q8_0・約 1.66 GB）が未取得です。先に「声質設計モデルを取得」を押してください。"
                    .to_string(),
            );
        }
        speech_host::client_synthesize_voice_design_take(
            &req,
            speech_model.as_deref(),
            speech_device.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("参照音声テイク生成タスク失敗: {}", e))??;

    let Some((wav_bytes, model_name_opt)) = wav_with_model else {
        return Ok(None);
    };
    let duration_sec = speech_core::wav_duration_sec(&wav_bytes).unwrap_or(0.0);
    let estimated_f0_hz = speech_core::estimate_wav_median_f0_hz(&wav_bytes)
        .map(|v| (v * 10.0).round() / 10.0);
    let model_name = model_name_opt.unwrap_or_else(|| speech_core::VOICE_DESIGN_SPEECH_MODEL.to_string());
    Ok(Some(ReferenceVoiceTake {
        seed: used_seed,
        wav_data_url: format!("data:audio/wav;base64,{}", BASE64_STANDARD.encode(&wav_bytes)),
        duration_sec,
        model_name,
        estimated_f0_hz,
    }))
}

/// 声質設計の一時切替を終了し、共有ホストを高速な通常モデル（`irodori-tts-v5-mf`）へ戻す。
#[tauri::command]
async fn finish_reference_voice_session() -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let _ = speech_host::client_finish_voice_design_if_running();
        Ok(true)
    })
    .await
    .map_err(|e| format!("通常モデル復帰タスク失敗: {}", e))?
}

/// 参照音声テイク生成のキャンセル（リクエスト ID 指定のみ。通常発話は巻き込まない）。
#[tauri::command]
async fn cancel_reference_voice_take(request_id: String) -> Result<Vec<String>, String> {
    let req = speech_core::CancelRequest {
        request_id: Some(request_id),
        client_id: None,
    };
    tokio::task::spawn_blocking(move || speech_host::client_cancel(&req))
        .await
        .map_err(|e| format!("参照音声テイク生成のキャンセル失敗: {}", e))?
}

fn profile_voice_exists(name: &str) -> bool {
    speech_core::list_shared_voices_in_dir(&speech_core::profile_voices_dir())
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case(name))
}

/// このマスコット専用フォルダに同名の参照音声が既にあるか（上書き確認用）。
#[tauri::command]
fn reference_voice_exists(name: String) -> Result<bool, String> {
    let clean = speech_core::validate_reference_voice_name(&name)?;
    Ok(profile_voice_exists(&clean))
}

/// 選択したテイクをこのマスコット専用の参照音声として保存する（WAV 保存＋`.voice.gguf` 変換＋ホスト先読み登録）。
#[tauri::command]
async fn save_created_reference_voice(
    name: String,
    wav_data_url: String,
    overwrite: bool,
    model: Option<String>,
) -> Result<SavedReferenceVoice, String> {
    let clean_name = speech_core::validate_reference_voice_name(&name)?;
    let normalized_model = speech_core::validate_and_normalize_speech_model(model.as_deref())?;
    tokio::task::spawn_blocking(move || {
        let existed = profile_voice_exists(&clean_name);
        if existed && !overwrite {
            return Err(format!("VOICE_EXISTS: 参照音声 '{}' は既に存在します。", clean_name));
        }
        let raw_b64 = wav_data_url
            .split_once(',')
            .map(|(_, b)| b)
            .unwrap_or(&wav_data_url);
        let bytes = BASE64_STANDARD
            .decode(raw_b64.trim())
            .map_err(|e| format!("音声データのデコードに失敗しました: {}", e))?;
        if bytes.len() < 44 || bytes.len() > 30 * 1024 * 1024 {
            return Err("音声データのサイズが不正です（WAV 形式・30MB 以下）".to_string());
        }
        match speech_core::wav_duration_sec(&bytes) {
            Some(d) if (0.5..=60.0).contains(&d) => {}
            _ => return Err("音声の長さが不正です（0.5〜60 秒の WAV が必要です）".to_string()),
        }
        let exe = speech_core::resolve_speech_exe_path().ok_or_else(|| {
            "speech.cpp バイナリが未導入です。先に「speech.cpp をセットアップ」を実行してください。"
                .to_string()
        })?;

        let dest_dir = speech_core::profile_voices_dir();
        fs::create_dir_all(&dest_dir)
            .map_err(|e| format!("音声保存フォルダの作成に失敗しました: {}", e))?;
        let wav_path = dest_dir.join(format!("{}.wav", clean_name));
        let gguf_path = dest_dir.join(format!("{}.voice.gguf", clean_name));
        if existed {
            let _ = fs::remove_file(&gguf_path);
        }
        fs::write(&wav_path, &bytes)
            .map_err(|e| format!("参照音声 WAV の保存に失敗しました: {}", e))?;
        if let Err(e) = speech_core::convert_wav_to_voice_gguf(
            &exe,
            &normalized_model,
            &clean_name,
            &wav_path,
            &dest_dir,
        ) {
            if !existed {
                let _ = fs::remove_file(&wav_path);
            }
            return Err(e);
        }
        register_voice_with_host(&clean_name);
        Ok(SavedReferenceVoice {
            name: clean_name,
            scope: speech_core::VoiceScope::Profile,
        })
    })
    .await
    .map_err(|e| format!("参照音声の保存タスク失敗: {}", e))?
}

#[tauri::command]
async fn cancel_speech_tts(request_id: Option<String>) -> Result<Vec<String>, String> {
    let client_id = provider::current_provider().key.to_string();
    let req = speech_core::CancelRequest {
        request_id,
        client_id: Some(client_id),
    };
    tokio::task::spawn_blocking(move || speech_host::client_cancel(&req))
        .await
        .map_err(|e| format!("speech.cpp キャンセル失敗: {}", e))?
}

#[tauri::command]
async fn reconfigure_speech_host(
    model: Option<String>,
    device: Option<String>,
) -> Result<Option<speech_core::SpeechHostStatus>, String> {
    if let Some(ref m) = model {
        speech_core::validate_and_normalize_speech_model(Some(m))?;
    }
    tokio::task::spawn_blocking(move || speech_host::client_reconfigure_if_running(model, device))
        .await
        .map_err(|e| format!("speech-host 再構成タスク失敗: {}", e))?
}

#[tauri::command]
fn open_speech_voices_dir() -> Result<(), String> {
    let dir = speech_core::profile_voices_dir();
    let _ = fs::create_dir_all(&dir);
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map_err(|e| format!("参照音声フォルダを開けません: {}", e))?;
    }
    Ok(())
}

#[tauri::command]
fn acquire_stt_recording_lock() -> Result<bool, String> {
    ipc_sync::try_acquire_stt_recording_lock().map(|_| true)
}

#[tauri::command]
fn release_stt_recording_lock() -> Result<bool, String> {
    ipc_sync::release_stt_recording_lock();
    Ok(true)
}

#[tauri::command]
fn try_claim_monologue_bubble_turn(
    display_ms: Option<i64>,
    cooldown_ms: Option<i64>,
    enabled: Option<bool>,
) -> Result<bool, String> {
    if enabled == Some(false) {
        return Ok(true);
    }
    let key = provider::current_provider().key;
    Ok(ipc_sync::try_claim_monologue_bubble_turn(
        key,
        display_ms.unwrap_or(6000),
        cooldown_ms,
    ))
}

const STT_DEFAULT_TIMEOUT_SEC: u64 = 30;
const STT_MIN_TIMEOUT_SEC: u64 = 5;
const STT_MAX_TIMEOUT_SEC: u64 = 120;
const STT_MAX_WAV_BYTES: usize = 20 * 1024 * 1024;
const STT_HTTP_MARKER: &str = "\n__STT_HTTP_CODE__:";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SttHealthResponse {
    pub state: String, // "ready" | "starting" | "offline" | "error"
    pub http_status: u16,
    pub model: Option<String>,
    pub device: Option<String>,
    pub compute_type: Option<String>,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SttTranscribeResponse {
    pub text: String,
    pub language: String,
    pub duration_sec: Option<f64>,
}

fn normalize_stt_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("STT endpoint URL is empty".to_string());
    }
    let mut parsed = tauri::Url::parse(trimmed)
        .map_err(|e| format!("Invalid STT endpoint URL: {}", e))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(format!(
                "Unsupported STT endpoint URL scheme: {}",
                other
            ));
        }
    }
    if parsed.host_str().is_none() {
        return Err("STT endpoint URL must include a host".to_string());
    }
    let path = parsed.path().trim_end_matches('/').to_string();
    let base_path = if let Some(stripped) = path.strip_suffix("/stt") {
        stripped.to_string()
    } else if let Some(stripped) = path.strip_suffix("/health") {
        stripped.to_string()
    } else {
        path
    };
    parsed.set_path(&base_path);
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok(parsed.to_string().trim_end_matches('/').to_string())
}

fn clamp_stt_timeout_sec(timeout_sec: Option<u64>) -> u64 {
    timeout_sec
        .unwrap_or(STT_DEFAULT_TIMEOUT_SEC)
        .clamp(STT_MIN_TIMEOUT_SEC, STT_MAX_TIMEOUT_SEC)
}

fn validate_wav_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 44 {
        return Err("録音データが短すぎるか不正な WAV 形式です".to_string());
    }
    if bytes.len() > STT_MAX_WAV_BYTES {
        return Err("録音データのサイズが上限 (20MB) を超えています".to_string());
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("WAV ヘッダ (RIFF/WAVE) が不正です".to_string());
    }
    Ok(())
}

fn split_curl_body_and_code(stdout: &[u8]) -> (String, u16) {
    let text = String::from_utf8_lossy(stdout);
    if let Some(pos) = text.rfind(STT_HTTP_MARKER) {
        let body = text[..pos].trim().to_string();
        let code_str = text[pos + STT_HTTP_MARKER.len()..].trim();
        let code = code_str.parse::<u16>().unwrap_or(0);
        return (body, code);
    }
    (text.trim().to_string(), 0)
}

fn parse_stt_health_response(http_code: u16, body: &str) -> SttHealthResponse {
    let parsed_json = serde_json::from_str::<serde_json::Value>(body).ok();
    let model = parsed_json
        .as_ref()
        .and_then(|v| v.get("model"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let device = parsed_json
        .as_ref()
        .and_then(|v| v.get("device"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let compute_type = parsed_json
        .as_ref()
        .and_then(|v| v.get("compute_type"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    if http_code == 200 {
        let status_ok = parsed_json
            .as_ref()
            .and_then(|v| v.get("status"))
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("ok") || s.eq_ignore_ascii_case("ready"))
            .unwrap_or(false);
        if status_ok {
            let detail = match (&model, &device) {
                (Some(m), Some(d)) => format!("稼働中 (model: {}, device: {})", m, d),
                _ => "稼働中".to_string(),
            };
            return SttHealthResponse {
                state: "ready".to_string(),
                http_status: 200,
                model,
                device,
                compute_type,
                message: detail,
            };
        }
        return SttHealthResponse {
            state: "error".to_string(),
            http_status: 200,
            model,
            device,
            compute_type,
            message: "別サービスが応答しています（STTBridge の応答形式ではありません）".to_string(),
        };
    }

    if http_code == 503 {
        let phase = parsed_json
            .as_ref()
            .and_then(|v| v.get("state"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let message = match phase {
            "downloading" => "起動中（音声認識モデルをダウンロード中です。初回は約480MBのため数分かかります）".to_string(),
            "loading" => "起動中（音声認識モデルを読み込み中です）".to_string(),
            "warming_up" => "起動中（ウォームアップ中です。完了まで約60秒ほどお待ちください）".to_string(),
            _ => "起動中（モデル読み込みまたはウォームアップ中です。約1分後に再検出してください）".to_string(),
        };
        return SttHealthResponse {
            state: "starting".to_string(),
            http_status: 503,
            model,
            device,
            compute_type,
            message,
        };
    }

    if http_code == 0 {
        return SttHealthResponse {
            state: "offline".to_string(),
            http_status: 0,
            model: None,
            device: None,
            compute_type: None,
            message: "未検出（LocalSTTBridge が応答していません）".to_string(),
        };
    }

    SttHealthResponse {
        state: "error".to_string(),
        http_status: http_code,
        model,
        device,
        compute_type,
        message: format!("エラー応答 (HTTP {})", http_code),
    }
}

fn parse_stt_transcribe_response(
    http_code: u16,
    body: &str,
) -> Result<SttTranscribeResponse, String> {
    if http_code == 200 {
        let val: serde_json::Value = serde_json::from_str(body)
            .map_err(|e| format!("STTBridge の応答 JSON 解析に失敗しました: {}", e))?;
        let text = val
            .get("text")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let language = val
            .get("language")
            .and_then(|v| v.as_str())
            .unwrap_or("ja")
            .to_string();
        let duration_sec = val.get("duration_sec").and_then(|v| v.as_f64());
        return Ok(SttTranscribeResponse {
            text,
            language,
            duration_sec,
        });
    }

    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .or_else(|| v.get("detail"))
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| body.trim().to_string());

    if http_code == 503 {
        return Err("STTBridge が起動準備中（ウォームアップ中）です。しばらく待ってから再試行してください。".to_string());
    }
    if http_code == 400 {
        return Err(if detail.is_empty() {
            "音声データ形式エラー (HTTP 400)".to_string()
        } else {
            format!("音声データエラー: {}", detail)
        });
    }
    Err(if detail.is_empty() {
        format!("STTBridge 認識エラー (HTTP {})", http_code)
    } else {
        format!("STTBridge 認識エラー (HTTP {}): {}", http_code, detail)
    })
}

fn spawn_curl_with_no_window(args: &[String]) -> Result<std::process::Child, String> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("curl.exe");
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.spawn()
        .map_err(|e| format!("Failed to spawn curl.exe for STT: {}", e))
}

fn fetch_stt_health(base_url: &str, timeout_sec: u64) -> SttHealthResponse {
    let health_url = format!("{}/health", base_url);
    let max_t = timeout_sec.min(10).max(3).to_string();
    let args = vec![
        "-sS".to_string(),
        "--connect-timeout".to_string(),
        "3".to_string(),
        "--max-time".to_string(),
        max_t,
        "-w".to_string(),
        format!("{}{}", STT_HTTP_MARKER, "%{http_code}"),
        health_url,
    ];
    let child = match spawn_curl_with_no_window(&args) {
        Ok(c) => c,
        Err(e) => {
            return SttHealthResponse {
                state: "error".to_string(),
                http_status: 0,
                model: None,
                device: None,
                compute_type: None,
                message: e,
            };
        }
    };
    match child.wait_with_output() {
        Ok(output) => {
            let (body, code) = split_curl_body_and_code(&output.stdout);
            if code == 0 {
                return SttHealthResponse {
                    state: "offline".to_string(),
                    http_status: 0,
                    model: None,
                    device: None,
                    compute_type: None,
                    message: "未接続（STTBridge が未起動または未導入です）".to_string(),
                };
            }
            parse_stt_health_response(code, &body)
        }
        Err(e) => SttHealthResponse {
            state: "error".to_string(),
            http_status: 0,
            model: None,
            device: None,
            compute_type: None,
            message: format!("接続確認に失敗しました: {}", e),
        },
    }
}

fn post_stt_wav_bytes(
    base_url: &str,
    wav_bytes: &[u8],
    timeout_sec: u64,
) -> Result<SttTranscribeResponse, String> {
    use std::io::Write;
    let stt_url = format!("{}/stt", base_url);
    let args = vec![
        "-sS".to_string(),
        "--connect-timeout".to_string(),
        "3".to_string(),
        "--max-time".to_string(),
        timeout_sec.to_string(),
        "-X".to_string(),
        "POST".to_string(),
        "-H".to_string(),
        "Content-Type: audio/wav".to_string(),
        "--data-binary".to_string(),
        "@-".to_string(),
        "-w".to_string(),
        format!("{}{}", STT_HTTP_MARKER, "%{http_code}"),
        stt_url,
    ];

    let mut child = spawn_curl_with_no_window(&args)?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(wav_bytes)
            .map_err(|e| format!("音声データの送信に失敗しました: {}", e))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("STTBridge 応答待機に失敗しました: {}", e))?;

    let (body, code) = split_curl_body_and_code(&output.stdout);
    if code == 0 {
        let stderr_msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr_msg.to_ascii_lowercase().contains("timed out")
            || stderr_msg.contains("28")
        {
            return Err(format!(
                "STTBridge への認識リクエストがタイムアウトしました（{}秒）",
                timeout_sec
            ));
        }
        return Err("STTBridge に接続できませんでした（未起動または URL 不正の可能性があります）".to_string());
    }

    parse_stt_transcribe_response(code, &body)
}

#[tauri::command]
async fn check_stt_bridge_health(
    endpoint_url: String,
    timeout_sec: Option<u64>,
) -> Result<SttHealthResponse, String> {
    let base_url = normalize_stt_base_url(&endpoint_url)?;
    let timeout = clamp_stt_timeout_sec(timeout_sec);
    tokio::task::spawn_blocking(move || fetch_stt_health(&base_url, timeout))
        .await
        .map_err(|e| format!("STT health task failed: {}", e))
}

#[tauri::command]
async fn transcribe_stt_audio(
    wav_base64: String,
    endpoint_url: String,
    timeout_sec: Option<u64>,
) -> Result<SttTranscribeResponse, String> {
    let base_url = normalize_stt_base_url(&endpoint_url)?;
    let timeout = clamp_stt_timeout_sec(timeout_sec);
    let clean_b64 = wav_base64
        .trim()
        .strip_prefix("data:audio/wav;base64,")
        .unwrap_or(wav_base64.trim());
    let wav_bytes = BASE64_STANDARD
        .decode(clean_b64)
        .map_err(|e| format!("WAV Base64 デコードに失敗しました: {}", e))?;
    validate_wav_bytes(&wav_bytes)?;

    tokio::task::spawn_blocking(move || post_stt_wav_bytes(&base_url, &wav_bytes, timeout))
        .await
        .map_err(|e| format!("STT worker task failed: {}", e))?
}

#[tauri::command]
fn get_mcp_status(app: AppHandle) -> Result<mcp_server::McpServerStatus, String> {
    Ok(mcp_server::get_status(&app))
}

#[tauri::command]
async fn update_mcp_config(
    app: AppHandle,
    enabled: bool,
    port: u16,
    stage_bridge_enabled: Option<bool>,
) -> Result<mcp_server::McpServerStatus, String> {
    if port < 1024 {
        return Err("ポート番号は 1024〜65535 の範囲で指定してください。".to_string());
    }
    let current = load_config_internal(&app);
    let token = if enabled
        && current
            .mcp_auth_token
            .as_deref()
            .map(|t| t.trim().is_empty())
            .unwrap_or(true)
    {
        mcp_server::generate_auth_token()
    } else {
        current.mcp_auth_token.unwrap_or_default()
    };

    let updated = update_config_internal(&app, |cfg| {
        cfg.mcp_enabled = enabled;
        cfg.mcp_port = port;
        if let Some(sb) = stage_bridge_enabled {
            cfg.stage_bridge_enabled = sb;
        }
        if !token.is_empty() {
            cfg.mcp_auth_token = Some(token.clone());
        }
    });

    if !updated.mcp_enabled || !updated.stage_bridge_enabled {
        stage_bridge::force_exit_stage_participation(&app, "stage_bridge_disabled");
    }

    Ok(mcp_server::apply_config(
        &app,
        updated.mcp_enabled,
        updated.mcp_port,
        updated.mcp_auth_token,
    )
    .await)
}

#[tauri::command]
fn get_stage_participation_status() -> bool {
    stage_bridge::is_stage_participating()
}

#[tauri::command]
fn export_stage_manifest(app: AppHandle) -> Result<String, String> {
    stage_bridge::export_stage_manifest_to_downloads(&app)
}

#[tauri::command]
async fn regenerate_mcp_token(app: AppHandle) -> Result<mcp_server::McpServerStatus, String> {
    let new_token = mcp_server::generate_auth_token();
    let updated = update_config_internal(&app, |cfg| {
        cfg.mcp_auth_token = Some(new_token.clone());
    });

    Ok(mcp_server::apply_config(
        &app,
        updated.mcp_enabled,
        updated.mcp_port,
        updated.mcp_auth_token,
    )
    .await)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AutostartReconcilePlan {
    desired_enabled: bool,
    should_save_config: bool,
    should_apply_os: bool,
}

fn plan_autostart_reconciliation(saved: Option<bool>, os_enabled: bool) -> AutostartReconcilePlan {
    match saved {
        None => AutostartReconcilePlan {
            desired_enabled: os_enabled,
            should_save_config: true,
            should_apply_os: false,
        },
        Some(desired) => AutostartReconcilePlan {
            desired_enabled: desired,
            should_save_config: false,
            should_apply_os: desired != os_enabled,
        },
    }
}

fn current_provider_autostart_is_enabled(app: &AppHandle) -> bool {
    let spec = provider::current_provider();
    if spec.id == provider::ProviderId::Muse {
        app.autolaunch().is_enabled().unwrap_or(false)
    } else {
        ipc_sync::provider_autostart_is_enabled(spec.key)
    }
}

fn current_provider_autostart_set_enabled(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let spec = provider::current_provider();
    if spec.id == provider::ProviderId::Muse {
        if enabled {
            app.autolaunch().enable().map_err(|e| e.to_string())
        } else {
            app.autolaunch().disable().map_err(|e| e.to_string())
        }
    } else {
        ipc_sync::provider_autostart_set_enabled(spec.key, enabled)
    }
}

fn sync_autostart_on_startup(app: &AppHandle) -> bool {
    let config = load_config_internal(app);
    let os_enabled = current_provider_autostart_is_enabled(app);
    let plan = plan_autostart_reconciliation(config.autostart_enabled, os_enabled);

    if plan.should_save_config {
        update_config_internal(app, |cfg| {
            cfg.autostart_enabled = Some(plan.desired_enabled);
        });
    }

    if plan.should_apply_os {
        let apply_res = current_provider_autostart_set_enabled(app, plan.desired_enabled);
        append_recovery_log(
            app,
            "autostart_reconcile",
            &format!(
                "provider={}, saved={:?}, os_enabled={}, desired={}, ok={}",
                provider::current_provider().key,
                config.autostart_enabled,
                os_enabled,
                plan.desired_enabled,
                apply_res.is_ok()
            ),
        );
        if apply_res.is_ok() {
            return plan.desired_enabled;
        }
        return os_enabled;
    }

    if plan.desired_enabled && provider::current_provider().id != provider::ProviderId::Muse {
        if let Ok(true) = ipc_sync::provider_autostart_sync_exe_path_if_enabled(provider::current_provider().key) {
            append_recovery_log(
                app,
                "autostart_exe_path_synced",
                &format!("provider={}", provider::current_provider().key),
            );
        }
    }

    plan.desired_enabled
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 1. CLI 引数から起動プロバイダを確定（引数省略時は既定 muse で完全後方互換、未知値は明示エラー終了）
    let spec = match provider::init_provider_from_cli() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("[DesktopMascot] {}", err);
            std::process::exit(2);
        }
    };

    // 2. 同一プロバイダの多重起動防止（起動済みなら既存ウィンドウを前面化して終了）
    if !ipc_sync::ensure_single_instance_for_provider(spec.key, spec.window_title) {
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--autostart"])))
        .setup(|app| {
            let handle = app.handle();
            let spec = provider::current_provider();

            // 3. バックエンド状態・データディレクトリ・安全ゲートを main ウィンドウ生成より先に完全初期化
            //    （動的 main 生成直後のフロント IPC 競合を防止）
            let provider_data_dir = provider::resolve_provider_data_dir(handle).ok();
            if let Some(ref d) = provider_data_dir {
                // 参照音声はプロバイダ（Muse / Gemini）ごとに分離保存する (Issue #122)
                speech_core::init_profile_voices(spec.key, d.join("voices"));
            }
            let mut rate_limiter_corrupted = false;
            if let Some(ref data_dir) = provider_data_dir {
                rate_limiter_corrupted = safety::init_rate_limiter_path(data_dir);
                if rate_limiter_corrupted {
                    append_recovery_log(
                        handle,
                        "rate_limiter_state_corrupted",
                        "reinitialized_failsafe_cooldown",
                    );
                }
                let restored_challenge = safety::init_challenge_gate_path(data_dir);
                if restored_challenge.blocked {
                    append_recovery_log(
                        handle,
                        "challenge_state_restored_on_boot",
                        &format!(
                            "kind={}, origin={}, url={}",
                            restored_challenge.kind,
                            restored_challenge.origin,
                            restored_challenge.url
                        ),
                    );
                }
            }

            // 初期設定ファイル（setting.json / quotes.json）の自動シード配置
            ensure_avatar_seeds(handle);

            // 設定を先行ロードしてキャッシュを確定
            let config = load_config_internal(handle);
            set_mascot_mode_hit_state(handle, config.size_mode == "mascot");

            // OS 電源イベント（スリープ復帰・Modern Standby）検知リスナーを登録 (Issue #92)
            register_os_power_resume_listeners(handle);

            // システムトレイの初期化（起動時復元された自動化停止状態も即座に反映）
            let initial_challenge_warn =
                tray_icon::is_automation_challenge_warning(&safety::challenge_gate_status());
            LAST_TRAY_WARNING_STATE.store(initial_challenge_warn, Ordering::Release);

            let provider_header_label =
                tray_icon::format_tray_menu_header(spec, initial_challenge_warn);
            let item_provider_header = MenuItem::with_id(
                handle,
                "provider_header",
                &provider_header_label,
                false,
                None::<&str>,
            )?;
            let _ = TRAY_PROVIDER_HEADER.set(item_provider_header.clone());
            let item_header_sep = PredefinedMenuItem::separator(handle)?;

            let toggle_label = format!("セッション画面 ⇄ マスコット ({})", spec.default_hotkey);
            let toggle_app = MenuItem::with_id(handle, "toggle_app", &toggle_label, true, None::<&str>)?;
            let open_session = MenuItem::with_id(handle, "open_session", "セッション画面を開く (公式UI)", true, None::<&str>)?;
            let reload_session_item = MenuItem::with_id(handle, "reload_session", "セッションを再読み込み", true, None::<&str>)?;
            let item_resume_challenge = MenuItem::with_id(handle, "resume_challenge", "確認完了・連携を再開", true, None::<&str>)?;
            let item_settings = MenuItem::with_id(handle, "open_settings", "設定...", true, None::<&str>)?;
            let item_open_mascot_devtools = MenuItem::with_id(handle, "open_mascot_devtools", "マスコットの開発者ツールを開く", true, None::<&str>)?;
            let item_open_session_devtools = MenuItem::with_id(handle, "open_devtools", "セッションの開発者ツールを開く", true, None::<&str>)?;
            let toggle_mascot = MenuItem::with_id(handle, "toggle_mascot", "マスコットモード (アバター単体)", true, None::<&str>)?;
            let item_reset_pos = MenuItem::with_id(handle, "reset_mascot_pos", "マスコット位置を初期位置に戻す", true, None::<&str>)?;

            // スタートアップ自動起動の初期化・永続化同期 (Issue #22, #53)
            let is_autostart = sync_autostart_on_startup(handle);
            let item_autostart = CheckMenuItem::with_id(
                handle,
                "toggle_autostart",
                "Windows起動時に自動起動",
                true,
                is_autostart,
                None::<&str>,
            )?;
            let item_autostart_clone = item_autostart.clone();

            // 効果音（SE）の初期化 (Issue #24)
            let initial_sound_enabled = load_plugin_configs_internal(handle)
                .setting
                .get("sound_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let item_sound = CheckMenuItem::with_id(
                handle,
                "toggle_sound",
                "効果音（SE）を鳴らす",
                true,
                initial_sound_enabled,
                None::<&str>,
            )?;
            let item_sound_clone = item_sound.clone();

            // マスコットの表示サイズ設定 (Issue #25)
            let cur_scale = load_config_internal(handle).mascot_scale;
            let item_scale_large = CheckMenuItem::with_id(
                handle,
                "scale_large",
                "大 (125%)",
                true,
                cur_scale == "large",
                None::<&str>,
            )?;
            let item_scale_standard = CheckMenuItem::with_id(
                handle,
                "scale_standard",
                "標準 (100%)",
                true,
                cur_scale == "standard" || (cur_scale != "large" && cur_scale != "small"),
                None::<&str>,
            )?;
            let item_scale_small = CheckMenuItem::with_id(
                handle,
                "scale_small",
                "小 (80%)",
                true,
                cur_scale == "small",
                None::<&str>,
            )?;

            let item_scale_large_clone = item_scale_large.clone();
            let item_scale_standard_clone = item_scale_standard.clone();
            let item_scale_small_clone = item_scale_small.clone();

            let sub_mascot_size = Submenu::with_items(
                handle,
                "マスコット表示サイズ",
                true,
                &[&item_scale_large, &item_scale_standard, &item_scale_small],
            )?;

            let launch_other_label = format!("{} マスコットを起動", spec.other_provider_label);
            let item_launch_other =
                MenuItem::with_id(handle, "launch_other_provider", &launch_other_label, true, None::<&str>)?;
            let item_stage_push_join = MenuItem::with_id(
                handle,
                "stage_push_join",
                "🎭 AI on Stage へ参加（Push）",
                true,
                None::<&str>,
            )?;
            let item_stage_push_leave = MenuItem::with_id(
                handle,
                "stage_push_leave",
                "🚪 AI on Stage から退出",
                true,
                None::<&str>,
            )?;
            let open_browser_label = format!("ブラウザで {} を開く", spec.display_name);
            let open_browser = MenuItem::with_id(handle, "open_browser", &open_browser_label, true, None::<&str>)?;
            let quit = MenuItem::with_id(handle, "quit", "終了", true, None::<&str>)?;

            let menu = Menu::with_items(
                handle,
                &[
                    &item_provider_header,
                    &item_header_sep,
                    &toggle_app,
                    &open_session,
                    &reload_session_item,
                    &item_resume_challenge,
                    &item_launch_other,
                    &item_stage_push_join,
                    &item_stage_push_leave,
                    &item_settings,
                    &item_open_mascot_devtools,
                    &item_open_session_devtools,
                    &toggle_mascot,
                    &item_reset_pos,
                    &sub_mascot_size,
                    &item_autostart,
                    &item_sound,
                    &open_browser,
                    &quit,
                ],
            )?;

            let initial_tray_icon = tray_icon::build_tray_icon(spec.id, initial_challenge_warn);
            let initial_tray_tooltip = tray_icon::format_tray_tooltip(spec, initial_challenge_warn);

            let _tray = TrayIconBuilder::with_id(MAIN_TRAY_ID)
                .icon(initial_tray_icon)
                .menu(&menu)
                .tooltip(&initial_tray_tooltip)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "toggle_app" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            if stage_push_client::is_push_running() {
                                stage_push_client::stop_push_participation(&app_clone, "user_manual_restore").await;
                            }
                            stage_bridge::force_exit_stage_participation(&app_clone, "user_manual_restore");
                            let _ = toggle_minimize_restore(app_clone).await;
                        });
                    }
                    "open_session" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            if stage_bridge::is_stage_participating() {
                                let job = mcp_server::current_stage_wake_job();
                                let _ = stage_bridge::wake_session_window_for_stage(
                                    &app_clone,
                                    "tray_menu",
                                    job.as_deref(),
                                );
                            } else {
                                let _ = open_or_show_session(app_clone).await;
                            }
                        });
                    }
                    "reload_session" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = reload_session(app_clone, Some("manual_tray".to_string()), Some(true)).await;
                        });
                    }
                    "resume_challenge" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = resume_after_challenge(app_clone).await;
                        });
                    }
                    "launch_other_provider" => {
                        let _ = launch_other_provider(app.clone());
                    }
                    "stage_push_join" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = stage_push_client::start_push_participation(app_clone).await;
                        });
                    }
                    "stage_push_leave" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            stage_push_client::stop_push_participation(&app_clone, "tray_leave").await;
                        });
                    }
                    "open_settings" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = open_settings_window(app_clone).await;
                        });
                    }
                    "open_mascot_devtools" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = open_mascot_devtools(app_clone).await;
                        });
                    }
                    "open_devtools" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = open_session_devtools(app_clone).await;
                        });
                    }
                    "toggle_mascot" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            if stage_push_client::is_push_running() {
                                stage_push_client::stop_push_participation(&app_clone, "user_manual_restore").await;
                            }
                            stage_bridge::force_exit_stage_participation(&app_clone, "user_manual_restore");
                            let _ = hide_session(app_clone.clone()).await;
                            restore_mascot_window(&app_clone, true).await;
                        });
                    }
                    "reset_mascot_pos" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = reset_mascot_position(app_clone).await;
                        });
                    }
                    "toggle_autostart" => {
                        let currently_enabled = current_provider_autostart_is_enabled(app);
                        let next = !currently_enabled;
                        if current_provider_autostart_set_enabled(app, next).is_ok() {
                            let _ = item_autostart_clone.set_checked(next);
                            update_config_internal(app, |cfg| {
                                cfg.autostart_enabled = Some(next);
                            });
                        }
                    }
                    "toggle_sound" => {
                        let mut configs = load_plugin_configs_internal(app);
                        let current = configs.setting.get("sound_enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                        let next = !current;
                        if let Some(map) = configs.setting.as_object_mut() {
                            map.insert("sound_enabled".to_string(), serde_json::Value::Bool(next));
                        }
                        let _ = save_plugin_configs(app.clone(), configs.setting, configs.quotes);
                        let _ = item_sound_clone.set_checked(next);
                    }
                    "scale_large" => {
                        let _ = item_scale_large_clone.set_checked(true);
                        let _ = item_scale_standard_clone.set_checked(false);
                        let _ = item_scale_small_clone.set_checked(false);
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = set_mascot_scale(app_clone, "large".to_string()).await;
                        });
                    }
                    "scale_standard" => {
                        let _ = item_scale_large_clone.set_checked(false);
                        let _ = item_scale_standard_clone.set_checked(true);
                        let _ = item_scale_small_clone.set_checked(false);
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = set_mascot_scale(app_clone, "standard".to_string()).await;
                        });
                    }
                    "scale_small" => {
                        let _ = item_scale_large_clone.set_checked(false);
                        let _ = item_scale_standard_clone.set_checked(false);
                        let _ = item_scale_small_clone.set_checked(true);
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = set_mascot_scale(app_clone, "small".to_string()).await;
                        });
                    }
                    "toggle_size" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = toggle_size_mode(app_clone).await;
                        });
                    }
                    "open_browser" => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = open_in_browser(app_clone).await;
                        });
                    }
                    "quit" => {
                        flush_config_to_disk(app);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle().clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = toggle_minimize_restore(app).await;
                        });
                    }
                })
                .build(handle)?;

            // グローバルホットキーの登録: 最小化 / 元に戻す（衝突時もクラッシュさせず縮退運転＋警告通知）
            let mut hotkey_register_error: Option<String> = None;
            if let Ok(shortcut) = spec.default_hotkey.parse::<Shortcut>() {
                if let Err(e) = app.global_shortcut().on_shortcut(shortcut, |app, _sc, event| {
                    if event.state() == ShortcutState::Pressed {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = toggle_minimize_restore(app_clone).await;
                        });
                    }
                }) {
                    let msg = format!(
                        "グローバルホットキー（{}）の登録に失敗しました（他アプリと競合の可能性があります）。トレイメニューからの操作は引き続き利用できます。",
                        spec.default_hotkey
                    );
                    append_recovery_log(
                        handle,
                        "hotkey_register_failed_degraded",
                        &format!("hotkey={}, err={}", spec.default_hotkey, e),
                    );
                    hotkey_register_error = Some(msg);
                }
            }

            // MCP サーバーを main ウィンドウ生成より先に初期化 (Issue #86, Stage 2 競合防止)
            mcp_server::init_from_config(handle.clone());

            // 動的 main ウィンドウ生成（プロバイダ専用 data_directory を明示指定し既存 EBWebView と 100% 互換）
            let (init_w, init_h) = if config.size_mode == "large" {
                (LARGE_WIDTH, LARGE_HEIGHT)
            } else if config.size_mode == "mascot" {
                let (mw, mh, _) = get_mascot_dimensions(&config.mascot_scale);
                (mw, mh)
            } else {
                (SMALL_WIDTH, SMALL_HEIGHT)
            };

            let mut main_builder = WebviewWindowBuilder::new(
                handle,
                "main",
                WebviewUrl::App("index.html".into()),
            )
            .title(spec.window_title)
            .inner_size(init_w, init_h)
            .resizable(true)
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .shadow(false);

            if let Some(ref data_dir) = provider_data_dir {
                main_builder = main_builder.data_directory(data_dir.clone());
            }

            let main_win = main_builder
                .build()
                .map_err(|e| format!("Failed to build dynamic main window: {}", e))?;

            if rate_limiter_corrupted {
                let mw_clone = main_win.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    let _ = mw_clone.emit(
                        "rate-limiter-corrupted",
                        serde_json::json!({
                            "message": "送信レート履歴ファイルが破損していたため安全側（クールダウン付与）で再初期化しました。"
                        }),
                    );
                });
            }
            if let Some(hk_msg) = hotkey_register_error {
                let mw_clone = main_win.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    let _ = mw_clone.emit(
                        "startup-warning",
                        serde_json::json!({ "kind": "hotkey_register", "message": hk_msg }),
                    );
                });
            }

            {
                let _ = main_win.set_icon(tauri::include_image!("icons/128x128.png"));
                let (w, h) = (init_w, init_h);
                let scale_factor = main_win.scale_factor().unwrap_or(1.0);
                let target_size = tauri::PhysicalSize::new((w * scale_factor).round() as u32, (h * scale_factor).round() as u32);
                let _ = main_win.set_size(LogicalSize::new(w, h));

                if config.size_mode == "mascot" {
                    if let Some(pos) = config.mascot_pos.filter(|p| p.0 > -10000 && p.1 > -10000) {
                        set_last_mascot_pos(pos);
                        let _ = main_win.set_position(tauri::PhysicalPosition::new(pos.0, pos.1));
                    } else {
                        let def_pos = get_mascot_default_position(&main_win, &config.mascot_scale);
                        clamp_window_to_monitor(&main_win, Some(def_pos), Some(target_size));
                        if let Ok(actual) = main_win.outer_position() {
                            if actual.x > -10000 && actual.y > -10000 {
                                set_last_mascot_pos((actual.x, actual.y));
                                update_config_internal(handle, |cfg| {
                                    cfg.mascot_pos = Some((actual.x, actual.y));
                                });
                            }
                        }
                    }
                } else if config.size_mode == "large" {
                    clamp_window_to_monitor(&main_win, config.large_pos, Some(target_size));
                } else {
                    clamp_window_to_monitor(&main_win, config.small_pos, Some(target_size));
                }

                // ウィンドウ終了・移動イベント
                let app_handle_for_events = handle.clone();
                main_win.on_window_event(move |event| {
                    match event {
                        tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed => {
                            // main ウィンドウが閉じられた場合はプロセスを残さず確実に完全終了
                            flush_config_to_disk(&app_handle_for_events);
                            app_handle_for_events.exit(0);
                        }
                        tauri::WindowEvent::Moved(pos) => {
                            if IS_RESTORING_MASCOT.load(Ordering::SeqCst) {
                                return;
                            }
                            // 最小化・非表示時の異常座標（Windowsの -32000 等）は絶対に保存しない
                            if pos.x < -10000 || pos.y < -10000 {
                                return;
                            }
                            if let Some(win) = app_handle_for_events.get_webview_window("main") {
                                if win.is_minimized().unwrap_or(false) || !win.is_visible().unwrap_or(true) {
                                    return;
                                }
                            }
                            schedule_debounced_config_update(&app_handle_for_events, |cfg| {
                                if cfg.size_mode == "mascot" {
                                    set_last_mascot_pos((pos.x, pos.y));
                                    cfg.mascot_pos = Some((pos.x, pos.y));
                                } else if cfg.size_mode == "large" {
                                    cfg.large_pos = Some((pos.x, pos.y));
                                } else if cfg.size_mode == "small" {
                                    cfg.small_pos = Some((pos.x, pos.y));
                                }
                            });
                        }
                        _ => {}
                    }
                });
            }

            // セッションウィンドウをバックグラウンドで先行初期化＋12メソッド契約検証＋起動時5xxヘルス診断 (Issue #161)
            if let Ok(session_win) = ensure_session_window(handle) {
                let app_for_contract = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    verify_and_report_bridge_contract(&app_for_contract, &session_win, "startup").await;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    run_startup_session_health_and_recovery(&app_for_contract, &session_win).await;
                });
            }

            // マスコットモード時の透明領域クリック透過ポーリング (Issue #60)
            let app_handle_for_hit = handle.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_millis(50));
                loop {
                    interval.tick().await;
                    sync_mascot_cursor_passthrough(&app_handle_for_hit);
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            stage_bridge::open_stage_stall_notice,
            stage_bridge::check_stage_drop_after_drag,
            stage_push_client::start_stage_push_participation,
            stage_push_client::stop_stage_push_participation,
            stage_push_client::get_stage_push_status,
            stage_push_client::list_stage_venues,
            stage_push_client::parse_stage_venue_invite_cmd,
            stage_push_client::upsert_stage_venue,
            stage_push_client::delete_stage_venue,
            stage_push_client::connect_remote_stage_venue,
            stage_bridge::approve_and_send_stage_drop_join,
            stage_bridge::revoke_stage_drop_approvals_cmd,
            get_provider_info,
            get_challenge_status,
            detect_session_challenge,
            resume_after_challenge,
            force_resume_after_challenge,
            check_bridge_health,
            get_avatar_data_url,
            get_avatar_video_pack,
            get_plugin_configs,
            save_plugin_configs,
            get_live_quotes,
            save_live_quotes,
            send_live_quotes_wake,
            navigate_session,
            open_avatar_dir,
            get_avatar_dir_info,
            open_settings_window,
            close_settings_window,
            get_avatar_state,
            get_chat_messages,
            get_delivery_status,
            inspect_latest_message,
            send_chat_message,
            list_session_threads,
            switch_session_thread,
            get_usage_limit,
            get_gadget_config,
            save_gadget_config,
            toggle_size_mode,
            enter_mascot_mode,
            restore_from_mascot,
            reset_mascot_position,
            set_mascot_scale,
            sync_mascot_bubble_direction,
            update_mascot_hit_rects,
            toggle_minimize_restore,
            save_current_window_position,
            open_in_browser,
            set_avatar_name,
            set_default_session_url,
            launch_other_provider,
            open_or_show_session,
            hide_session,
            reload_session,
            inspect_session_reload_safety,
            log_session_recovery_event,
            mark_pending_post_resume_recovery,
            open_mascot_devtools,
            open_session_devtools,
            get_session_status,
            drag_window,
            minimize_window,
            close_window,
            check_for_app_update,
            handle_update_notification_action,
            open_release_page,
            set_update_notify_enabled,
            synthesize_tts_audio,
            synthesize_tts_stream,
            acquire_tts_playback_turn,
            renew_tts_playback_turn,
            release_tts_playback_turn,
            watch_tts_playback_turn,
            acquire_stt_recording_lock,
            release_stt_recording_lock,
            try_claim_monologue_bubble_turn,
            get_lipsync_status,
            get_lipsync_pack,
            save_lipsync_image,
            delete_emotion_lipsync_image,
            preview_emotion_expression,
            get_mcp_status,
            update_mcp_config,
            regenerate_mcp_token,
            get_stage_participation_status,
            export_stage_manifest,
            check_stt_bridge_health,
            transcribe_stt_audio,
            open_stt_bridge_download_page,
            check_tts_bridge_health,
            open_tts_bridge_download_page,
            get_speech_cpp_environment,
            setup_speech_cpp,
            cancel_speech_cpp_setup,
            import_legacy_tts_voices,
            import_speech_voice_file,
        setup_voice_design_model,
        cancel_voice_design_model_setup,
        remove_voice_design_model,
        generate_reference_voice_take,
        finish_reference_voice_session,
        cancel_reference_voice_take,
        reference_voice_exists,
        save_created_reference_voice,
            cancel_speech_tts,
            reconfigure_speech_host,
            open_speech_voices_dir
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}


pub fn ensure_avatar_seeds_in_dir(base_dir: &std::path::Path) {
    let _ = fs::create_dir_all(base_dir);

    let setting_path = base_dir.join("setting.json");
    if !setting_path.exists() {
        let _ = fs::write(&setting_path, EMBEDDED_SETTING_JSON);
    }

    let plugin_dir = base_dir.join("plugin");
    let _ = fs::create_dir_all(&plugin_dir);
    let quotes_path = plugin_dir.join("quotes.json");
    if !quotes_path.exists() {
        let _ = fs::write(&quotes_path, EMBEDDED_QUOTES_JSON);
    }
}

pub fn collect_plugins_from_dirs(avatar_dirs: &[PathBuf]) -> Vec<PluginVideoItem> {
    let mut plugins: Vec<PluginVideoItem> = Vec::new();
    let mut loaded_plugin_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    for d in avatar_dirs {
        let pdir = d.join("plugin");
        if pdir.exists() && pdir.is_dir() {
            if let Ok(entries) = fs::read_dir(&pdir) {
                let mut mp4_paths: Vec<PathBuf> = entries
                    .filter_map(|e| e.ok().map(|de| de.path()))
                    .filter(|p| {
                        p.is_file()
                            && p.extension()
                                .and_then(|ext| ext.to_str())
                                .map(|ext| ext.eq_ignore_ascii_case("mp4"))
                                .unwrap_or(false)
                    })
                    .collect();
                mp4_paths.sort();

                for path in mp4_paths {
                    let Some(file_name) = path.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()) else {
                        continue;
                    };

                    if loaded_plugin_names.contains(&file_name) {
                        continue;
                    }

                    if let Ok(bytes) = fs::read(&path) {
                        if !bytes.is_empty() {
                            let data_url =
                                format!("data:video/mp4;base64,{}", BASE64_STANDARD.encode(&bytes));
                            loaded_plugin_names.insert(file_name.clone());
                            plugins.push(PluginVideoItem {
                                name: file_name,
                                data_url,
                            });
                        }
                    }
                }
            }
        }
    }
    plugins
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gadget_config_default_and_legacy_deserialization() {
        let def = GadgetConfig::default();
        assert_eq!(def.size_mode, "mascot");
        assert_eq!(def.last_normal_mode, "small");
        assert_eq!(def.message_limit, 5);
        assert_eq!(def.avatar_name, "ラッキー");
        assert_eq!(def.mascot_scale, "standard");
        assert!(def.mascot_bubble_on_left);
        assert!(def.update_notify_enabled);
        assert!(def.update_last_checked_epoch.is_none());
        assert!(def.update_latest_version.is_none());
        assert!(def.update_notified_version.is_none());
        assert!(def.update_skipped_version.is_none());
        assert!(def.update_snooze_until_epoch.is_none());
        assert!(!def.mcp_enabled);
        assert_eq!(def.mcp_port, mcp_server::DEFAULT_MCP_PORT);
        assert!(def.mcp_auth_token.is_none());

        // 旧バージョンの設定JSON（新規フィールド欠落）からのデシリアライズ互換性検証
        let legacy_json = r#"{
            "size_mode": "small",
            "message_limit": 10,
            "hotkey": "Ctrl+Shift+M",
            "last_limit_info": null
        }"#;
        let parsed: GadgetConfig = serde_json::from_str(legacy_json).expect("legacy json should parse");
        assert_eq!(parsed.size_mode, "small");
        assert_eq!(parsed.last_normal_mode, "small");
        assert_eq!(parsed.message_limit, 10);
        assert_eq!(parsed.avatar_name, "ラッキー");
        assert_eq!(parsed.mascot_scale, "standard");
        assert!(parsed.mascot_bubble_on_left);
        assert!(parsed.mascot_pos.is_none());
        assert!(parsed.update_notify_enabled);
        assert!(parsed.update_last_checked_epoch.is_none());
        assert!(parsed.update_latest_version.is_none());
        assert!(parsed.update_notified_version.is_none());
        assert!(parsed.update_skipped_version.is_none());
        assert!(parsed.update_snooze_until_epoch.is_none());
        assert!(!parsed.mcp_enabled);
        assert_eq!(parsed.mcp_port, mcp_server::DEFAULT_MCP_PORT);
        assert!(parsed.mcp_auth_token.is_none());
    }

    #[test]
    fn test_mascot_dimensions_and_avatar_size() {
        assert_eq!(get_mascot_dimensions("small"), (496.0, 208.0, 0.8));
        assert_eq!(get_mascot_dimensions("standard"), (620.0, 260.0, 1.0));
        assert_eq!(get_mascot_dimensions("large"), (775.0, 325.0, 1.25));
        assert_eq!(get_mascot_dimensions("unknown"), (620.0, 260.0, 1.0));

        assert_eq!(get_mascot_avatar_size("small"), 93.0);
        assert_eq!(get_mascot_avatar_size("standard"), 116.0);
        assert_eq!(get_mascot_avatar_size("large"), 145.0);
    }

    #[test]
    fn test_last_mascot_pos_ignores_invalid_minimized_coordinates() {
        // Issue #30: Windows最小化時の -32000 等の異常座標で上書きされないことを検証
        set_last_mascot_pos((450, 620));
        assert_eq!(get_last_mascot_pos(), Some((450, 620)));

        set_last_mascot_pos((-32000, -32000));
        assert_eq!(get_last_mascot_pos(), Some((450, 620)));
    }

    #[test]
    fn test_normalize_url_for_compare() {
        // Issue #46: 専用チャットURL比較時のクエリ・ハッシュ・末尾スラッシュ正規化検証
        assert_eq!(
            normalize_url_for_compare("https://muse.ai/chat/abc-123/?__pwa=1#bottom"),
            "https://muse.ai/chat/abc-123"
        );
        assert_eq!(
            normalize_url_for_compare("  HTTPS://MUSE.AI/Chat/Abc-123/// "),
            "https://muse.ai/chat/abc-123"
        );
    }

    #[test]
    fn test_extract_latest_assistant_text() {
        let msgs = serde_json::json!([
            { "role": "user", "text": "こんにちは" },
            { "role": "assistant", "text": "最初の返答" },
            { "role": "user", "text": "次の質問" },
            { "role": "assistant", "text": "最新の返答です！" }
        ]);
        assert_eq!(
            extract_latest_assistant_text(&msgs),
            Some("最新の返答です！".to_string())
        );

        let user_only = serde_json::json!([
            { "role": "user", "text": "まだ返答なし" }
        ]);
        assert_eq!(extract_latest_assistant_text(&user_only), None);
    }

    #[test]
    fn test_parse_bridge_payload() {
        let ok_val = serde_json::json!({
            "ok": true,
            "data": { "state": "working" }
        });
        let res = parse_bridge_payload(ok_val).expect("should succeed");
        assert_eq!(res.get("state").and_then(|v| v.as_str()), Some("working"));

        let err_val = serde_json::json!({
            "ok": false,
            "error": "UNSUPPORTED_DOM: element not found"
        });
        let err = parse_bridge_payload(err_val).expect_err("should fail");
        assert!(err.contains("UNSUPPORTED_DOM"));
    }

    #[test]
    fn test_embedded_json_validity() {
        let setting: serde_json::Value =
            serde_json::from_str(EMBEDDED_SETTING_JSON).expect("EMBEDDED_SETTING_JSON must be valid JSON");
        assert!(setting.get("idle_threshold_sec").is_some());
        let stt = setting.get("stt").expect("stt section must exist in EMBEDDED_SETTING_JSON");
        assert_eq!(stt.get("enabled").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(
            stt.get("endpoint_url").and_then(|v| v.as_str()),
            Some("http://127.0.0.1:8081")
        );
        assert_eq!(
            stt.get("recording_mode").and_then(|v| v.as_str()),
            Some("toggle")
        );
        assert_eq!(
            stt.get("silence_auto_stop").and_then(|v| v.as_bool()),
            Some(false)
        );
        assert_eq!(
            stt.get("ptt_key").and_then(|v| v.as_str()),
            Some("ControlRight")
        );

        let quotes: serde_json::Value =
            serde_json::from_str(EMBEDDED_QUOTES_JSON).expect("EMBEDDED_QUOTES_JSON must be valid JSON");
        assert!(quotes.get("touch_reactions").is_some());
        assert!(quotes.get("default_idle_quotes").is_some());
        assert!(quotes.get("videos").is_some());
    }

    #[test]
    fn test_seed_and_multi_dir_plugin_collection() {
        // Issue #38, #47: AppData優先シード生成と複数フォルダからのプラグイン動画マージ（同名重複排除）検証
        let tmp_base = std::env::temp_dir().join(format!("muse_mascot_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_base);

        let dir_appdata = tmp_base.join("appdata_avatars");
        let dir_fallback = tmp_base.join("fallback_avatars");

        ensure_avatar_seeds_in_dir(&dir_appdata);
        assert!(dir_appdata.join("setting.json").exists());
        assert!(dir_appdata.join("plugin").join("quotes.json").exists());

        let p1 = dir_appdata.join("plugin");
        let p2 = dir_fallback.join("plugin");
        fs::create_dir_all(&p1).unwrap();
        fs::create_dir_all(&p2).unwrap();

        // dir_appdata に eating.mp4 ("custom_eating")
        fs::write(p1.join("eating.mp4"), b"custom_eating").unwrap();
        // dir_fallback に eating.mp4 ("default_eating") と sleeping.mp4 ("default_sleeping")
        fs::write(p2.join("eating.mp4"), b"default_eating").unwrap();
        fs::write(p2.join("sleeping.mp4"), b"default_sleeping").unwrap();
        // 空ファイルは無視されるべき
        fs::write(p2.join("empty.mp4"), b"").unwrap();

        let collected = collect_plugins_from_dirs(&[dir_appdata.clone(), dir_fallback.clone()]);
        assert_eq!(collected.len(), 2);

        let eating = collected.iter().find(|i| i.name == "eating.mp4").expect("eating.mp4 should exist");
        let sleeping = collected.iter().find(|i| i.name == "sleeping.mp4").expect("sleeping.mp4 should exist");

        // 優先ディレクトリ(dir_appdata)の eating.mp4 が採用されていること
        let expected_eating = format!("data:video/mp4;base64,{}", BASE64_STANDARD.encode(b"custom_eating"));
        assert_eq!(eating.data_url, expected_eating);

        // 第2ディレクトリ(dir_fallback)の sleeping.mp4 もマージ収集されていること
        let expected_sleeping = format!("data:video/mp4;base64,{}", BASE64_STANDARD.encode(b"default_sleeping"));
        assert_eq!(sleeping.data_url, expected_sleeping);

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_is_same_chat_url() {
        assert!(is_same_chat_url(
            "https://muse.ai/thread/76e0499a-0c43-4644-87db-95b14cf2bdac",
            "https://muse.ai/thread/76e0499a-0c43-4644-87db-95b14cf2bdac/?__pwa=1"
        ));
        assert!(is_same_chat_url(
            "https://muse.ai/?__pwa=1",
            "https://muse.ai/"
        ));
        assert!(!is_same_chat_url(
            "https://muse.ai/thread/76e0499a-0c43-4644-87db-95b14cf2bdac",
            "https://muse.ai/"
        ));
        assert!(!is_same_chat_url("", "https://muse.ai/"));
    }

    #[test]
    fn test_append_recovery_log_to_path_and_rotation() {
        let tmp_base = std::env::temp_dir().join(format!("muse_recovery_log_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_base);
        let log_path = tmp_base.join("session_recovery.log");

        append_recovery_log_to_path(&log_path, "sleep_resume", "reason=sleep_resume, ready=true");
        append_recovery_log_to_path(&log_path, "reload_success", "url_matched=true");

        let body = fs::read_to_string(&log_path).expect("log file should exist");
        assert!(body.contains("[sleep_resume] reason=sleep_resume, ready=true"));
        assert!(body.contains("[reload_success] url_matched=true"));

        // 1MB 超えでローテートされることを確認
        let oversized = vec![b'x'; 1_048_600];
        fs::write(&log_path, oversized).unwrap();
        append_recovery_log_to_path(&log_path, "post_rotate", "ok=true");

        let old_path = log_path.with_extension("log.old");
        assert!(old_path.exists());
        let rotated_body = fs::read_to_string(&log_path).unwrap();
        assert!(rotated_body.contains("[post_rotate] ok=true"));
        assert!(rotated_body.len() < 1024);

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_session_external_url_detection() {
        let muse_root = tauri::Url::parse("https://muse.ai/?__pwa=1").unwrap();
        let muse_sub = tauri::Url::parse("https://app.muse.ai/thread/123").unwrap();
        let google_auth = tauri::Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
        let apple_auth = tauri::Url::parse("https://appleid.apple.com/auth/authorize").unwrap();
        // Issue #85: 実ログに記録された Meta/Facebook 認証リダイレクト URL パターン
        let fb_aymh = tauri::Url::parse("https://www.facebook.com/aymh/redirect-cycle/?t=6&rcs=ATo806d3wC1vcNNPssaCyQLzVvIKAeGwxXxShgJPmb").unwrap();
        let meta_auth = tauri::Url::parse("https://auth.meta.com/login").unwrap();
        let meta_center = tauri::Url::parse("https://accountscenter.meta.com/").unwrap();
        let ig_login = tauri::Url::parse("https://www.instagram.com/accounts/login/").unwrap();
        // 将来の未知 SSO ドメイン誤爆防止テスト
        let unknown_sso = tauri::Url::parse("https://sso.future-provider.example/oauth/authorize?client_id=abc&redirect_uri=https://muse.ai/cb").unwrap();
        let unknown_aymh = tauri::Url::parse("https://unknown.example/aymh/redirect-cycle/?t=1").unwrap();

        let external_site = tauri::Url::parse("https://github.com/mowthow-works/desktop-mascot-for-muse").unwrap();
        let google_search = tauri::Url::parse("https://www.google.com/search?q=muse").unwrap();
        let mailto_url = tauri::Url::parse("mailto:support@example.com").unwrap();
        let about_blank = tauri::Url::parse("about:blank").unwrap();

        assert!(!should_open_session_url_externally(&muse_root));
        assert!(!should_open_session_url_externally(&muse_sub));
        assert!(!should_open_session_url_externally(&google_auth));
        assert!(!should_open_session_url_externally(&apple_auth));
        assert!(!should_open_session_url_externally(&fb_aymh));
        assert!(!should_open_session_url_externally(&meta_auth));
        assert!(!should_open_session_url_externally(&meta_center));
        assert!(!should_open_session_url_externally(&ig_login));
        assert!(should_open_session_url_externally(&external_site));
        assert!(should_open_session_url_externally(&google_search));
        assert!(should_open_session_url_externally(&mailto_url));
        assert!(!should_open_session_url_externally(&about_blank));

        // 2層防御: 非表示中および認証・SSO リダイレクト時は WebView 内で許可し外部ブラウザを起動しない
        assert_eq!(
            decide_session_navigation_action(&fb_aymh, false),
            SessionNavigationAction::AllowInWebview
        );
        assert_eq!(
            decide_session_navigation_action(&fb_aymh, true),
            SessionNavigationAction::AllowInWebview
        );
        assert_eq!(
            decide_session_navigation_action(&unknown_sso, true),
            SessionNavigationAction::AllowInWebview
        );
        assert_eq!(
            decide_session_navigation_action(&unknown_aymh, true),
            SessionNavigationAction::AllowInWebview
        );
        assert_eq!(
            decide_session_navigation_action(&external_site, false),
            SessionNavigationAction::AllowInWebview
        );
        assert_eq!(
            decide_session_navigation_action(&external_site, true),
            SessionNavigationAction::OpenExternallyAndBlock
        );
    }

    #[test]
    fn test_plan_autostart_reconciliation() {
        // 初回移行時（config 未保存）は OS の現在状態を取り込んで config に保存する
        assert_eq!(
            plan_autostart_reconciliation(None, true),
            AutostartReconcilePlan {
                desired_enabled: true,
                should_save_config: true,
                should_apply_os: false,
            }
        );
        assert_eq!(
            plan_autostart_reconciliation(None, false),
            AutostartReconcilePlan {
                desired_enabled: false,
                should_save_config: true,
                should_apply_os: false,
            }
        );

        // config が true なのに OS 側が消えている場合は自動復元する
        assert_eq!(
            plan_autostart_reconciliation(Some(true), false),
            AutostartReconcilePlan {
                desired_enabled: true,
                should_save_config: false,
                should_apply_os: true,
            }
        );

        // config と OS 側が一致していれば何もしない
        assert_eq!(
            plan_autostart_reconciliation(Some(true), true),
            AutostartReconcilePlan {
                desired_enabled: true,
                should_save_config: false,
                should_apply_os: false,
            }
        );
        assert_eq!(
            plan_autostart_reconciliation(Some(false), false),
            AutostartReconcilePlan {
                desired_enabled: false,
                should_save_config: false,
                should_apply_os: false,
            }
        );

        // config が false なのに OS 側が有効な場合は無効化して同期する
        assert_eq!(
            plan_autostart_reconciliation(Some(false), true),
            AutostartReconcilePlan {
                desired_enabled: false,
                should_save_config: false,
                should_apply_os: true,
            }
        );
    }

    #[test]
    fn test_write_config_to_path_if_changed_and_usage_limit_diff() {
        let tmp_base = std::env::temp_dir().join(format!("muse_cfg_perf_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let cfg_path = tmp_base.join("gadget_config.json");

        let cfg1 = GadgetConfig::default();
        // 初回はファイルが無いため書き出される
        assert!(write_config_to_path_if_changed(&cfg_path, None, &cfg1).unwrap());
        assert!(cfg_path.exists());
        assert!(!cfg_path.with_extension("json.tmp").exists());

        // 同一内容ならスキップされる (false)
        assert!(!write_config_to_path_if_changed(&cfg_path, Some(&cfg1), &cfg1).unwrap());

        // 内容が変わったら書き出される (true)
        let mut cfg2 = cfg1.clone();
        cfg2.autostart_enabled = Some(true);
        assert!(write_config_to_path_if_changed(&cfg_path, Some(&cfg1), &cfg2).unwrap());

        // UsageLimitInfo は updated_at のみの変化なら変更なし扱い
        let lim1 = UsageLimitInfo {
            plan_name: "Pro".to_string(),
            used_percent: Some(42),
            remaining_percent: Some(58),
            reset_text: "1週間の上限".to_string(),
            updated_at: "2026-11-12 22:00:00".to_string(),
            from_cache_fallback: false,
            fetch_skipped: false,
        };
        let mut lim2 = lim1.clone();
        lim2.updated_at = "2026-11-12 22:02:00".to_string();
        assert!(!has_usage_limit_changed(Some(&lim1), &lim2));

        lim2.used_percent = Some(43);
        lim2.remaining_percent = Some(57);
        assert!(has_usage_limit_changed(Some(&lim1), &lim2));
        assert!(has_usage_limit_changed(None, &lim1));

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_is_cursor_in_hit_rects_handles_dpi_and_padding() {
        let rects = vec![HitRect {
            x: 492.0,
            y: 45.0,
            width: 120.0,
            height: 170.0,
        }];

        // 空の場合は安全のため透過しない (true)
        assert!(is_cursor_in_hit_rects((10.0, 10.0), (100, 100), 1.0, &[]));

        // スケール 1.0: ウィンドウ左上 (100, 100)、ローカル座標 (500, 100) はアバター矩形内
        assert!(is_cursor_in_hit_rects((600.0, 200.0), (100, 100), 1.0, &rects));

        // スケール 1.0: 左側の透明吹き出し予定領域 (ローカル x=200, y=100) は矩形外 -> 透過 (false)
        assert!(!is_cursor_in_hit_rects((300.0, 200.0), (100, 100), 1.0, &rects));

        // パディング (4px) 境界内はヒット扱い (x = 492 - 3 = 489)
        assert!(is_cursor_in_hit_rects((589.0, 200.0), (100, 100), 1.0, &rects));

        // 高DPI (1.5x): 物理 (100 + 500*1.5, 100 + 100*1.5) = (850, 250) -> ローカル (500, 100)
        assert!(is_cursor_in_hit_rects((850.0, 250.0), (100, 100), 1.5, &rects));
        // 高DPI (1.5x): 物理 (100 + 200*1.5, 100 + 100*1.5) = (400, 250) -> ローカル (200, 100) は透過
        assert!(!is_cursor_in_hit_rects((400.0, 250.0), (100, 100), 1.5, &rects));
    }

    #[test]
    fn test_parse_stable_semver_and_is_newer_semver() {
        assert_eq!(parse_stable_semver("1.1.11"), Some((1, 1, 11)));
        assert_eq!(parse_stable_semver("v1.2.0"), Some((1, 2, 0)));
        assert_eq!(parse_stable_semver(" V2.10.3 "), Some((2, 10, 3)));

        // プレリリース / ビルドメタデータ / 不正形式は None
        assert_eq!(parse_stable_semver("v1.2.0-beta.1"), None);
        assert_eq!(parse_stable_semver("1.2.0-rc.1"), None);
        assert_eq!(parse_stable_semver("1.2.0+build.5"), None);
        assert_eq!(parse_stable_semver("v1.2"), None);
        assert_eq!(parse_stable_semver("1.2.3.4"), None);
        assert_eq!(parse_stable_semver(""), None);
        assert_eq!(parse_stable_semver("invalid"), None);

        assert_eq!(normalize_semver_str(" v1.2.3 "), Some("1.2.3".to_string()));
        assert_eq!(normalize_semver_str("v1.2.3-rc.1"), None);

        // バージョン比較
        assert!(is_newer_semver("1.1.11", "1.1.12"));
        assert!(is_newer_semver("1.1.9", "v1.1.10"));
        assert!(is_newer_semver("v1.1.11", "1.2.0"));
        assert!(!is_newer_semver("1.1.11", "v1.1.11"));
        assert!(!is_newer_semver("1.2.0", "1.1.11"));
        assert!(!is_newer_semver("1.1.11", "1.2.0-beta.1"));
        assert!(!is_newer_semver("1.1.11", "1.2.0-rc.1"));
    }

    #[test]
    fn test_extract_latest_stable_version_from_atom() {
        let atom_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Release notes from desktop-mascot-for-muse</title>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v1.3.0-beta.1</id>
    <link rel="alternate" type="text/html" href="https://github.com/mowthow-works/desktop-mascot-for-muse/releases/tag/v1.3.0-beta.1"/>
    <title>v1.3.0 Beta 1</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v1.2.1-rc.1</id>
    <link rel="alternate" type="text/html" href="https://github.com/mowthow-works/desktop-mascot-for-muse/releases/tag/v1.2.1-rc.1"/>
    <title>v1.2.1-rc.1</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v1.1.11</id>
    <link rel="alternate" type="text/html" href="https://github.com/mowthow-works/desktop-mascot-for-muse/releases/tag/v1.1.11"/>
    <title>v1.1.11</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v1.2.0</id>
    <link rel="alternate" type="text/html" href="https://github.com/mowthow-works/desktop-mascot-for-muse/releases/tag/v1.2.0"/>
    <title>v1.2.0 Release</title>
  </entry>
</feed>"#;
        assert_eq!(
            extract_latest_stable_version_from_atom(atom_xml),
            Some("1.2.0".to_string())
        );

        // クエリ付き / <id> フォールバック / <title> フォールバック
        let fallback_xml = r#"<feed>
  <entry>
    <id>urn:uuid:1111</id>
    <title>v1.2.5 リリースのお知らせ</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v1.3.1</id>
    <title>Release 1.3.1</title>
  </entry>
  <entry>
    <link href="https://github.com/org/repo/releases/tag/v1.4.2/?src=atom"/>
    <title>Latest</title>
  </entry>
</feed>"#;
        assert_eq!(
            extract_latest_stable_version_from_atom(fallback_xml),
            Some("1.4.2".to_string())
        );

        // プレリリースのみの場合は None
        let prerelease_only = r#"<feed>
  <entry>
    <id>tag:github.com,2008:Repository/12345/v2.0.0-alpha.1</id>
    <link href="https://github.com/org/repo/releases/tag/v2.0.0-alpha.1"/>
    <title>v2.0.0-alpha.1</title>
  </entry>
</feed>"#;
        assert_eq!(extract_latest_stable_version_from_atom(prerelease_only), None);
        assert_eq!(extract_latest_stable_version_from_atom(""), None);
    }

    #[test]
    fn test_evaluate_update_status_and_notification_actions() {
        let now = 1_700_000_000i64;
        let mut cfg = GadgetConfig::default();
        cfg.update_latest_version = Some("1.2.0".to_string());

        // 初期状態: バッジも吹き出しも表示
        let st1 = evaluate_update_status(&cfg, "1.1.11", now);
        assert!(st1.update_available);
        assert_eq!(st1.current_version, "1.1.11");
        assert_eq!(st1.latest_version, Some("1.2.0".to_string()));
        assert!(st1.show_badge);
        assert!(st1.show_bubble);
        assert_eq!(st1.distribution_url, RELEASE_DISTRIBUTION_URL);
        assert!(st1.notify_enabled);

        // shown 後: バッジは残るが吹き出しは抑制
        apply_update_notification_action_to_config(&mut cfg, "shown", Some("v1.2.0"), now);
        let st2 = evaluate_update_status(&cfg, "1.1.11", now + 10);
        assert!(st2.show_badge);
        assert!(!st2.show_bubble);

        // snooze: 24時間以内は吹き出し非表示、24時間経過後は再表示
        apply_update_notification_action_to_config(&mut cfg, "snooze", Some("1.2.0"), now);
        assert!(cfg.update_notified_version.is_none());
        let st_snoozed = evaluate_update_status(&cfg, "1.1.11", now + 3600);
        assert!(st_snoozed.show_badge);
        assert!(!st_snoozed.show_bubble);

        let st_after_24h = evaluate_update_status(&cfg, "1.1.11", now + UPDATE_SNOOZE_DURATION_SEC);
        assert!(st_after_24h.show_badge);
        assert!(st_after_24h.show_bubble);

        // skip: 同一バージョンは非表示、さらに新しいバージョン(1.3.0)が出たら再表示
        apply_update_notification_action_to_config(&mut cfg, "skip", Some("1.2.0"), now);
        let st_skipped = evaluate_update_status(&cfg, "1.1.11", now + UPDATE_SNOOZE_DURATION_SEC + 10);
        assert!(st_skipped.show_badge);
        assert!(!st_skipped.show_bubble);

        cfg.update_latest_version = Some("1.3.0".to_string());
        let st_newer = evaluate_update_status(&cfg, "1.1.11", now + UPDATE_SNOOZE_DURATION_SEC + 10);
        assert!(st_newer.show_badge);
        assert!(st_newer.show_bubble);

        // 設定 OFF で両方 false
        cfg.update_notify_enabled = false;
        let st_off = evaluate_update_status(&cfg, "1.1.11", now + UPDATE_SNOOZE_DURATION_SEC + 10);
        assert!(st_off.update_available);
        assert!(!st_off.show_badge);
        assert!(!st_off.show_bubble);
        assert!(!st_off.notify_enabled);

        // 同等または旧バージョンなら update_available = false
        cfg.update_notify_enabled = true;
        cfg.update_latest_version = Some("1.1.11".to_string());
        let st_same = evaluate_update_status(&cfg, "1.1.11", now);
        assert!(!st_same.update_available);
        assert!(!st_same.show_badge);
        assert!(!st_same.show_bubble);
    }

    #[test]
    fn test_should_fetch_update_intervals_and_force() {
        let now = 1_700_000_000i64;
        let mut cfg = GadgetConfig::default();

        // 初回（未チェック・未試行）は取得する
        assert!(should_fetch_update(&cfg, None, now, 0));

        // 前回チェックから6時間未満はスキップ
        cfg.update_last_checked_epoch = Some(now - (UPDATE_CHECK_INTERVAL_SEC - 1));
        assert!(!should_fetch_update(&cfg, None, now, 0));

        // 6時間以上経過しても失敗クールダウン（30分未満）中はスキップ
        cfg.update_last_checked_epoch = Some(now - UPDATE_CHECK_INTERVAL_SEC);
        assert!(!should_fetch_update(&cfg, None, now, now - (UPDATE_RETRY_COOLDOWN_SEC - 1)));

        // 両方経過すれば取得する
        assert!(should_fetch_update(&cfg, None, now, now - UPDATE_RETRY_COOLDOWN_SEC));

        // force_check = true は間隔・クールダウンを無視して取得
        cfg.update_last_checked_epoch = Some(now - 5);
        assert!(should_fetch_update(&cfg, Some(true), now, now - 5));

        // 通知設定 OFF 時は強制チェックでも取得しない
        cfg.update_notify_enabled = false;
        assert!(!should_fetch_update(&cfg, Some(true), now, 0));
    }

    #[test]
    fn test_validate_tts_endpoint_url() {
        assert_eq!(
            validate_tts_endpoint_url("  http://127.0.0.1:8080/tts  ").unwrap(),
            "http://127.0.0.1:8080/tts"
        );
        assert_eq!(
            validate_tts_endpoint_url("https://tts.example.local/tts").unwrap(),
            "https://tts.example.local/tts"
        );
        assert!(validate_tts_endpoint_url("").is_err());
        assert!(validate_tts_endpoint_url("   ").is_err());
        assert!(validate_tts_endpoint_url("file:///C:/test.mp3").is_err());
        assert!(validate_tts_endpoint_url("ftp://127.0.0.1/tts").is_err());
        assert!(validate_tts_endpoint_url("not-a-url").is_err());
    }

    #[test]
    fn test_tts_base_url_and_health_response_parsers() {
        assert_eq!(
            normalize_tts_base_url("http://127.0.0.1:8080/tts").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            normalize_tts_base_url("http://127.0.0.1:8080/health/").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            normalize_tts_base_url("https://tts.local:9000/").unwrap(),
            "https://tts.local:9000"
        );

        // VOICEVOX 稼働中
        let h_ok = parse_tts_health_response(
            200,
            r#"{"status":"ok","version":"0.2.0","backend":"voicevox","backend_ready":true}"#,
        );
        assert_eq!(h_ok.state, "ready");
        assert_eq!(h_ok.backend.as_deref(), Some("voicevox"));
        assert!(h_ok.message.contains("稼働中"));

        // エンジン未準備
        let h_not_ready = parse_tts_health_response(
            200,
            r#"{"status":"ok","version":"0.2.0","backend":"voicevox","backend_ready":false,"backend_error":"VOICEVOX not running"}"#,
        );
        assert_eq!(h_not_ready.state, "engine_not_ready");
        assert!(h_not_ready.message.contains("VOICEVOX not running"));

        // Irodori モデルロード中
        let h_irodori_loading = parse_tts_health_response(
            200,
            r#"{"status":"ok","version":"0.2.0","backend":"irodori","backend_ready":true,"irodori_loaded":false}"#,
        );
        assert_eq!(h_irodori_loading.state, "starting");
        assert!(h_irodori_loading.message.contains("Irodori-TTS"));

        // openai_compat（backend_ready 省略）
        let h_openai = parse_tts_health_response(
            200,
            r#"{"status":"ok","version":"0.2.0","backend":"openai_compat"}"#,
        );
        assert_eq!(h_openai.state, "ready");
        assert!(h_openai.message.contains("ブリッジ検出"));

        // 未検出 & 別サービス
        assert_eq!(parse_tts_health_response(0, "").state, "offline");
        assert_eq!(
            parse_tts_health_response(200, r#"{"hello":"world"}"#).state,
            "error"
        );
    }

    #[test]
    fn test_clamp_tts_timeout_sec() {
        assert_eq!(clamp_tts_timeout_sec(None), TTS_DEFAULT_TIMEOUT_SEC);
        assert_eq!(clamp_tts_timeout_sec(Some(0)), TTS_MIN_TIMEOUT_SEC);
        assert_eq!(clamp_tts_timeout_sec(Some(1)), TTS_MIN_TIMEOUT_SEC);
        assert_eq!(clamp_tts_timeout_sec(Some(15)), 15);
        assert_eq!(clamp_tts_timeout_sec(Some(120)), TTS_MAX_TIMEOUT_SEC);
    }

    #[test]
    fn test_detect_audio_mime_type() {
        assert_eq!(detect_audio_mime_type(b"RIFF\x24\x00\x00\x00WAVEfmt "), "audio/wav");
        assert_eq!(detect_audio_mime_type(b"OggS\x00\x02"), "audio/ogg");
        assert_eq!(detect_audio_mime_type(b"fLaC\x00\x00"), "audio/flac");
        assert_eq!(detect_audio_mime_type(b"ID3\x03\x00"), "audio/mpeg");
        assert_eq!(detect_audio_mime_type(&[0xFF, 0xFB, 0x90, 0x00]), "audio/mpeg");
    }

    #[test]
    fn test_clamp_session_logical_size() {
        // 4K (3840x2160 @ 150% = 論理 2560x1440): デフォルト 1024x768 はそのまま維持
        assert_eq!(
            clamp_session_logical_size(1024.0, 768.0, 3840, 2160, 1.5),
            (1024.0, 768.0)
        );
        // フルHD (1920x1080 @ 150% = 論理 1280x720): 高さ 768 は作業領域上限 (612) へクランプ
        assert_eq!(
            clamp_session_logical_size(1024.0, 768.0, 1920, 1080, 1.5),
            (1024.0, 612.0)
        );
        // 2K (1920x1080 @ 100%) に 4K 時代の巨大サイズ (2600x1600) が来ても 90%/85% 以内へクランプ
        assert_eq!(
            clamp_session_logical_size(2600.0, 1600.0, 1920, 1080, 1.0),
            (1728.0, 918.0)
        );
        // 極端に小さい値・NaN・不正スケールでも安全範囲へ収まる
        assert_eq!(
            clamp_session_logical_size(100.0, 100.0, 1920, 1080, 1.0),
            (480.0, 420.0)
        );
        assert_eq!(
            clamp_session_logical_size(f64::NAN, f64::INFINITY, 1920, 1080, 0.0),
            (1024.0, 768.0)
        );
    }

    #[test]
    fn test_lipsync_filename_png_decode_and_dir_inspect() {
        assert_eq!(validate_lipsync_filename("close.png").unwrap(), "close.png");
        assert_eq!(validate_lipsync_filename("  Speak_Open.PNG ").unwrap(), "speak_open.png");
        assert!(validate_lipsync_filename("../evil.png").is_err());
        assert!(validate_lipsync_filename("sub/close.png").is_err());
        assert!(validate_lipsync_filename("close.jpg").is_err());
        assert!(validate_lipsync_filename("").is_err());

        // 1x1 最小 PNG マジックバイト検証
        let fake_png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let valid_url = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(fake_png));
        assert_eq!(decode_png_data_url(&valid_url).unwrap(), fake_png);
        assert!(decode_png_data_url("data:image/jpeg;base64,AAAA").is_err());
        assert!(decode_png_data_url("data:image/png;base64,AAAA").is_err());

        // inspect_lipsync_dir: incomplete -> 2step -> 4step + blink
        let tmp_dir = std::env::temp_dir().join(format!("muse_lipsync_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();

        let st0 = inspect_lipsync_dir(&tmp_dir);
        assert_eq!(st0.ready_mode, "incomplete");
        assert!(!st0.has_close);

        fs::write(tmp_dir.join("close.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("speak_open.png"), fake_png).unwrap();
        let st2 = inspect_lipsync_dir(&tmp_dir);
        assert_eq!(st2.ready_mode, "2step");
        assert!(st2.has_close && st2.has_open && !st2.has_blink);

        fs::write(tmp_dir.join("small.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("mid.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("blink.png"), fake_png).unwrap();
        let st4 = inspect_lipsync_dir(&tmp_dir);
        assert_eq!(st4.ready_mode, "4step");
        assert!(st4.has_close && st4.has_small && st4.has_mid && st4.has_open && st4.has_blink);

        let pack = load_lipsync_pack_from_dir(&tmp_dir);
        assert_eq!(pack.ready_mode, "4step");
        assert!(pack.close.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack.small.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack.mid.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack.open.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack.blink.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack.mouth_open.is_none());

        // parts モード（目・口透過パーツ配置時は 4step より優先）
        fs::write(tmp_dir.join("mouth_open.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("mouth_half.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("eye_half.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("eye_close.png"), fake_png).unwrap();
        let st_parts = inspect_lipsync_dir(&tmp_dir);
        assert_eq!(st_parts.ready_mode, "parts");
        assert!(st_parts.has_eye_half && st_parts.has_eye_close);
        assert!(!st_parts.has_mouth_small && st_parts.has_mouth_mid && st_parts.has_mouth_open);

        let pack_parts = load_lipsync_pack_from_dir(&tmp_dir);
        assert_eq!(pack_parts.ready_mode, "parts");
        assert!(pack_parts.eye_half.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack_parts.eye_close.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack_parts.mouth_mid.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack_parts.mouth_open.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(pack_parts.mouth_small.is_none());
        // Issue #100 案4 予約: 感情別追加パーツ未配置時は空マップ
        assert!(pack_parts.emotion_parts.is_empty());

        // Issue #100 / Issue #128 案4: 拡張スロット（base / brow / eye / mouth_close / mouth / blush / mark）自動読込と angry 裏口不在検証
        fs::write(tmp_dir.join("emotion_happy_eye.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("emotion_sad_mouth.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("emotion_happy_base.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("emotion_sad_brow.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("emotion_happy_mouth_close.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("emotion_blush.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("emotion_mark_note.png"), fake_png).unwrap();
        fs::write(tmp_dir.join("emotion_angry_base.png"), fake_png).unwrap();
        let pack_with_emo = load_lipsync_pack_from_dir(&tmp_dir);
        assert_eq!(pack_with_emo.emotion_parts.len(), 7);
        for key in [
            "emotion_happy_eye",
            "emotion_sad_mouth",
            "emotion_happy_base",
            "emotion_sad_brow",
            "emotion_happy_mouth_close",
            "emotion_blush",
            "emotion_mark_note",
        ] {
            assert!(
                pack_with_emo
                    .emotion_parts
                    .get(key)
                    .unwrap()
                    .starts_with("data:image/png;base64,"),
                "missing emotion slot: {}",
                key
            );
        }
        assert!(!pack_with_emo.emotion_parts.contains_key("emotion_angry_base"));

        // プレビュー感情カテゴリ検証（6 感情のみ許可、angry は拒否）
        for valid in ["neutral", "happy", "gentle", "surprised", "sad", "serious"] {
            assert_eq!(validate_preview_emotion_category(valid).unwrap(), valid);
        }
        assert!(validate_preview_emotion_category("angry").is_err());
        assert!(validate_preview_emotion_category("unknown").is_err());

        // Issue #129 (Phase 1b): LipsyncStatus.emotion_part_files 検出と emotion_*.png 限定削除ガード
        let st_with_emo = inspect_lipsync_dir(&tmp_dir);
        assert!(st_with_emo.emotion_part_files.contains(&"emotion_happy_base.png".to_string()));
        assert!(st_with_emo.emotion_part_files.contains(&"emotion_sad_brow.png".to_string()));
        assert!(!st_with_emo.emotion_part_files.contains(&"emotion_angry_base.png".to_string()));

        // 基本パーツおよびパストラバーサルは物理拒否されること
        assert!(delete_emotion_lipsync_image_in_dir(&tmp_dir, "close.png").is_err());
        assert!(delete_emotion_lipsync_image_in_dir(&tmp_dir, "mouth_open.png").is_err());
        assert!(delete_emotion_lipsync_image_in_dir(&tmp_dir, "eye_close.png").is_err());
        assert!(delete_emotion_lipsync_image_in_dir(&tmp_dir, "../emotion_happy_base.png").is_err());
        assert!(tmp_dir.join("close.png").is_file());

        // emotion_*.png のみ安全に削除でき、一覧から消えること
        let st_after_del = delete_emotion_lipsync_image_in_dir(&tmp_dir, "emotion_happy_base.png").unwrap();
        assert!(!tmp_dir.join("emotion_happy_base.png").exists());
        assert!(!st_after_del.emotion_part_files.contains(&"emotion_happy_base.png".to_string()));
        assert!(st_after_del.emotion_part_files.contains(&"emotion_sad_brow.png".to_string()));

        // 目パーツのみ（口パーツなし）でも parts モードになること
        let eye_only_dir = tmp_dir.join("eye_only");
        fs::create_dir_all(&eye_only_dir).unwrap();
        fs::write(eye_only_dir.join("close.png"), fake_png).unwrap();
        fs::write(eye_only_dir.join("eye_close.png"), fake_png).unwrap();
        let st_eye_only = inspect_lipsync_dir(&eye_only_dir);
        assert_eq!(st_eye_only.ready_mode, "parts");
        assert!(st_eye_only.has_eye_close && !st_eye_only.has_mouth_open);

        // 口パーツのみ（目パーツなし）でも parts モードになること
        let mouth_only_dir = tmp_dir.join("mouth_only");
        fs::create_dir_all(&mouth_only_dir).unwrap();
        fs::write(mouth_only_dir.join("close.png"), fake_png).unwrap();
        fs::write(mouth_only_dir.join("mouth_open.png"), fake_png).unwrap();
        let st_mouth_only = inspect_lipsync_dir(&mouth_only_dir);
        assert_eq!(st_mouth_only.ready_mode, "parts");
        assert!(!st_mouth_only.has_eye_close && st_mouth_only.has_mouth_open);

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_stt_url_timeout_wav_and_response_parsers() {
        assert_eq!(
            normalize_stt_base_url("  http://127.0.0.1:8081/  ").unwrap(),
            "http://127.0.0.1:8081"
        );
        assert_eq!(
            normalize_stt_base_url("http://127.0.0.1:8081/stt").unwrap(),
            "http://127.0.0.1:8081"
        );
        assert_eq!(
            normalize_stt_base_url("https://stt.local/v1/health").unwrap(),
            "https://stt.local/v1"
        );
        assert!(normalize_stt_base_url("").is_err());
        assert!(normalize_stt_base_url("ftp://127.0.0.1:8081").is_err());

        assert_eq!(clamp_stt_timeout_sec(None), STT_DEFAULT_TIMEOUT_SEC);
        assert_eq!(clamp_stt_timeout_sec(Some(1)), STT_MIN_TIMEOUT_SEC);
        assert_eq!(clamp_stt_timeout_sec(Some(45)), 45);
        assert_eq!(clamp_stt_timeout_sec(Some(999)), STT_MAX_TIMEOUT_SEC);

        let mut valid_wav = vec![0u8; 44];
        valid_wav[0..4].copy_from_slice(b"RIFF");
        valid_wav[8..12].copy_from_slice(b"WAVE");
        assert!(validate_wav_bytes(&valid_wav).is_ok());
        assert!(validate_wav_bytes(&valid_wav[..20]).is_err());
        assert!(validate_wav_bytes(&[0u8; 44]).is_err());

        let h_ok = parse_stt_health_response(
            200,
            r#"{"status":"ok","model":"small","device":"cpu","compute_type":"int8"}"#,
        );
        assert_eq!(h_ok.state, "ready");
        assert_eq!(h_ok.model.as_deref(), Some("small"));

        let h_starting = parse_stt_health_response(503, r#"{"status":"starting"}"#);
        assert_eq!(h_starting.state, "starting");

        let h_downloading = parse_stt_health_response(
            503,
            r#"{"state":"downloading","download_progress":0.42}"#,
        );
        assert_eq!(h_downloading.state, "starting");
        assert!(h_downloading.message.contains("ダウンロード"));

        let h_warming = parse_stt_health_response(503, r#"{"state":"warming_up"}"#);
        assert_eq!(h_warming.state, "starting");
        assert!(h_warming.message.contains("ウォームアップ"));

        let h_other = parse_stt_health_response(200, r#"{"hello":"world"}"#);
        assert_eq!(h_other.state, "error");

        let h_offline = parse_stt_health_response(0, "");
        assert_eq!(h_offline.state, "offline");

        let t_ok = parse_stt_transcribe_response(
            200,
            r#"{"text":"  こんにちは  ","language":"ja","duration_sec":2.5}"#,
        )
        .unwrap();
        assert_eq!(t_ok.text, "こんにちは");
        assert_eq!(t_ok.language, "ja");

        let t_empty = parse_stt_transcribe_response(200, r#"{"text":"   ","language":"ja"}"#).unwrap();
        assert_eq!(t_empty.text, "");

        assert!(parse_stt_transcribe_response(400, r#"{"error":"invalid_wav"}"#).is_err());
        assert!(parse_stt_transcribe_response(503, "").is_err());
    }

    #[test]
    fn test_build_tts_request_json_three_states() {
        // 1. 未設定・空文字 → 省略されてブリッジ既定を使用
        let v1 = build_tts_request_json("こんにちは", None, Some("  "), None, Some("reply"), None, Some("muse"));
        assert_eq!(v1["text"], "こんにちは");
        assert!(v1.get("voice").is_none());
        assert!(v1.get("caption").is_none());
        assert!(v1.get("speaker").is_none());
        assert_eq!(v1["priority"], "reply");
        assert_eq!(v1["client_id"], "muse");

        // 2. "none" 明示無効化 → そのまま送信（空文字と区別される）
        let v2 = build_tts_request_json("テスト", Some("none"), Some("none"), Some(3), Some("monologue"), Some(30.0), Some("muse"));
        assert_eq!(v2["voice"], "none");
        assert_eq!(v2["caption"], "none");
        assert_eq!(v2["speaker"], 3);
        assert_eq!(v2["priority"], "monologue");
        assert_eq!(v2["max_wait_sec"], 30.0);

        // 3. 具体値指定 → トリムして送信
        let v3 = build_tts_request_json("おはよう", Some(" secretary "), Some(" 明るい声 "), None, None, None, None);
        assert_eq!(v3["voice"], "secretary");
        assert_eq!(v3["caption"], "明るい声");
    }

    #[test]
    fn test_write_plugin_configs_to_dir_persists_stt_recording_mode() {
        let dir = std::env::temp_dir().join(format!("muse_stt_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let setting_ptt = serde_json::json!({
            "avatar_name": "ラッキー",
            "stt": {
                "enabled": true,
                "endpoint_url": "http://127.0.0.1:8081",
                "timeout_sec": 30,
                "auto_send": false,
                "recording_mode": "ptt",
                "silence_auto_stop": true,
                "ptt_key": "ControlRight"
            }
        });
        let quotes = serde_json::json!({
            "touch_reactions": ["テスト"]
        });

        write_plugin_configs_to_dir(&dir, &setting_ptt, &quotes).unwrap();

        let saved_str = fs::read_to_string(dir.join("setting.json")).unwrap();
        let saved_val: serde_json::Value = serde_json::from_str(&saved_str).unwrap();
        assert_eq!(saved_val["avatar_name"], "ラッキー");
        assert_eq!(saved_val["stt"]["recording_mode"], "ptt");
        assert_eq!(saved_val["stt"]["silence_auto_stop"], true);
        assert_eq!(saved_val["stt"]["ptt_key"], "ControlRight");

        let saved_quotes_str = fs::read_to_string(dir.join("plugin").join("quotes.json")).unwrap();
        let saved_quotes: serde_json::Value = serde_json::from_str(&saved_quotes_str).unwrap();
        assert_eq!(saved_quotes["touch_reactions"][0], "テスト");

        let mut setting_toggle = saved_val.clone();
        setting_toggle["stt"]["recording_mode"] = serde_json::json!("toggle");
        write_plugin_configs_to_dir(&dir, &setting_toggle, &saved_quotes).unwrap();

        let reloaded_str = fs::read_to_string(dir.join("setting.json")).unwrap();
        let reloaded_val: serde_json::Value = serde_json::from_str(&reloaded_str).unwrap();
        assert_eq!(reloaded_val["stt"]["recording_mode"], "toggle");
        assert_eq!(reloaded_val["stt"]["ptt_key"], "ControlRight");
        assert_eq!(reloaded_val["avatar_name"], "ラッキー");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_session_webview_browser_args() {
        let expected: &[&str] = &[
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion",
            "--disable-backgrounding-occluded-windows",
            "--disable-renderer-backgrounding",
            "--disable-background-timer-throttling",
        ];
        // 完全一致 allowlist（UA 偽装や自動化検知回避フラグの混入を静的に禁止）
        assert_eq!(SESSION_WEBVIEW_BROWSER_ARGS, expected);

        let args = session_webview_browser_args();
        let tokens: Vec<&str> = args.split_whitespace().collect();
        assert_eq!(tokens, expected);
        let unique: std::collections::HashSet<&str> = tokens.iter().copied().collect();
        assert_eq!(unique.len(), tokens.len());

        let lower = args.to_ascii_lowercase();
        for forbidden in [
            "--user-agent",
            "--disable-blink-features",
            "--enable-automation",
            "--remote-debugging-port",
            "--headless",
        ] {
            assert!(
                !lower.contains(forbidden),
                "SESSION_WEBVIEW_BROWSER_ARGS に禁止フラグが含まれています: {}",
                forbidden
            );
        }
    }

    #[test]
    fn test_power_resume_debounce_logic() {
        assert!(should_accept_power_resume_event(0, 1_000, 10_000));
        assert!(!should_accept_power_resume_event(1_000, 5_000, 10_000));
        assert!(!should_accept_power_resume_event(1_000, 10_999, 10_000));
        assert!(should_accept_power_resume_event(1_000, 11_000, 10_000));
    }

    #[test]
    fn test_power_resume_retry_schedule() {
        assert_eq!(plan_power_resume_retry_delay_ms(0), Some(3_000));
        assert_eq!(plan_power_resume_retry_delay_ms(1), Some(4_000));
        assert_eq!(plan_power_resume_retry_delay_ms(2), Some(8_000));
        assert_eq!(plan_power_resume_retry_delay_ms(3), None);
    }

    #[test]
    fn test_is_session_foreground_active() {
        // 非表示・最小化は常に false（リカバリ許可）
        assert!(!is_session_foreground_active(false, false, false, false));
        assert!(!is_session_foreground_active(false, false, true, true));
        assert!(!is_session_foreground_active(true, true, true, true));
        // 表示されているが他ウィンドウの裏側（非フォーカス）は false（非表示と同格としてリカバリ許可）
        assert!(!is_session_foreground_active(true, false, false, false));
        // 表示中かつフォーカスあり（OS または DOM）のみ true（リロード抑止）
        assert!(is_session_foreground_active(true, false, true, false));
        assert!(is_session_foreground_active(true, false, false, true));
        assert!(is_session_foreground_active(true, false, true, true));
    }

    #[test]
    fn test_stale_generating_after_resume_detection() {
        // 非表示・下書きなし・MCP待機なし・生成中継続・テキスト不変 => 固着と判定
        assert!(is_stale_generating_after_resume(
            Some("前回の返答"),
            Some("前回の返答"),
            true,
            false,
            false,
            false
        ));
        // テキストが進捗している場合は固着ではない
        assert!(!is_stale_generating_after_resume(
            Some("生成中..."),
            Some("生成中...さらに追記"),
            true,
            false,
            false,
            false
        ));
        // 表示中・下書きあり・MCP待機中は常に保護（false）
        assert!(!is_stale_generating_after_resume(
            Some("a"),
            Some("a"),
            true,
            true,
            false,
            false
        ));
        assert!(!is_stale_generating_after_resume(
            Some("a"),
            Some("a"),
            true,
            false,
            true,
            false
        ));
        assert!(!is_stale_generating_after_resume(
            Some("a"),
            Some("a"),
            true,
            false,
            false,
            true
        ));
    }

    #[test]
    fn test_validate_and_resolve_default_session_url_for_specs() {
        let gem = &provider::GEMINI_PROVIDER;
        let muse = &provider::MUSE_PROVIDER;

        // 空文字はリセット (Ok(None))
        assert_eq!(validate_and_normalize_default_session_url_for_spec("", gem).unwrap(), None);
        assert_eq!(validate_and_normalize_default_session_url_for_spec("   ", gem).unwrap(), None);

        // Gemini の /app および専用 Gem URL は許可
        assert_eq!(
            validate_and_normalize_default_session_url_for_spec(
                "https://gemini.google.com/gem/review-gem-123",
                gem
            )
            .unwrap(),
            Some("https://gemini.google.com/gem/review-gem-123".to_string())
        );
        assert_eq!(
            validate_and_normalize_default_session_url_for_spec(
                "https://gemini.google.com/u/1/gem/abc",
                gem
            )
            .unwrap(),
            Some("https://gemini.google.com/u/1/gem/abc".to_string())
        );

        // 不正スキーム・別ホストは拒否
        assert!(validate_and_normalize_default_session_url_for_spec("http://gemini.google.com/app", gem).is_err());
        assert!(validate_and_normalize_default_session_url_for_spec("https://accounts.google.com/signin", gem).is_err());
        assert!(validate_and_normalize_default_session_url_for_spec("https://evil.example.com/gem/1", gem).is_err());
        assert!(validate_and_normalize_default_session_url_for_spec("not-a-url", gem).is_err());

        // Muse ではカスタム起動 URL 非対応
        assert!(validate_and_normalize_default_session_url_for_spec("https://muse.ai/chat", muse).is_err());

        // resolve_session_start_url_for_spec のフォールバック検証
        let mut cfg = GadgetConfig::default();
        assert_eq!(resolve_session_start_url_for_spec(&cfg, gem), "https://gemini.google.com/app");
        assert_eq!(resolve_session_start_url_for_spec(&cfg, muse), "https://muse.ai/?__pwa=1");

        cfg.default_session_url = Some("https://gemini.google.com/gem/review-gem-123".to_string());
        assert_eq!(
            resolve_session_start_url_for_spec(&cfg, gem),
            "https://gemini.google.com/gem/review-gem-123"
        );
        assert_eq!(resolve_session_start_url_for_spec(&cfg, muse), "https://muse.ai/?__pwa=1");

        cfg.default_session_url = Some("https://evil.example.com/phish".to_string());
        assert_eq!(resolve_session_start_url_for_spec(&cfg, gem), "https://gemini.google.com/app");

        // 本ドメイン復帰判定（manual_login 2FA 解除条件用）
        assert!(is_on_provider_primary_domain("https://gemini.google.com/app", gem));
        assert!(is_on_provider_primary_domain("https://gemini.google.com/gem/abc", gem));
        assert!(!is_on_provider_primary_domain("https://accounts.google.com/v3/signin", gem));
        assert!(!is_on_provider_primary_domain("https://www.google.com/sorry", gem));
        assert!(!is_on_provider_primary_domain("https://muse.ai/?__pwa=1", gem));
        assert!(is_on_provider_primary_domain("https://muse.ai/?__pwa=1", muse));
        assert!(!is_on_provider_primary_domain("https://accounts.google.com/", muse));

        // Google 本人確認後の sign_in_no_continue 自動復帰判定（可視限定＆最大2回上限）
        let landed = tauri::Url::parse("https://myaccount.google.com/?utm_source=sign_in_no_continue&hl=ja").unwrap();
        let verify = tauri::Url::parse("https://myaccount.google.com/verification/selfie/precollection?utm_source=sign_in_no_continue").unwrap();
        let normal_myaccount = tauri::Url::parse("https://myaccount.google.com/security").unwrap();
        assert!(should_auto_return_from_post_login_landing(&landed, gem));
        assert!(!should_auto_return_from_post_login_landing(&verify, gem));
        assert!(!should_auto_return_from_post_login_landing(&normal_myaccount, gem));
        assert!(!should_auto_return_from_post_login_landing(&landed, muse));

        // 非表示（バックグラウンド）では自動復帰しない
        assert_eq!(
            decide_post_login_auto_return(&landed, gem, false, 0),
            PostLoginAutoReturnDecision::Ignore
        );
        // 可視中は 0回目・1回目のみ自動復帰、2回目以降は上限到達で停止
        assert_eq!(
            decide_post_login_auto_return(&landed, gem, true, 0),
            PostLoginAutoReturnDecision::AutoReturn
        );
        assert_eq!(
            decide_post_login_auto_return(&landed, gem, true, 1),
            PostLoginAutoReturnDecision::AutoReturn
        );
        assert_eq!(
            decide_post_login_auto_return(&landed, gem, true, 2),
            PostLoginAutoReturnDecision::LimitReached
        );
    }

    #[test]
    fn test_issue93_pre_send_prepare_outcome_and_recovery_predicate() {
        // タイムアウト定数（進行中リロード待機 10s / リカバリ総上限 20s）
        assert_eq!(PRE_SEND_RELOAD_WAIT_TIMEOUT_SECS, 10);
        assert_eq!(PRE_SEND_RECOVERY_TOTAL_TIMEOUT_SECS, 20);

        // Ready / Reloaded / SkippedOrFailed は送信続行可能 (None)
        assert!(PreSendPrepareOutcome::Ready.not_sent_retryable_error().is_none());
        assert!(PreSendPrepareOutcome::Reloaded.not_sent_retryable_error().is_none());
        assert!(PreSendPrepareOutcome::SkippedOrFailed.not_sent_retryable_error().is_none());

        // ReloadStillInProgress / RecoveryTimedOut は「未送信で安全に再送可能」エラーを返す
        let reload_err = PreSendPrepareOutcome::ReloadStillInProgress
            .not_sent_retryable_error()
            .expect("ReloadStillInProgress must return fail-fast error");
        assert!(reload_err.contains("[NOT_SENT:RELOAD_IN_PROGRESS]"));
        assert!(reload_err.contains("未送信"));

        let timeout_err = PreSendPrepareOutcome::RecoveryTimedOut
            .not_sent_retryable_error()
            .expect("RecoveryTimedOut must return fail-fast error");
        assert!(timeout_err.contains("[NOT_SENT:RECOVERY_TIMEOUT]"));
        assert!(timeout_err.contains("未送信"));

        // 保留フラグが false のときは一切リロード対象にしない
        assert!(!should_run_pre_send_resume_recovery(false, false, false, false));
        assert!(!should_run_pre_send_resume_recovery(false, true, false, false));

        // 保留フラグが true のとき:
        // - 非表示 (visible=false) -> 対象
        assert!(should_run_pre_send_resume_recovery(true, false, false, false));
        // - 最小化 (visible=true, minimized=true) -> 対象
        assert!(should_run_pre_send_resume_recovery(true, true, true, false));
        // - 他ウィンドウ背面遮蔽 (visible=true, minimized=false, focused=false) -> 対象 (Issue #93 の主シナリオ)
        assert!(should_run_pre_send_resume_recovery(true, true, false, false));
        // - フォアグラウンド操作中 (visible=true, minimized=false, focused=true) -> 非対象
        assert!(!should_run_pre_send_resume_recovery(true, true, false, true));
    }

    #[test]
    fn test_issue115_provider_isolated_avatar_videos_separate_working_mp4() {
        let tmp_base = std::env::temp_dir().join(format!(
            "muse_issue115_isolated_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_base);

        let muse_avatars = tmp_base.join("appdata_muse").join("avatars");
        let gemini_avatars = tmp_base.join("appdata_gemini").join("avatars");
        let exe_dir = tmp_base.join("exe_root");
        let legacy_shared = exe_dir.join("avatars");

        fs::create_dir_all(muse_avatars.join("plugin")).unwrap();
        fs::create_dir_all(gemini_avatars.join("plugin")).unwrap();
        fs::create_dir_all(legacy_shared.join("plugin")).unwrap();

        // 各プロファイルに異なる working.mp4 / idle.mp4 を配置し、Muse と旧共通フォルダのみ plugin/working.mp4 を持つ
        fs::write(muse_avatars.join("idle.mp4"), b"MUSE_IDLE").unwrap();
        fs::write(muse_avatars.join("working.mp4"), b"MUSE_WORKING").unwrap();
        fs::write(muse_avatars.join("plugin").join("working.mp4"), b"MUSE_PLUGIN_WORKING").unwrap();

        fs::write(gemini_avatars.join("idle.mp4"), b"GEMINI_IDLE").unwrap();
        fs::write(gemini_avatars.join("working.mp4"), b"GEMINI_WORKING").unwrap();

        fs::write(legacy_shared.join("working.mp4"), b"LEGACY_WORKING").unwrap();
        fs::write(legacy_shared.join("plugin").join("working.mp4"), b"LEGACY_PLUGIN_WORKING").unwrap();

        let muse_dirs = collect_avatar_video_dirs_for_spec(
            &provider::MUSE_PROVIDER,
            &muse_avatars,
            Some(&exe_dir),
        );
        let gemini_dirs = collect_avatar_video_dirs_for_spec(
            &provider::GEMINI_PROVIDER,
            &gemini_avatars,
            Some(&exe_dir),
        );

        // Gemini の探索先に旧共通フォルダや Muse フォルダが混入しないこと
        assert_eq!(gemini_dirs, vec![gemini_avatars.clone()]);
        assert_eq!(muse_dirs, vec![muse_avatars.clone(), legacy_shared.clone()]);

        let muse_pack = load_avatar_video_pack_from_dirs(
            &muse_dirs,
            load_plugin_configs_from_dirs(&muse_dirs),
        );
        let gemini_pack = load_avatar_video_pack_from_dirs(
            &gemini_dirs,
            load_plugin_configs_from_dirs(&gemini_dirs),
        );

        let b64 = |raw: &[u8]| format!("data:video/mp4;base64,{}", BASE64_STANDARD.encode(raw));
        assert_eq!(muse_pack.working, b64(b"MUSE_WORKING"));
        assert_eq!(muse_pack.idle, b64(b"MUSE_IDLE"));
        assert_eq!(muse_pack.plugins.len(), 1);
        assert_eq!(muse_pack.plugins[0].name, "working.mp4");
        assert_eq!(muse_pack.plugins[0].data_url, b64(b"MUSE_PLUGIN_WORKING"));

        // Gemini は自プロファイルの working.mp4 のみを読み込み、Muse / 旧共通の plugin/working.mp4 を一切拾わない
        assert_eq!(gemini_pack.working, b64(b"GEMINI_WORKING"));
        assert_eq!(gemini_pack.idle, b64(b"GEMINI_IDLE"));
        assert!(gemini_pack.plugins.is_empty());

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_issue115_migration_legacy_shared_folder_present_and_absent() {
        let tmp_base = std::env::temp_dir().join(format!(
            "muse_issue115_migration_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_base);

        let muse_avatars = tmp_base.join("appdata_muse").join("avatars");
        let gemini_avatars = tmp_base.join("appdata_gemini").join("avatars");
        let exe_dir = tmp_base.join("exe_root");
        let legacy_shared = exe_dir.join("avatars");

        fs::create_dir_all(muse_avatars.join("plugin")).unwrap();
        fs::create_dir_all(gemini_avatars.join("plugin")).unwrap();

        // ケース1: 旧共通フォルダが存在しない場合 → Muse/Gemini ともに空（静止画アバターフォールバック）
        let muse_dirs_no_legacy = collect_avatar_video_dirs_for_spec(
            &provider::MUSE_PROVIDER,
            &muse_avatars,
            Some(&exe_dir),
        );
        let gemini_dirs_no_legacy = collect_avatar_video_dirs_for_spec(
            &provider::GEMINI_PROVIDER,
            &gemini_avatars,
            Some(&exe_dir),
        );
        assert_eq!(muse_dirs_no_legacy, vec![muse_avatars.clone()]);
        assert_eq!(gemini_dirs_no_legacy, vec![gemini_avatars.clone()]);

        let muse_pack_empty = load_avatar_video_pack_from_dirs(
            &muse_dirs_no_legacy,
            load_plugin_configs_from_dirs(&muse_dirs_no_legacy),
        );
        let gemini_pack_empty = load_avatar_video_pack_from_dirs(
            &gemini_dirs_no_legacy,
            load_plugin_configs_from_dirs(&gemini_dirs_no_legacy),
        );
        assert!(muse_pack_empty.idle.is_empty());
        assert!(muse_pack_empty.working.is_empty());
        assert!(muse_pack_empty.plugins.is_empty());
        assert!(gemini_pack_empty.idle.is_empty());
        assert!(gemini_pack_empty.working.is_empty());
        assert!(gemini_pack_empty.plugins.is_empty());

        let muse_info_no_legacy = build_avatar_dir_info_for_spec(
            &provider::MUSE_PROVIDER,
            &muse_avatars,
            Some(&exe_dir),
        );
        assert_eq!(muse_info_no_legacy.legacy_fallback_dir, None);
        assert!(!muse_info_no_legacy.legacy_fallback_has_videos);

        // ケース2: 旧共通フォルダに setting.json のみ存在（NSIS同梱直後など、動画なし）→ has_videos は false
        fs::create_dir_all(legacy_shared.join("plugin")).unwrap();
        fs::write(
            legacy_shared.join("setting.json"),
            r#"{"avatar_name":"レガシーラッキー"}"#,
        )
        .unwrap();
        let muse_info_json_only = build_avatar_dir_info_for_spec(
            &provider::MUSE_PROVIDER,
            &muse_avatars,
            Some(&exe_dir),
        );
        assert!(muse_info_json_only.legacy_fallback_dir.is_some());
        assert!(!muse_info_json_only.legacy_fallback_has_videos);

        // ケース3: 旧共通フォルダに動画あり（既存ユーザー移行ケース）
        fs::write(legacy_shared.join("idle.mp4"), b"LEGACY_IDLE").unwrap();
        fs::write(legacy_shared.join("working.mp4"), b"LEGACY_WORKING").unwrap();
        fs::write(
            legacy_shared.join("plugin").join("legacy_dance.mp4"),
            b"LEGACY_DANCE",
        )
        .unwrap();

        let muse_dirs_with_legacy = collect_avatar_video_dirs_for_spec(
            &provider::MUSE_PROVIDER,
            &muse_avatars,
            Some(&exe_dir),
        );
        let gemini_dirs_with_legacy = collect_avatar_video_dirs_for_spec(
            &provider::GEMINI_PROVIDER,
            &gemini_avatars,
            Some(&exe_dir),
        );

        let muse_pack_migrated = load_avatar_video_pack_from_dirs(
            &muse_dirs_with_legacy,
            load_plugin_configs_from_dirs(&muse_dirs_with_legacy),
        );
        let gemini_pack_isolated = load_avatar_video_pack_from_dirs(
            &gemini_dirs_with_legacy,
            load_plugin_configs_from_dirs(&gemini_dirs_with_legacy),
        );

        let b64 = |raw: &[u8]| format!("data:video/mp4;base64,{}", BASE64_STANDARD.encode(raw));
        // Muse は旧共通フォルダへ読み取り専用フォールバックし、既存動画をそのまま再生可能
        assert_eq!(muse_pack_migrated.idle, b64(b"LEGACY_IDLE"));
        assert_eq!(muse_pack_migrated.working, b64(b"LEGACY_WORKING"));
        assert_eq!(muse_pack_migrated.plugins.len(), 1);
        assert_eq!(muse_pack_migrated.plugins[0].name, "legacy_dance.mp4");
        assert_eq!(
            muse_pack_migrated.setting.get("avatar_name").and_then(|v| v.as_str()),
            Some("レガシーラッキー")
        );

        // Gemini は旧共通フォルダの動画も設定も一切引き継がず、動画なし＝静止画フォールバックを維持
        assert!(gemini_pack_isolated.idle.is_empty());
        assert!(gemini_pack_isolated.working.is_empty());
        assert!(gemini_pack_isolated.plugins.is_empty());
        assert_ne!(
            gemini_pack_isolated.setting.get("avatar_name").and_then(|v| v.as_str()),
            Some("レガシーラッキー")
        );

        // 設定画面向け情報API: Muse は旧フォルダ動画ありフラグ true、Gemini は常に None / false
        let muse_info_with_videos = build_avatar_dir_info_for_spec(
            &provider::MUSE_PROVIDER,
            &muse_avatars,
            Some(&exe_dir),
        );
        assert_eq!(
            muse_info_with_videos.legacy_fallback_dir.as_deref(),
            Some(legacy_shared.to_string_lossy().as_ref())
        );
        assert!(muse_info_with_videos.legacy_fallback_has_videos);

        let gemini_info_with_videos = build_avatar_dir_info_for_spec(
            &provider::GEMINI_PROVIDER,
            &gemini_avatars,
            Some(&exe_dir),
        );
        assert_eq!(gemini_info_with_videos.legacy_fallback_dir, None);
        assert!(!gemini_info_with_videos.legacy_fallback_has_videos);

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_resolve_session_status_flags() {
        // 非表示は常に visible=false, focused=false
        assert_eq!(resolve_session_status_flags(false, false, false), (false, false, false));
        assert_eq!(resolve_session_status_flags(false, false, true), (false, false, false));
        assert_eq!(resolve_session_status_flags(false, true, true), (false, false, true));
        // 最小化中は raw_visible=true でも実質非表示扱い (Issue #120)
        assert_eq!(resolve_session_status_flags(true, true, false), (false, false, true));
        assert_eq!(resolve_session_status_flags(true, true, true), (false, false, true));
        // 裏側で開いたまま（visible=true, minimized=false, focused=false）
        assert_eq!(resolve_session_status_flags(true, false, false), (true, false, false));
        // 前面フォーカス中（visible=true, minimized=false, focused=true）
        assert_eq!(resolve_session_status_flags(true, false, true), (true, true, false));
    }

    #[test]
    fn test_bridge_title_router_ignores_normal_titles_and_routes_by_nonce() {
        let router = BridgeTitleRouter::new();
        // 通常ページタイトルは完全に無視されること (Issue #124)
        assert!(!router.deliver("Google Gemini"));
        assert!(!router.deliver("会話タイトル - Google Gemini"));
        assert!(!router.deliver("Muse AI - Session"));

        // 登録済み nonce へ応答が届き、直後に通常タイトルが割り込んでも破壊されないこと
        let mut rx1 = router.register("res:n1");
        assert!(!router.deliver("Google Gemini"));
        assert!(router.deliver("__MASCOT_RES__:n1:%7B%22ok%22%3Atrue%7D"));
        assert!(!router.deliver("Google Gemini"));
        assert_eq!(
            rx1.try_recv().unwrap(),
            "__MASCOT_RES__:n1:%7B%22ok%22%3Atrue%7D"
        );

        // 応答が先に到着した場合もバッファ経由で取りこぼさないこと
        assert!(router.deliver("__MASCOT_CHUNK__:n2:0:abc"));
        let mut rx_chunk = router.register("chunk:n2:0");
        assert_eq!(rx_chunk.try_recv().unwrap(), "__MASCOT_CHUNK__:n2:0:abc");

        // タイムアウト時の cancel でスロットが確実に掃除されること
        let _rx_timeout = router.register("res:n3");
        router.cancel("res:n3");
        let g = router.inner.lock().unwrap();
        assert!(!g.waiters.contains_key("res:n3"));
        assert!(!g.buffered.contains_key("res:n3"));
    }

    #[test]
    fn test_issue134_diagnostic_sanitizer_and_elapsed_tracker() {
        // 既知の列挙値のみ通過し、任意の会話本文・自由文言は必ず "unknown" へ丸められること
        assert_eq!(sanitize_diagnostic_enum(Some("visible")), "visible");
        assert_eq!(sanitize_diagnostic_enum(Some("hidden")), "hidden");
        assert_eq!(sanitize_diagnostic_enum(Some("idle")), "idle");
        assert_eq!(sanitize_diagnostic_enum(Some("button")), "button");
        assert_eq!(sanitize_diagnostic_enum(Some("enter")), "enter");
        assert_eq!(sanitize_diagnostic_enum(Some("秘密の会話本文テキスト")), "unknown");
        assert_eq!(sanitize_diagnostic_enum(Some("思考中: ユーザーの質問...")), "unknown");
        assert_eq!(sanitize_diagnostic_enum(None), "unknown");

        // 経過秒トラッカー（未記録=None、逆行=None、正常=差分秒）
        let tracker = AtomicU64::new(0);
        assert_eq!(elapsed_secs_since_atomic(&tracker, 1000), None);
        tracker.store(900, Ordering::Release);
        assert_eq!(elapsed_secs_since_atomic(&tracker, 1000), Some(100));
        assert_eq!(elapsed_secs_since_atomic(&tracker, 850), None);

        // PreSendPrepareOutcome ログ用ラベル
        assert_eq!(PreSendPrepareOutcome::Ready.as_log_label(), "ready");
        assert_eq!(PreSendPrepareOutcome::Reloaded.as_log_label(), "reloaded");
        assert_eq!(PreSendPrepareOutcome::RecoveryTimedOut.as_log_label(), "recovery_timed_out");
    }

    #[test]
    fn test_issue134_noactivate_wake_decision_and_restore() {
        // gap 算出: 非フォーカス時は last_send と unfocused の小さい方、
        // 最小化中の is_focused=true 誤検知時は last_send を優先する
        assert_eq!(compute_send_gap_secs(Some(120), Some(900), false), 120);
        assert_eq!(compute_send_gap_secs(Some(900), Some(120), false), 120);
        assert_eq!(compute_send_gap_secs(Some(644), Some(0), true), 644);
        assert_eq!(compute_send_gap_secs(None, Some(900), false), 900);
        assert_eq!(compute_send_gap_secs(None, None, false), 0);

        // 復元ポーリング判定: 世代競合・ユーザー操作・生成中継続・完了復元・deadline復元
        assert_eq!(
            evaluate_restore_poll_decision(1, 2, false, false, false, false),
            RestorePollDecision::Superseded
        );
        assert_eq!(
            evaluate_restore_poll_decision(2, 2, true, true, false, false),
            RestorePollDecision::KeepForUser
        );
        assert_eq!(
            evaluate_restore_poll_decision(2, 2, false, true, false, false),
            RestorePollDecision::KeepWaiting
        );
        assert_eq!(
            evaluate_restore_poll_decision(2, 2, false, false, true, false),
            RestorePollDecision::Restore("reply_completed")
        );
        assert_eq!(
            evaluate_restore_poll_decision(2, 2, false, true, false, true),
            RestorePollDecision::Restore("deadline")
        );

        // 復元所有権引き継ぎ: 既存ウェイク中に gap 不足の新規送信が来ても元の was_minimized / was_visible を維持する
        let prev = NoActivateWakeRestore {
            was_visible: false,
            was_minimized: true,
            was_focused: false,
            show_ret: 1,
            generation: 10,
        };
        assert_eq!(
            inherit_wake_restore_state(Some(prev), 11, None),
            Some(NoActivateWakeRestore {
                was_visible: false,
                was_minimized: true,
                was_focused: false,
                show_ret: 1,
                generation: 11,
            })
        );
        assert_eq!(
            inherit_wake_restore_state(Some(prev), 12, Some(2)),
            Some(NoActivateWakeRestore {
                was_visible: false,
                was_minimized: true,
                was_focused: false,
                show_ret: 2,
                generation: 12,
            })
        );
        assert_eq!(inherit_wake_restore_state(None, 12, None), None);

        // 送信前ウェイク: 10分(600s)以上 かつ (非表示 or 最小化) かつ フルスクリーン外
        // （Windows では最小化中でも session.is_focused() が true を返すことがあるため、可視非最小化のみ除外）
        assert!(should_wake_before_send(600, false, true, false, false));
        assert!(should_wake_before_send(644, false, true, true, false));
        assert!(should_wake_before_send(900, false, false, false, false));
        assert!(should_wake_before_send(900, true, true, false, false));
        assert!(!should_wake_before_send(599, false, true, false, false));
        assert!(!should_wake_before_send(900, true, false, false, false));
        assert!(!should_wake_before_send(900, true, false, true, false));
        assert!(!should_wake_before_send(900, false, true, false, true));

        // 18秒警告時ウェイク: 未試行 かつ 5分(300s)以上 かつ (非表示 or 最小化) かつ フルスクリーン外
        assert!(should_wake_on_stall_warning(false, 300, false, true, false, false));
        assert!(should_wake_on_stall_warning(false, 450, false, true, true, false));
        assert!(should_wake_on_stall_warning(false, 450, false, false, false, false));
        assert!(!should_wake_on_stall_warning(true, 900, false, true, false, false));
        assert!(!should_wake_on_stall_warning(false, 299, false, true, false, false));
        assert!(!should_wake_on_stall_warning(false, 450, true, false, false, false));
        assert!(!should_wake_on_stall_warning(false, 450, false, true, false, true));

        // 復元判定: ユーザーが新たにフォーカス/前面化していたら絶対に戻さない
        // （ただしウェイク前から focused=true が誤検知されていた最小化状態は foreground でない限り戻す）
        assert_eq!(should_restore_window_after_wake(false, true, false, false, false), Some("minimize"));
        assert_eq!(should_restore_window_after_wake(false, true, true, true, false), Some("minimize"));
        assert_eq!(should_restore_window_after_wake(false, false, false, false, false), Some("hide"));
        assert_eq!(should_restore_window_after_wake(true, false, false, false, false), None);
        assert_eq!(should_restore_window_after_wake(false, true, false, true, false), None);
        assert_eq!(should_restore_window_after_wake(false, true, true, true, true), None);

        // Issue #146: ウェイクスキップ理由の分類（既存条件と完全一致）
        assert_eq!(classify_wake_skip_reason(true, 900, 600, false, true, false), Some("already_attempted"));
        assert_eq!(classify_wake_skip_reason(false, 900, 600, false, true, true), Some("user_busy_fullscreen"));
        assert_eq!(classify_wake_skip_reason(false, 900, 600, true, false, false), Some("already_visible"));
        assert_eq!(classify_wake_skip_reason(false, 120, 600, false, true, false), Some("gap_below_threshold"));
        assert_eq!(classify_wake_skip_reason(false, 900, 600, false, true, false), None);
    }

    #[test]
    fn test_issue136_thread_id_validation() {
        assert!(is_valid_thread_id("abc123_DEF-456"));
        assert!(is_valid_thread_id("a1"));
        assert!(!is_valid_thread_id(""));
        assert!(!is_valid_thread_id("a"));
        assert!(!is_valid_thread_id("https://evil.example/app/1234"));
        assert!(!is_valid_thread_id("//evil.example/1234"));
        assert!(!is_valid_thread_id("../settings"));
        assert!(!is_valid_thread_id("id/with/slash"));
        assert!(!is_valid_thread_id("id with space"));
    }

    #[test]
    fn test_issue161_server_error_auto_reload_guard_priority_and_logged_out_isolation() {
        // 1. 最優先ガード: ChallengeGate / health_challenged 中は 5xx でも絶対にリロードしない
        assert_eq!(
            decide_server_error_auto_reload(true, false, "error", false, false, "http_5xx", false, false),
            ServerErrorReloadDecision::Skip("challenge_blocked")
        );
        assert_eq!(
            decide_server_error_auto_reload(false, true, "error", false, false, "http_5xx", false, false),
            ServerErrorReloadDecision::Skip("challenge_blocked")
        );

        // 2. 第2優先ガード: 明示ログイン画面・logged_out は 5xx が混在していても絶対にリロードしない
        assert_eq!(
            decide_server_error_auto_reload(false, false, "logged_out", false, false, "http_5xx", false, false),
            ServerErrorReloadDecision::Skip("logged_out")
        );
        assert_eq!(
            decide_server_error_auto_reload(false, false, "error", true, false, "http_5xx", false, false),
            ServerErrorReloadDecision::Skip("logged_out")
        );

        // 3. フォアグラウンド表示中・チャット入力欄生存中・非エラー画面・クールダウン中はリロードしない
        assert_eq!(
            decide_server_error_auto_reload(false, false, "error", false, false, "http_5xx", true, false),
            ServerErrorReloadDecision::Skip("session_foreground_active")
        );
        assert_eq!(
            decide_server_error_auto_reload(false, false, "ready", false, true, "http_5xx", false, false),
            ServerErrorReloadDecision::Skip("chat_input_ready")
        );
        assert_eq!(
            decide_server_error_auto_reload(false, false, "ready", false, false, "none", false, false),
            ServerErrorReloadDecision::Skip("not_server_error_page")
        );
        assert_eq!(
            decide_server_error_auto_reload(false, false, "error", false, false, "http_5xx", false, true),
            ServerErrorReloadDecision::Skip("cooldown_active")
        );

        // 4. すべての安全ガードを通過した http_5xx / chrome_error のみリロード許可
        assert_eq!(
            decide_server_error_auto_reload(false, false, "error", false, false, "http_5xx", false, false),
            ServerErrorReloadDecision::Reload {
                error_kind: "http_5xx".to_string()
            }
        );
        assert_eq!(
            decide_server_error_auto_reload(false, false, "error", false, false, "chrome_error", false, false),
            ServerErrorReloadDecision::Reload {
                error_kind: "chrome_error".to_string()
            }
        );
    }

    #[test]
    fn test_issue161_usage_limit_intentional_skip_and_cache_fallback_serde() {
        // 意図的スキップ・ログイン画面・チャレンジ中は失敗カウント対象外
        assert!(is_usage_limit_intentional_skip("guard_skip(passive=false,gen=true):cached", false, false, false));
        assert!(is_usage_limit_intentional_skip("aborted_visible_limit_wait:cached", false, false, false));
        assert!(is_usage_limit_intentional_skip("dialog_open_fallback(snap=test):cached", false, false, false));
        assert!(is_usage_limit_intentional_skip("no_settings_btn(err=none):empty", true, false, false));
        assert!(is_usage_limit_intentional_skip("no_settings_btn(err=none):empty", false, true, false));
        assert!(is_usage_limit_intentional_skip("no_settings_btn(err=http_5xx):empty", false, false, true));

        // 500 等で設定ボタン不在・モーダル未取得は実失敗扱い（カウント対象）
        assert!(!is_usage_limit_intentional_skip("no_settings_btn(err=http_5xx,status=500):empty", false, false, false));
        assert!(!is_usage_limit_intentional_skip("modal_no_limit(general=false):empty", false, false, false));

        // ブラウザエラー URL 判定
        assert!(is_browser_error_url("chrome-error://chromewebdata/"));
        assert!(is_browser_error_url("edge-error://edgewebdata/"));
        assert!(is_browser_error_url("about:neterror?e=dnsNotFound"));
        assert!(!is_browser_error_url("https://muse.ai/?__pwa=1"));

        // 旧 gadget_config.json からの後方互換デシリアライズ確認
        let legacy_json = r#"{"plan_name":"無料プラン","used_percent":97,"remaining_percent":3,"reset_text":"","updated_at":"2026-12-30 14:30"}"#;
        let parsed: UsageLimitInfo = serde_json::from_str(legacy_json).unwrap();
        assert!(!parsed.from_cache_fallback);
        assert!(!parsed.fetch_skipped);
        let serialized = serde_json::to_string(&parsed).unwrap();
        assert!(!serialized.contains("from_cache_fallback"));
        assert!(!serialized.contains("fetch_skipped"));
    }
}
