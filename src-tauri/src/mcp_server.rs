use crate::{
    ensure_session_window, evaluate_challenge_from_bridge_value,
    is_user_in_fullscreen_or_presentation, load_config_internal,
    prepare_session_before_bridge_send, provider, run_bridge_action, safety,
    send_message_via_bridge_with_diag, should_wake_on_stall_warning,
    spawn_noactivate_wake_restore_task, try_show_session_noactivate, update_config_internal,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use uuid::Uuid;

#[allow(dead_code)]
pub const DEFAULT_MCP_PORT: u16 = 18765;
const PROTOCOL_VERSION: &str = "2025-03-26";
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_STORED_JOBS: usize = 50;
const JOB_MAX_AGE_SECS: u64 = 300;
const DEFAULT_WAIT_SECONDS: u64 = 30;
const MAX_WAIT_SECONDS: u64 = 60;
pub(crate) const DELIVERY_EARLY_WARN_SECS: u64 = 18;
pub(crate) const SEND_STALLED_IDLE_FAIL_SECS: u64 = 90;
pub(crate) const SENDING_IDLE_STALL_FAIL_SECS: u64 = 90;
pub(crate) const IDLE_GEN_SUSPECT_LOG_SECS: u64 = 35;
pub(crate) const DELIVERY_UNCONFIRMED_ERROR_PREFIX: &str = "[DELIVERY_UNCONFIRMED]";
pub(crate) const SEND_STALLED_IDLE_ERROR_PREFIX: &str = "[SEND_STALLED_IDLE]";
pub(crate) const STAGE_WAKE_INTERNAL_PATH: &str = "/internal/stage/wake_session";
pub(crate) const STAGE_EXCHANGE_TOKEN_PATH: &str = "/internal/stage/exchange_token";
#[cfg(windows)]
const CDP_FOCUS_EMULATION_METHOD: &str = "Emulation.setFocusEmulationEnabled";
#[cfg(windows)]
const CDP_FOCUS_EMULATION_TIMEOUT_MS: u64 = 2000;

/// Issue #153: `Emulation.setFocusEmulationEnabled` 用の CDP パラメータ JSON を返す。
pub(crate) fn cdp_focus_emulation_params_json(enabled: bool) -> &'static str {
    if enabled {
        r#"{"enabled":true}"#
    } else {
        r#"{"enabled":false}"#
    }
}

/// Issue #153: CDP フォーカスエミュレートを有効化してよいか判定する。
/// Muse 専用とし、ChallengeGate 検知中は絶対に介入しない。
pub(crate) fn should_enable_cdp_focus_emulation(provider_key: &str, challenge_blocked: bool) -> bool {
    provider_key == "muse" && !challenge_blocked
}

/// Issue #153: 送信時限定スコープのネスト・多重解放を防ぐ参照カウンタ。
struct CdpFocusRefCounter(AtomicUsize);

impl CdpFocusRefCounter {
    const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// 0 -> 1 の遷移時のみ true（CDP 有効化を実行すべき）を返す。
    fn acquire_should_enable(&self) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst) == 0
    }

    /// 1 -> 0 の遷移時のみ true（CDP 無効化を実行すべき）を返す。アンダーフロー時は false。
    fn release_should_disable(&self) -> bool {
        let mut current = self.0.load(Ordering::SeqCst);
        loop {
            if current == 0 {
                return false;
            }
            match self.0.compare_exchange(
                current,
                current - 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return current == 1,
                Err(actual) => current = actual,
            }
        }
    }

    #[cfg(test)]
    fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

static CDP_FOCUS_REFCOUNT: CdpFocusRefCounter = CdpFocusRefCounter::new();

#[cfg(windows)]
async fn call_session_cdp_focus_emulation(
    session: &tauri::WebviewWindow,
    enabled: bool,
) -> Result<(), String> {
    let params_json = cdp_focus_emulation_params_json(enabled);
    let (tx, rx) = oneshot::channel::<Result<(), String>>();
    let tx_slot = Arc::new(Mutex::new(Some(tx)));
    let tx_cb = Arc::clone(&tx_slot);

    let invoke_res = session.with_webview(move |wv| {
        let handler = webview2_com::CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
            move |hr, _result_json| {
                let outcome = if hr.is_ok() {
                    Ok(())
                } else {
                    Err(format!("cdp_callback_hresult={:?}", hr))
                };
                if let Ok(mut slot) = tx_cb.lock() {
                    if let Some(sender) = slot.take() {
                        let _ = sender.send(outcome);
                    }
                }
                Ok(())
            },
        ));
        let call_res: Result<(), String> = unsafe {
            wv.controller()
                .CoreWebView2()
                .map_err(|e| format!("core_webview2_err={}", e))
                .and_then(|core| {
                    let method = windows_core::HSTRING::from(CDP_FOCUS_EMULATION_METHOD);
                    let params = windows_core::HSTRING::from(params_json);
                    core.CallDevToolsProtocolMethod(&method, &params, &handler)
                        .map_err(|e| format!("call_cdp_err={}", e))
                })
        };
        if let Err(err_msg) = call_res {
            if let Ok(mut slot) = tx_slot.lock() {
                if let Some(sender) = slot.take() {
                    let _ = sender.send(Err(err_msg));
                }
            }
        }
    });

    if let Err(e) = invoke_res {
        return Err(format!("with_webview_err={}", e));
    }

    match tokio::time::timeout(Duration::from_millis(CDP_FOCUS_EMULATION_TIMEOUT_MS), rx).await {
        Ok(Ok(res)) => res,
        Ok(Err(_)) => Err("cdp_channel_closed".to_string()),
        Err(_) => Err("cdp_timeout_2000ms".to_string()),
    }
}

#[cfg(not(windows))]
async fn call_session_cdp_focus_emulation(
    _session: &tauri::WebviewWindow,
    _enabled: bool,
) -> Result<(), String> {
    Ok(())
}

/// Issue #153: MCP 送信開始〜監視終了の間だけ `Emulation.setFocusEmulationEnabled(true)` を適用し、
/// 正常完了・エラー・タイムアウト・Drop のいずれの経路でも必ず `false` へ戻す RAII ガード。
struct CdpFocusEmulationGuard {
    app: AppHandle,
    active: bool,
    trigger: String,
}

impl CdpFocusEmulationGuard {
    async fn acquire(app: &AppHandle, session: &tauri::WebviewWindow, trigger: &str) -> Self {
        let provider_key = provider::current_provider().key;
        let challenge_blocked = safety::is_challenge_blocked();
        if !should_enable_cdp_focus_emulation(provider_key, challenge_blocked) {
            if provider_key == "muse" && challenge_blocked {
                crate::append_recovery_log(
                    app,
                    "cdp_focus_emulation_skipped",
                    &format!("reason=challenge_gate, trigger={}", trigger),
                );
            }
            return Self {
                app: app.clone(),
                active: false,
                trigger: trigger.to_string(),
            };
        }

        if CDP_FOCUS_REFCOUNT.acquire_should_enable() {
            let visible = session.is_visible().unwrap_or(false);
            let focused = session.is_focused().unwrap_or(false);
            match call_session_cdp_focus_emulation(session, true).await {
                Ok(()) => {
                    crate::append_recovery_log(
                        app,
                        "cdp_focus_emulation",
                        &format!(
                            "action=enable, ok=true, visible={}, focused={}, trigger={}",
                            visible, focused, trigger
                        ),
                    );
                }
                Err(err) => {
                    crate::append_recovery_log(
                        app,
                        "cdp_focus_emulation",
                        &format!(
                            "action=enable, ok=false, visible={}, focused={}, trigger={}, err={}",
                            visible, focused, trigger, err
                        ),
                    );
                }
            }
        }

        Self {
            app: app.clone(),
            active: true,
            trigger: trigger.to_string(),
        }
    }

    async fn release(&mut self, reason: &str) {
        if !self.active {
            return;
        }
        self.active = false;
        if CDP_FOCUS_REFCOUNT.release_should_disable() {
            if let Some(session) = self.app.get_webview_window("session") {
                let visible = session.is_visible().unwrap_or(false);
                let focused = session.is_focused().unwrap_or(false);
                match call_session_cdp_focus_emulation(&session, false).await {
                    Ok(()) => {
                        crate::append_recovery_log(
                            &self.app,
                            "cdp_focus_emulation",
                            &format!(
                                "action=disable, ok=true, visible={}, focused={}, trigger={}, reason={}",
                                visible, focused, self.trigger, reason
                            ),
                        );
                    }
                    Err(err) => {
                        crate::append_recovery_log(
                            &self.app,
                            "cdp_focus_emulation",
                            &format!(
                                "action=disable, ok=false, visible={}, focused={}, trigger={}, reason={}, err={}",
                                visible, focused, self.trigger, reason, err
                            ),
                        );
                    }
                }
            }
        }
    }
}

impl Drop for CdpFocusEmulationGuard {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        if CDP_FOCUS_REFCOUNT.release_should_disable() {
            let app = self.app.clone();
            let trigger = self.trigger.clone();
            tauri::async_runtime::spawn(async move {
                if let Some(session) = app.get_webview_window("session") {
                    let visible = session.is_visible().unwrap_or(false);
                    let focused = session.is_focused().unwrap_or(false);
                    match call_session_cdp_focus_emulation(&session, false).await {
                        Ok(()) => {
                            crate::append_recovery_log(
                                &app,
                                "cdp_focus_emulation",
                                &format!(
                                    "action=disable, ok=true, visible={}, focused={}, trigger={}, reason=drop_guard",
                                    visible, focused, trigger
                                ),
                            );
                        }
                        Err(err) => {
                            crate::append_recovery_log(
                                &app,
                                "cdp_focus_emulation",
                                &format!(
                                    "action=disable, ok=false, visible={}, focused={}, trigger={}, reason=drop_guard, err={}",
                                    visible, focused, trigger, err
                                ),
                            );
                        }
                    }
                }
            });
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct McpServerStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub endpoint_url: String,
    pub auth_token: String,
    pub last_error: Option<String>,
    pub active_job_id: Option<String>,
    #[serde(default)]
    pub stage_bridge_enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum JobStatus {
    Pending,
    Completed,
    Failed,
}

#[derive(Clone, Debug)]
pub struct McpJob {
    pub job_id: String,
    pub sent_at: Instant,
    pub anchor_user_index: isize,
    pub seen_user_at_tail: bool,
    pub baseline_total_count: usize,
    pub baseline_assistant_count: usize,
    pub baseline_user_count: usize,
    pub baseline_last_user_index: isize,
    pub baseline_assistant_text: Option<String>,
    pub sent_text_chars: usize,
    pub early_stall_warned: bool,
    stage_lease_id: Option<String>,
    stalled_now: bool,
    unknown_since: Option<Instant>,
    pub observed_generating: bool,
    /// 送信登録から最初に生成中（working / stopボタン等）を検知した経過秒（Issue #146）
    pub first_working_elapsed_secs: Option<u64>,
    /// 非 busy（idle 等）のまま is_generating=true が閾値秒継続した疑いログを出力済みか（Issue #147）
    pub idle_gen_suspect_logged: bool,
    /// `delivery=sending` かつアバター非 busy が連続開始した経過秒（連続滞留計測用・Issue #147）
    pub sending_idle_since_secs: Option<u64>,
    /// 非 busy かつ `is_generating=true` が連続開始した経過秒（連続滞留計測用・Issue #147）
    pub idle_gen_since_secs: Option<u64>,
    /// 最終観測したアバター状態（終了ログ用・Issue #147）
    pub last_observed_state: String,
    /// 最終観測した配信ステータス（終了ログ用・Issue #147）
    pub last_observed_delivery: String,
    /// 終了ログ（完了・失敗・タイムアウト・スイープ失効）を1回だけ出力するためのガード（Issue #147）
    pub terminal_logged: bool,
    /// 舞台参加中の 18 秒停滞フォールバック通知を 1 job につき最大 1 回に抑えるガード（Issue #149）
    pub stage_tray_notified: bool,
    pub pre_send_gap_secs: u64,
    pub noactivate_wake_attempted: bool,
    pub status: JobStatus,
    pub reply_text: Option<String>,
    pub error_message: Option<String>,
    pub last_observed_assistant_text: Option<String>,
    pub stable_poll_count: u8,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct BridgeMessageItem {
    pub role: String,
    pub text: String,
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct BridgeMessagesMeta {
    pub total_count: usize,
    pub assistant_count: usize,
    pub user_count: usize,
    pub last_user_index: isize,
    pub last_assistant_index: isize,
    pub latest_assistant: Option<BridgeMessageItem>,
    #[serde(default)]
    pub messages: Vec<BridgeMessageItem>,
    #[serde(default)]
    pub delivery_status: Option<String>,
    #[serde(default)]
    pub delivery_detail: Option<String>,
    #[serde(default)]
    pub is_generating: Option<bool>,
    #[serde(default)]
    pub stop_button_diag: Option<String>,
}

#[derive(Default)]
struct JobStore {
    jobs: HashMap<String, McpJob>,
    order: VecDeque<String>,
}

#[derive(Clone, Debug)]
struct ExpiredPendingJobLog {
    job_id: String,
    elapsed_secs: u64,
    chars: usize,
    last_state: String,
    last_delivery: String,
    observed_generating: bool,
}

static MCP_RECOVERY_LOG_PATH: OnceLock<std::path::PathBuf> = OnceLock::new();

fn log_expired_pending_jobs(app: Option<&AppHandle>, expired: &[ExpiredPendingJobLog], reason: &str) {
    let provider_key = provider::current_provider().key;
    for item in expired {
        let detail = format!(
            "provider={}, job_id={}, reason={}, chars={}, elapsed_secs={}, last_state={}, last_delivery={}, observed_generating={}",
            provider_key,
            item.job_id,
            reason,
            item.chars,
            item.elapsed_secs,
            item.last_state,
            item.last_delivery,
            item.observed_generating
        );
        if let Some(a) = app {
            crate::append_recovery_log(a, "mcp_job_timeout", &detail);
        } else if let Some(path) = MCP_RECOVERY_LOG_PATH.get() {
            crate::append_recovery_log_to_path(path, "mcp_job_timeout", &detail);
        }
    }
}

impl JobStore {
    fn insert(&mut self, job: McpJob) {
        let id = job.job_id.clone();
        if !self.jobs.contains_key(&id) {
            self.order.push_back(id.clone());
        }
        self.jobs.insert(id, job);
        while self.order.len() > MAX_STORED_JOBS {
            if let Some(oldest) = self.order.pop_front() {
                self.jobs.remove(&oldest);
            }
        }
    }

    fn latest_job_id(&self) -> Option<String> {
        self.order.back().cloned()
    }

    fn can_wake_stage_job(&self, job_id: &str, lease_id: &str) -> bool {
        self.order.back().is_some_and(|id| id == job_id)
            && self.jobs.get(job_id).is_some_and(|job| {
                job.stage_lease_id.as_deref() == Some(lease_id)
                    && job.sent_at.elapsed().as_secs() < JOB_MAX_AGE_SECS
                    && ((job.status == JobStatus::Pending && job.stalled_now)
                        || job.unknown_since.is_some())
            })
    }

    fn active_pending_job_id_with_expired(&mut self) -> (Option<String>, Vec<ExpiredPendingJobLog>) {
        let mut expired_ids = Vec::new();
        for (id, job) in &self.jobs {
            if job.status == JobStatus::Pending
                && job.sent_at.elapsed() >= Duration::from_secs(JOB_MAX_AGE_SECS)
            {
                expired_ids.push(id.clone());
            }
        }
        let mut expired_logs = Vec::new();
        for id in expired_ids {
            if let Some(job) = self.jobs.get_mut(&id) {
                let provider_name = crate::provider::current_provider().display_name;
                job.status = JobStatus::Failed;
                job.error_message = Some(format!(
                    "{} からの返信待ちが制限時間（5分）を超過したためタイムアウトしました。",
                    provider_name
                ));
                if !job.terminal_logged {
                    job.terminal_logged = true;
                    expired_logs.push(ExpiredPendingJobLog {
                        job_id: job.job_id.clone(),
                        elapsed_secs: job.sent_at.elapsed().as_secs(),
                        chars: job.sent_text_chars,
                        last_state: job.last_observed_state.clone(),
                        last_delivery: job.last_observed_delivery.clone(),
                        observed_generating: job.observed_generating,
                    });
                }
            }
        }
        let active = self
            .order
            .iter()
            .rev()
            .find(|id| {
                self.jobs
                    .get(*id)
                    .map(|j| j.status == JobStatus::Pending)
                    .unwrap_or(false)
            })
            .cloned();
        (active, expired_logs)
    }
}

struct ServerRuntime {
    running: bool,
    port: u16,
    auth_token: String,
    last_error: Option<String>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    stopped_rx: Option<oneshot::Receiver<()>>,
    sessions: HashSet<String>,
}

impl Default for ServerRuntime {
    fn default() -> Self {
        Self {
            running: false,
            port: provider::current_provider().default_mcp_port,
            auth_token: String::new(),
            last_error: None,
            shutdown_tx: None,
            stopped_rx: None,
            sessions: HashSet::new(),
        }
    }
}

pub fn should_skip_mcp_rebind(
    running: bool,
    cur_port: u16,
    cur_token: &str,
    next_enabled: bool,
    next_port: u16,
    next_token: &str,
) -> bool {
    running
        && next_enabled
        && cur_port == next_port
        && !next_token.is_empty()
        && constant_time_eq(cur_token.as_bytes(), next_token.as_bytes())
}

static SERVER_RUNTIME: OnceLock<Mutex<ServerRuntime>> = OnceLock::new();
static JOB_STORE: OnceLock<Mutex<JobStore>> = OnceLock::new();
static LIFECYCLE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static MCP_SEND_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

pub(crate) const MCP_SEND_IN_FLIGHT_ERROR: &str =
    "[NOT_SENT:SEND_IN_FLIGHT] 別の MCP メッセージを送信処理中です。このメッセージは未送信のため、少し待ってから安全に再送できます。";

/// MCP 送信（送信前リカバリ〜ブリッジ送信〜ジョブ登録）の並行実行を防ぐ RAII ガード (Issue #93)。
/// 正常終了・早期 return・エラー伝播（`?`）いずれの経路でも Drop で確実に解放される。
pub(crate) struct McpSendInFlightGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> McpSendInFlightGuard<'a> {
    pub(crate) fn try_acquire(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self { flag })
    }
}

impl Drop for McpSendInFlightGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

fn runtime_mutex() -> &'static Mutex<ServerRuntime> {
    SERVER_RUNTIME.get_or_init(|| Mutex::new(ServerRuntime::default()))
}

fn job_store_mutex() -> &'static Mutex<JobStore> {
    JOB_STORE.get_or_init(|| Mutex::new(JobStore::default()))
}

fn lifecycle_lock() -> &'static tokio::sync::Mutex<()> {
    LIFECYCLE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// 32 バイトの暗号論的乱数から 64 文字の小文字 hex トークンを生成する。
pub fn generate_auth_token() -> String {
    let mut buf = [0u8; 32];
    if getrandom::fill(&mut buf).is_err() {
        // フォールバックとして UUID v4 を 2 つ連結
        return format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    }
    let mut out = String::with_capacity(64);
    for b in buf {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

/// タイミング攻撃を避けるための定数時間バイト列比較。
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 現在 pending 中の MCP ジョブが存在するか（自動リロードやウェイク干渉抑止用）。
pub fn has_pending_job() -> bool {
    let (has_active, expired) = if let Ok(mut store) = job_store_mutex().lock() {
        let (active, exp) = store.active_pending_job_id_with_expired();
        (active.is_some(), exp)
    } else {
        (false, Vec::new())
    };
    if !expired.is_empty() {
        log_expired_pending_jobs(None, &expired, "ttl_300s_sweep_has_pending");
    }
    has_active
}

/// チャレンジ検知時に進行中の全 MCP ジョブを即座に失敗終了する（再試行禁止エラー明示）。
pub fn fail_all_pending_jobs_for_challenge(error_msg: &str) {
    let mut failed_logs = Vec::new();
    if let Ok(mut store) = job_store_mutex().lock() {
        for job in store.jobs.values_mut() {
            if job.status == JobStatus::Pending {
                job.status = JobStatus::Failed;
                job.error_message = Some(error_msg.to_string());
                if !job.terminal_logged {
                    job.terminal_logged = true;
                    failed_logs.push(ExpiredPendingJobLog {
                        job_id: job.job_id.clone(),
                        elapsed_secs: job.sent_at.elapsed().as_secs(),
                        chars: job.sent_text_chars,
                        last_state: job.last_observed_state.clone(),
                        last_delivery: job.last_observed_delivery.clone(),
                        observed_generating: job.observed_generating,
                    });
                }
            }
        }
    }
    if !failed_logs.is_empty() {
        log_expired_pending_jobs(None, &failed_logs, "challenge_gate_blocked");
    }
}

pub fn endpoint_url_for_port(port: u16) -> String {
    format!("http://127.0.0.1:{}/mcp", port)
}

pub fn init_from_config(app: AppHandle) {
    if let Some(log_path) = provider::resolve_provider_log_path(&app) {
        let _ = MCP_RECOVERY_LOG_PATH.set(log_path);
    }
    let mut cfg = load_config_internal(&app);
    if cfg.mcp_port < 1024 {
        cfg.mcp_port = provider::current_provider().default_mcp_port;
    }
    if cfg.mcp_enabled
        && cfg
            .mcp_auth_token
            .as_deref()
            .map(|t| t.trim().is_empty())
            .unwrap_or(true)
    {
        let new_tok = generate_auth_token();
        cfg = update_config_internal(&app, |c| {
            c.mcp_auth_token = Some(new_tok.clone());
        });
    }

    let enabled = cfg.mcp_enabled;
    let port = cfg.mcp_port;
    let token = cfg.mcp_auth_token.clone().unwrap_or_default();

    tauri::async_runtime::spawn(async move {
        let status = apply_config(&app, enabled, port, Some(token)).await;
        if enabled {
            if let Some(ref err_msg) = status.last_error {
                crate::append_recovery_log(
                    &app,
                    "mcp_bind_failed_degraded",
                    &format!("port={}, err={}", port, err_msg),
                );
                let app_notify = app.clone();
                let msg = format!(
                    "MCP サーバーの起動に失敗しました（ポート {} / {}）。マスコット本体は通常どおり動作します。設定画面でポートを変更してください。",
                    port, err_msg
                );
                tokio::time::sleep(Duration::from_secs(3)).await;
                if let Some(main_win) = tauri::Manager::get_webview_window(&app_notify, "main") {
                    let _ = tauri::Emitter::emit(
                        &main_win,
                        "startup-warning",
                        serde_json::json!({ "kind": "mcp_bind", "message": msg }),
                    );
                }
            }
        }
    });
}

pub async fn apply_config(
    app: &AppHandle,
    enabled: bool,
    port: u16,
    auth_token: Option<String>,
) -> McpServerStatus {
    let _guard = lifecycle_lock().lock().await;

    let effective_token = auth_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default();

    // 同一ポート・同一トークンで既に稼働中なら不要な再バインド（os error 10048 競合）を避ける
    let should_skip = if let Ok(rt) = runtime_mutex().lock() {
        should_skip_mcp_rebind(
            rt.running,
            rt.port,
            &rt.auth_token,
            enabled,
            port,
            &effective_token,
        )
    } else {
        false
    };
    if should_skip {
        return get_status(app);
    }

    let (prev_tx, prev_stopped_rx) = if let Ok(mut rt) = runtime_mutex().lock() {
        rt.running = false;
        rt.last_error = None;
        rt.sessions.clear();
        (rt.shutdown_tx.take(), rt.stopped_rx.take())
    } else {
        (None, None)
    };

    if let Some(tx) = prev_tx {
        let _ = tx.send(());
        if let Some(rx) = prev_stopped_rx {
            let _ = tokio::time::timeout(Duration::from_millis(500), rx).await;
        } else {
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }

    if !enabled {
        crate::stage_bridge::force_exit_stage_participation(app, "mcp_stopped");
        if let Ok(mut rt) = runtime_mutex().lock() {
            rt.running = false;
            rt.port = port;
            rt.auth_token = effective_token.clone();
            rt.last_error = None;
        }
        return get_status(app);
    }

    if effective_token.is_empty() {
        let err = "MCP 認証トークンが未設定のため起動できません。".to_string();
        if let Ok(mut rt) = runtime_mutex().lock() {
            rt.running = false;
            rt.port = port;
            rt.auth_token = String::new();
            rt.last_error = Some(err);
        }
        return get_status(app);
    }

    let bind_addr = format!("127.0.0.1:{}", port);
    match TcpListener::bind(&bind_addr).await {
        Ok(listener) => {
            let (tx, mut rx) = oneshot::channel::<()>();
            let (stopped_tx, stopped_rx) = oneshot::channel::<()>();
            if let Ok(mut rt) = runtime_mutex().lock() {
                rt.running = true;
                rt.port = port;
                rt.auth_token = effective_token;
                rt.last_error = None;
                rt.shutdown_tx = Some(tx);
                rt.stopped_rx = Some(stopped_rx);
            }

            let app_clone = app.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.try_recv() {
                        Ok(()) | Err(tokio::sync::oneshot::error::TryRecvError::Closed) => break,
                        Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
                    }
                    match tokio::time::timeout(Duration::from_millis(50), listener.accept()).await {
                        Ok(Ok((stream, _addr))) => {
                            let app_req = app_clone.clone();
                            tauri::async_runtime::spawn(async move {
                                handle_tcp_connection(stream, app_req).await;
                            });
                        }
                        Ok(Err(e)) => {
                            if let Ok(mut rt) = runtime_mutex().lock() {
                                rt.running = false;
                                rt.last_error = Some(format!("MCP accept エラー: {}", e));
                            }
                            break;
                        }
                        Err(_) => {
                            // 50ms ごとに shutdown シグナルを確認
                        }
                    }
                }
                drop(listener);
                let _ = stopped_tx.send(());
            });
        }
        Err(e) => {
            let err_msg = format!(
                "ポート {} のバインドに失敗しました（他プロセスが使用中の可能性があります）: {}",
                port, e
            );
            if let Ok(mut rt) = runtime_mutex().lock() {
                rt.running = false;
                rt.port = port;
                rt.auth_token = effective_token;
                rt.last_error = Some(err_msg);
            }
        }
    }

    get_status(app)
}

pub fn get_status(app: &AppHandle) -> McpServerStatus {
    let cfg = load_config_internal(app);
    let (active_job_id, expired) = if let Ok(mut store) = job_store_mutex().lock() {
        store.active_pending_job_id_with_expired()
    } else {
        (None, Vec::new())
    };
    if !expired.is_empty() {
        log_expired_pending_jobs(Some(app), &expired, "ttl_300s_sweep_status");
    }

    let (running, last_error, runtime_port, runtime_token) =
        if let Ok(rt) = runtime_mutex().lock() {
            (
                rt.running,
                rt.last_error.clone(),
                rt.port,
                rt.auth_token.clone(),
            )
        } else {
            (false, None, cfg.mcp_port, String::new())
        };

    let port = if running { runtime_port } else { cfg.mcp_port };
    let auth_token = if !runtime_token.is_empty() {
        runtime_token
    } else {
        cfg.mcp_auth_token.unwrap_or_default()
    };

    McpServerStatus {
        enabled: cfg.mcp_enabled,
        running,
        port,
        endpoint_url: endpoint_url_for_port(port),
        auth_token,
        last_error,
        active_job_id,
        stage_bridge_enabled: cfg.stage_bridge_enabled,
    }
}

// =========================================================================
// HTTP パーサ & セキュリティ検証
// =========================================================================

#[derive(Debug, PartialEq)]
pub struct HttpRejection {
    pub status_code: u16,
    pub reason: &'static str,
    pub message: String,
    pub extra_headers: Vec<(&'static str, String)>,
}

pub fn validate_http_request(
    method: &str,
    target: &str,
    headers: &HashMap<String, String>,
    expected_port: u16,
    expected_token: &str,
) -> Result<(), HttpRejection> {
    // 1. Host ヘッダ検証 (DNS Rebinding 対策)
    let host = headers.get("host").map(|s| s.trim()).unwrap_or("");
    let expected_ip = format!("127.0.0.1:{}", expected_port);
    let expected_localhost = format!("localhost:{}", expected_port);
    if !host.eq_ignore_ascii_case(&expected_ip) && !host.eq_ignore_ascii_case(&expected_localhost)
    {
        return Err(HttpRejection {
            status_code: 403,
            reason: "Forbidden",
            message: "Forbidden: Invalid Host header".to_string(),
            extra_headers: vec![],
        });
    }

    // 2. Origin ヘッダ拒否 (ブラウザからのクロスオリジン CSRF 対策)
    if headers.contains_key("origin") {
        return Err(HttpRejection {
            status_code: 403,
            reason: "Forbidden",
            message: "Forbidden: Browser Origin header is not allowed".to_string(),
            extra_headers: vec![],
        });
    }

    let path_only = target.split('?').next().unwrap_or(target);

    // 2.5. ワンタイム引換コード交換経路（Host/Origin 検証済み・POST 限定・引換コード自体で認証）
    if path_only == STAGE_EXCHANGE_TOKEN_PATH {
        if method != "POST" {
            return Err(HttpRejection {
                status_code: 405,
                reason: "Method Not Allowed",
                message: "Method Not Allowed: Only POST is supported for /internal/stage/exchange_token".to_string(),
                extra_headers: vec![("Allow", "POST".to_string())],
            });
        }
        return Ok(());
    }

    // 3. Bearer トークン検証 (必須 + 定数時間比較。固定トークンまたは Issue #3 短命トークンを許可)
    let auth_val = headers.get("authorization").map(|s| s.trim()).unwrap_or("");
    let provided_token = auth_val
        .strip_prefix("Bearer ")
        .or_else(|| auth_val.strip_prefix("bearer "))
        .map(|s| s.trim())
        .unwrap_or("");
    let fixed_ok = !expected_token.is_empty()
        && !provided_token.is_empty()
        && constant_time_eq(provided_token.as_bytes(), expected_token.as_bytes());
    let short_ok = !provided_token.is_empty()
        && crate::stage_bridge::is_valid_stage_short_token(provided_token);
    if !fixed_ok && !short_ok {
        return Err(HttpRejection {
            status_code: 401,
            reason: "Unauthorized",
            message: "Unauthorized: Invalid or missing Bearer token".to_string(),
            extra_headers: vec![("WWW-Authenticate", "Bearer".to_string())],
        });
    }

    // 4. パス検証 (/mcp または舞台バックエンド専用 /internal/stage/wake_session のみ許可)
    if path_only == STAGE_WAKE_INTERNAL_PATH {
        if method != "POST" {
            return Err(HttpRejection {
                status_code: 405,
                reason: "Method Not Allowed",
                message: "Method Not Allowed: Only POST is supported for /internal/stage/wake_session".to_string(),
                extra_headers: vec![("Allow", "POST".to_string())],
            });
        }
        return Ok(());
    }
    if path_only != "/mcp" {
        return Err(HttpRejection {
            status_code: 404,
            reason: "Not Found",
            message: "Not Found: Use /mcp endpoint".to_string(),
            extra_headers: vec![],
        });
    }

    // 5. メソッド検証 (POST / DELETE のみ許可、GET 等は 405)
    if method != "POST" && method != "DELETE" {
        return Err(HttpRejection {
            status_code: 405,
            reason: "Method Not Allowed",
            message: "Method Not Allowed: Use POST /mcp or DELETE /mcp".to_string(),
            extra_headers: vec![("Allow", "POST, DELETE".to_string())],
        });
    }

    Ok(())
}

async fn read_http_request(
    stream: &mut TcpStream,
) -> Result<(String, String, HashMap<String, String>, Vec<u8>), HttpRejection> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    let read_line_len = tokio::time::timeout(
        Duration::from_secs(10),
        reader.read_line(&mut request_line),
    )
    .await
    .map_err(|_| HttpRejection {
        status_code: 408,
        reason: "Request Timeout",
        message: "Request timeout".to_string(),
        extra_headers: vec![],
    })?
    .map_err(|e| HttpRejection {
        status_code: 400,
        reason: "Bad Request",
        message: format!("Read error: {}", e),
        extra_headers: vec![],
    })?;

    if read_line_len == 0 {
        return Err(HttpRejection {
            status_code: 400,
            reason: "Bad Request",
            message: "Empty request".to_string(),
            extra_headers: vec![],
        });
    }

    let mut parts = request_line.trim_end_matches(['\r', '\n']).split_whitespace();
    let method = parts.next().unwrap_or("").to_uppercase();
    let target = parts.next().unwrap_or("").to_string();
    let _version = parts.next().unwrap_or("");
    if method.is_empty() || target.is_empty() {
        return Err(HttpRejection {
            status_code: 400,
            reason: "Bad Request",
            message: "Malformed HTTP request line".to_string(),
            extra_headers: vec![],
        });
    }

    let mut headers = HashMap::new();
    let mut total_header_bytes = request_line.len();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.map_err(|e| HttpRejection {
            status_code: 400,
            reason: "Bad Request",
            message: format!("Header read error: {}", e),
            extra_headers: vec![],
        })?;
        total_header_bytes += n;
        if total_header_bytes > MAX_HEADER_BYTES {
            return Err(HttpRejection {
                status_code: 431,
                reason: "Request Header Fields Too Large",
                message: "Headers exceed maximum size".to_string(),
                extra_headers: vec![],
            });
        }
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.trim_end_matches(['\r', '\n']).split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let mut body = Vec::new();
    if let Some(te) = headers.get("transfer-encoding") {
        if te.to_ascii_lowercase().contains("chunked") {
            loop {
                let mut size_line = String::new();
                let n = reader.read_line(&mut size_line).await.map_err(|e| HttpRejection {
                    status_code: 400,
                    reason: "Bad Request",
                    message: format!("Chunk size read error: {}", e),
                    extra_headers: vec![],
                })?;
                if n == 0 {
                    break;
                }
                let hex_part = size_line.trim().split(';').next().unwrap_or("").trim();
                let chunk_len = usize::from_str_radix(hex_part, 16).map_err(|_| HttpRejection {
                    status_code: 400,
                    reason: "Bad Request",
                    message: "Invalid chunk size".to_string(),
                    extra_headers: vec![],
                })?;
                if chunk_len == 0 {
                    let mut trail = String::new();
                    let _ = reader.read_line(&mut trail).await;
                    break;
                }
                if body.len() + chunk_len > MAX_BODY_BYTES {
                    return Err(HttpRejection {
                        status_code: 413,
                        reason: "Payload Too Large",
                        message: "Request body too large".to_string(),
                        extra_headers: vec![],
                    });
                }
                let mut chunk_buf = vec![0u8; chunk_len];
                reader.read_exact(&mut chunk_buf).await.map_err(|e| HttpRejection {
                    status_code: 400,
                    reason: "Bad Request",
                    message: format!("Chunk body read error: {}", e),
                    extra_headers: vec![],
                })?;
                body.extend_from_slice(&chunk_buf);
                let mut crlf = [0u8; 2];
                let _ = reader.read_exact(&mut crlf).await;
            }
            return Ok((method, target, headers, body));
        }
    }

    if let Some(cl_str) = headers.get("content-length") {
        let cl = cl_str.trim().parse::<usize>().map_err(|_| HttpRejection {
            status_code: 400,
            reason: "Bad Request",
            message: "Invalid Content-Length".to_string(),
            extra_headers: vec![],
        })?;
        if cl > MAX_BODY_BYTES {
            return Err(HttpRejection {
                status_code: 413,
                reason: "Payload Too Large",
                message: "Request body too large".to_string(),
                extra_headers: vec![],
            });
        }
        if cl > 0 {
            body.resize(cl, 0);
            tokio::time::timeout(Duration::from_secs(10), reader.read_exact(&mut body))
                .await
                .map_err(|_| HttpRejection {
                    status_code: 408,
                    reason: "Request Timeout",
                    message: "Body read timeout".to_string(),
                    extra_headers: vec![],
                })?
                .map_err(|e| HttpRejection {
                    status_code: 400,
                    reason: "Bad Request",
                    message: format!("Body read error: {}", e),
                    extra_headers: vec![],
                })?;
        }
    }

    Ok((method, target, headers, body))
}

async fn write_http_response(
    stream: &mut TcpStream,
    status_code: u16,
    reason: &str,
    content_type: Option<&str>,
    extra_headers: &[(&str, String)],
    body: &[u8],
) {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n",
        status_code,
        reason,
        body.len()
    );
    if let Some(ct) = content_type {
        head.push_str(&format!("Content-Type: {}\r\n", ct));
    }
    for (k, v) in extra_headers {
        head.push_str(&format!("{}: {}\r\n", k, v));
    }
    head.push_str("\r\n");

    let _ = stream.write_all(head.as_bytes()).await;
    if !body.is_empty() {
        let _ = stream.write_all(body).await;
    }
    let _ = stream.flush().await;
}

/// Bearer 認証・Host/Origin 検証を通過したリクエストに対し、
/// Mcp-Session-Id を透過的に受け入れる（サーバー再起動後の旧 ID や未提示でも継続可能にする）。
pub fn resolve_session_acceptance(
    headers: &HashMap<String, String>,
    known_sessions: &mut HashSet<String>,
) -> Option<String> {
    let sid = headers
        .get("mcp-session-id")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    known_sessions.insert(sid.clone());
    Some(sid)
}

#[derive(Deserialize)]
struct StageWakeRequest {
    job_id: String,
    provider: String,
    participant_id: String,
    lease_id: String,
}

async fn handle_tcp_connection(mut stream: TcpStream, app: AppHandle) {
    let (method, target, headers, body) = match read_http_request(&mut stream).await {
        Ok(req) => req,
        Err(rej) => {
            let err_json = json!({ "error": rej.message }).to_string();
            write_http_response(
                &mut stream,
                rej.status_code,
                rej.reason,
                Some("application/json; charset=utf-8"),
                &rej.extra_headers,
                err_json.as_bytes(),
            )
            .await;
            return;
        }
    };

    let (expected_port, expected_token) = if let Ok(rt) = runtime_mutex().lock() {
        (rt.port, rt.auth_token.clone())
    } else {
        (provider::current_provider().default_mcp_port, String::new())
    };

    if let Err(rej) = validate_http_request(
        &method,
        &target,
        &headers,
        expected_port,
        &expected_token,
    ) {
        let err_json = json!({ "error": rej.message }).to_string();
        write_http_response(
            &mut stream,
            rej.status_code,
            rej.reason,
            Some("application/json; charset=utf-8"),
            &rej.extra_headers,
            err_json.as_bytes(),
        )
        .await;
        return;
    }

    let path_only = target.split('?').next().unwrap_or(&target);
    if path_only == STAGE_EXCHANGE_TOKEN_PATH {
        if !load_config_internal(&app).stage_bridge_enabled {
            let err_bytes =
                br#"{"ok":false,"error":"stage_bridge_disabled"}"#.to_vec();
            write_http_response(
                &mut stream,
                403,
                "Forbidden",
                Some("application/json; charset=utf-8"),
                &[],
                &err_bytes,
            )
            .await;
            return;
        }
        let spec = provider::current_provider();
        let req_val = serde_json::from_slice::<Value>(&body).ok();
        let code = req_val
            .as_ref()
            .and_then(|v| v.get("exchange_code"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if let Some(short_token) = crate::stage_bridge::exchange_code_for_short_token(code) {
            let preview_avatar_base64 =
                crate::stage_bridge::collect_stage_preview_avatar_base64(&app);
            let resp_bytes = serde_json::to_vec(&json!({
                "ok": true,
                "short_token": short_token,
                "tool_prefix": spec.key,
                "expires_in_secs": 7200,
                "preview_avatar_base64": preview_avatar_base64,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            write_http_response(
                &mut stream,
                200,
                "OK",
                Some("application/json; charset=utf-8"),
                &[],
                &resp_bytes,
            )
            .await;
        } else {
            let err_bytes =
                br#"{"ok":false,"error":"invalid or expired exchange_code"}"#.to_vec();
            write_http_response(
                &mut stream,
                401,
                "Unauthorized",
                Some("application/json; charset=utf-8"),
                &[],
                &err_bytes,
            )
            .await;
        }
        return;
    }
    if path_only == STAGE_WAKE_INTERNAL_PATH {
        let spec = provider::current_provider();
        if !load_config_internal(&app).stage_bridge_enabled {
            let resp = crate::stage_bridge::build_wake_session_response(
                spec.key,
                spec.display_name,
                false,
                false,
                false,
                false,
                0,
                "stage_bridge_disabled",
            );
            let resp_bytes = serde_json::to_vec(&resp).unwrap_or_else(|_| b"{}".to_vec());
            write_http_response(
                &mut stream,
                403,
                "Forbidden",
                Some("application/json; charset=utf-8"),
                &[],
                &resp_bytes,
            )
            .await;
            return;
        }
        let request = serde_json::from_slice::<StageWakeRequest>(&body).ok();
        let lease = crate::stage_bridge::active_stage_lease_id();
        let resp = match request {
            Some(request) if request.provider == spec.key
                && request.participant_id == crate::stage_bridge::stage_participant_id(spec.key)
                && lease.as_deref() == Some(request.lease_id.as_str()) => {
                crate::stage_bridge::wake_session_window_for_stage(&app, "stage_button", Some(&request.job_id))
            }
            _ => crate::stage_bridge::build_wake_session_response(
                spec.key, spec.display_name, false, false, false, false, 0, "target_unavailable",
            ),
        };
        let resp_bytes = serde_json::to_vec(&resp).unwrap_or_else(|_| b"{}".to_vec());
        write_http_response(
            &mut stream,
            200,
            "OK",
            Some("application/json; charset=utf-8"),
            &[],
            &resp_bytes,
        )
        .await;
        return;
    }

    if method == "DELETE" {
        if let Some(sid) = headers.get("mcp-session-id") {
            if let Ok(mut rt) = runtime_mutex().lock() {
                rt.sessions.remove(sid.trim());
            }
        }
        write_http_response(&mut stream, 204, "No Content", None, &[], &[]).await;
        return;
    }

    // POST /mcp (JSON-RPC 2.0)
    let rpc_val: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            let err = jsonrpc_error(Value::Null, -32700, format!("Parse error: {}", e));
            write_http_response(
                &mut stream,
                400,
                "Bad Request",
                Some("application/json; charset=utf-8"),
                &[],
                err.to_string().as_bytes(),
            )
            .await;
            return;
        }
    };

    let req_id = rpc_val.get("id").cloned();
    let rpc_method = rpc_val
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let params = rpc_val.get("params").cloned().unwrap_or_else(|| json!({}));

    // 再起動耐性（ステートレス／認証済みセッション透過受け入れ）:
    // すでに Host / Origin / Bearer 認証を通過しているため、サーバー再起動等で
    // インメモリの sessions が消えた後の旧 Mcp-Session-Id（または未提示）でも 404 で拒否せず受け入れる。
    if rpc_method != "initialize" {
        if let Ok(mut rt) = runtime_mutex().lock() {
            let _ = resolve_session_acceptance(&headers, &mut rt.sessions);
        }
    }

    // JSON-RPC 通知 (id なし)
    if req_id.is_none() || req_id.as_ref() == Some(&Value::Null) && rpc_method.starts_with("notifications/") {
        write_http_response(&mut stream, 202, "Accepted", None, &[], &[]).await;
        return;
    }

    let id = req_id.unwrap_or(Value::Null);
    let mut extra_headers: Vec<(&'static str, String)> = Vec::new();

    let response_json = match rpc_method {
        "initialize" => {
            let new_sid = Uuid::new_v4().to_string();
            if let Ok(mut rt) = runtime_mutex().lock() {
                rt.sessions.insert(new_sid.clone());
            }
            extra_headers.push(("Mcp-Session-Id", new_sid));
            handle_initialize(id)
        }
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => {
            let stage_bridge_enabled = load_config_internal(&app).stage_bridge_enabled;
            handle_tools_list_for(id, stage_bridge_enabled)
        }
        "tools/call" => handle_tools_call(&app, id, &params).await,
        _ => jsonrpc_error(id, -32601, format!("Method not found: {}", rpc_method)),
    };

    let body_bytes = response_json.to_string().into_bytes();
    write_http_response(
        &mut stream,
        200,
        "OK",
        Some("application/json; charset=utf-8"),
        &extra_headers,
        &body_bytes,
    )
    .await;
}

// =========================================================================
// JSON-RPC 2.0 ハンドラ & 完了判定ロジック
// =========================================================================

pub fn jsonrpc_error(id: Value, code: i64, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

pub fn jsonrpc_tool_text(id: Value, text: String, is_error: bool) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [
                {
                    "type": "text",
                    "text": text
                }
            ],
            "isError": is_error
        }
    })
}

pub fn handle_initialize(id: Value) -> Value {
    let spec = provider::current_provider();
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {
                "tools": {
                    "listChanged": false
                }
            },
            "serverInfo": {
                "name": spec.mcp_server_name,
                "version": env!("CARGO_PKG_VERSION")
            }
        }
    })
}

#[cfg(test)]
pub fn handle_tools_list(id: Value) -> Value {
    handle_tools_list_for(id, false)
}

pub fn handle_tools_list_for(id: Value, stage_bridge_enabled: bool) -> Value {
    let spec = provider::current_provider();
    let send_tool = format!("{}_send_message", spec.mcp_tool_prefix);
    let reply_tool = format!("{}_get_reply", spec.mcp_tool_prefix);
    let mut tools = vec![
        json!({
            "name": send_tool,
            "description": format!("今開いている {} チャットにメッセージを送信し、非同期返信待ちジョブを開始します。送信後は返却された job_id を使って {} を呼び出してください。", spec.display_name, reply_tool),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": {
                        "type": "string",
                        "description": format!("{} に送信するメッセージ本文", spec.display_name)
                    }
                },
                "required": ["text"]
            }
        }),
        json!({
            "name": reply_tool,
            "description": format!("{} で送信したメッセージに対する {} からの返信を取得します。サーバー側で最大 wait_seconds 秒（既定30秒）待機します。取得した返信は要約・言い換えをせず、そのまま発言としてユーザーに中継してください。", send_tool, spec.display_name),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job_id": {
                        "type": "string",
                        "description": "省略時は直近のジョブを対象とします"
                    },
                    "wait_seconds": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 60,
                        "default": 30,
                        "description": "サーバー側ハイブリッド待機の上限秒数（1〜60、既定30）"
                    }
                }
            }
        }),
    ];

    if stage_bridge_enabled {
        let profile_tool = format!("{}_get_stage_profile", spec.mcp_tool_prefix);
        let render_tool = format!("{}_render_speech", spec.mcp_tool_prefix);
        let participation_tool = format!("{}_stage_participation", spec.mcp_tool_prefix);
        tools.push(json!({
            "name": profile_tool,
            "description": format!("AI on Stage 向けに {} の公開プロフィールと立ち絵・口パク画像セットを取得します（認証トークン・参照音声は含みません）。", spec.display_name),
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }));
        tools.push(json!({
            "name": render_tool,
            "description": format!("AI on Stage 向けに {} の設定音声でテキストを WAV 合成して返却します（参照音声ファイル自体は返却しません）。", spec.display_name),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": {
                        "type": "string",
                        "description": "読み上げテキスト（最大500文字）"
                    },
                    "emotion": {
                        "type": "string",
                        "description": "感情カテゴリ（neutral / happy / gentle / surprised / sad / serious）"
                    },
                    "max_duration_secs": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 30,
                        "default": 30,
                        "description": "最大再生時間上限（秒）"
                    }
                },
                "required": ["text"]
            }
        }));
        tools.push(json!({
            "name": participation_tool,
            "description": format!("AI on Stage への舞台参加リース（enter / renew / leave）を通知します。参加中は {} 単体マスコットを自律的に非表示にし、吹き出し・読み上げを抑止します（TTL 超過時は自動復帰）。", spec.display_name),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["enter", "renew", "leave"],
                        "description": "enter: 舞台参加開始 / renew: リース延長 / leave: 舞台退席"
                    },
                    "lease_id": {
                        "type": "string",
                        "description": "renew / leave 時に指定するリース ID"
                    },
                    "ttl_secs": {
                        "type": "integer",
                        "minimum": 15,
                        "maximum": 120,
                        "default": 45,
                        "description": "リース有効秒数（未更新時は自動復帰）"
                    },
                    "stage_name": {
                        "type": "string",
                        "description": "参加先舞台名（例: AI on Stage）"
                    }
                },
                "required": ["action"]
            }
        }));
    }

    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "tools": tools
        }
    })
}

pub fn is_busy_avatar_state(state: &str) -> bool {
    matches!(
        state.trim().to_ascii_lowercase().as_str(),
        "thinking" | "working" | "tool" | "making_something" | "generating" | "busy"
    )
}

/// MCP 送信ゲート・完了判定で信頼できるアバター状態を返す（Issue #148）。
/// 設計原則: 権威ある判定（Fiber・正規ステータステキスト・停止ボタン等）だけが MCP ゲートを閉じ、
/// 表示アニメ用の推定ソース（`source == "blob_size"` 等）はカスタムアバターで誤判定するため
/// MCP 制御判定ではビジー扱いしない（`"idle"` 扱い）。
pub fn effective_mcp_avatar_state<'a>(state: &'a str, source: Option<&str>) -> &'a str {
    if source
        .map(|s| s.trim().eq_ignore_ascii_case("blob_size"))
        .unwrap_or(false)
    {
        "idle"
    } else {
        state
    }
}

pub fn format_reply_plain_text(msg: &BridgeMessageItem) -> String {
    let mut out = msg.text.trim().to_string();
    if !msg.options.is_empty() {
        out.push_str("\n\n[選択肢]");
        for opt in &msg.options {
            out.push_str(&format!("\n- {}", opt));
        }
    }
    out
}

#[derive(Debug, PartialEq)]
pub enum CompletionEval {
    Waiting,
    EarlyStallWarning {
        elapsed_secs: u64,
        delivery_status: String,
        detail: Option<String>,
    },
    DeliveryUnconfirmed {
        delivery_status: String,
        detail: Option<String>,
    },
    SendStalledIdle {
        elapsed_secs: u64,
        delivery_status: String,
        detail: Option<String>,
    },
    Completed(String),
}

/// 初回 `working` 検知時刻と完了経過秒から、ログ出力用の `(first_working_secs, gen_secs)` を整形する（Issue #146）。
fn format_job_working_metrics(first_working_secs: Option<u64>, total_elapsed_secs: u64) -> (String, String) {
    match first_working_secs {
        Some(fw) => (fw.to_string(), total_elapsed_secs.saturating_sub(fw).to_string()),
        None => ("none".to_string(), "none".to_string()),
    }
}

/// 非 busy（idle 等）のまま停止ボタン基準の `is_generating=true` が閾値秒以上**連続**継続したら診断ログを出す判定（Issue #147）。
fn should_log_idle_gen_suspect(
    already_logged: bool,
    avatar_state: &str,
    is_generating: bool,
    continuous_secs: u64,
) -> bool {
    !already_logged
        && is_generating
        && !is_busy_avatar_state(avatar_state)
        && continuous_secs >= IDLE_GEN_SUSPECT_LOG_SECS
}

pub fn format_delivery_unconfirmed_error(
    provider_name: &str,
    delivery_status: &str,
    detail: Option<&str>,
) -> String {
    let detail_part = detail
        .map(|d| d.trim())
        .filter(|d| !d.is_empty())
        .map(|d| format!("（検知: {}）", d))
        .unwrap_or_default();
    format!(
        "{} {} への送信で配信が確認できませんでした（status={}）{}。サーバー側へ到達済みの可能性を否定できないため自動再送は行いません。セッション画面を目視確認してください。",
        DELIVERY_UNCONFIRMED_ERROR_PREFIX, provider_name, delivery_status, detail_part
    )
}

/// 舞台 UI 側へ返す明示的な応答待ち状態 enum を分類する（経過秒単独で停滞扱いしない・Issue #149）。
fn classify_reply_wait_state(stalled: bool) -> &'static str {
    if stalled {
        "stalled_suspect"
    } else {
        "pending"
    }
}

fn stage_stall_is_current(job: &McpJob, meta: &BridgeMessagesMeta, elapsed: u64) -> bool {
    if !job.seen_user_at_tail || meta.last_user_index <= meta.last_assistant_index {
        return false;
    }
    let streak_reached = |since: Option<u64>, threshold| {
        since.is_some_and(|since| elapsed.saturating_sub(since) >= threshold)
    };
    (job.early_stall_warned && !job.observed_generating)
        || streak_reached(job.sending_idle_since_secs, DELIVERY_EARLY_WARN_SECS)
        || (job.last_observed_delivery == "sending"
            && streak_reached(job.idle_gen_since_secs, IDLE_GEN_SUSPECT_LOG_SECS))
}

pub fn format_send_stalled_idle_error(
    provider_name: &str,
    elapsed_secs: u64,
    delivery_status: &str,
    detail: Option<&str>,
) -> String {
    let detail_part = detail
        .map(|d| d.trim())
        .filter(|d| !d.is_empty())
        .map(|d| format!("（検知: {}）", d))
        .unwrap_or_default();
    format!(
        "{} wait_state=unknown {} への送信後 {} 秒経過しても応答生成が開始されませんでした（delivery_status={}）{}。二重送信防止のため自動再送は行いません。セッション画面をクリック・確認してください。",
        SEND_STALLED_IDLE_ERROR_PREFIX, provider_name, elapsed_secs, delivery_status, detail_part
    )
}

fn emit_delivery_stall_notice(app: &AppHandle, severity: &str, code: &str, message: &str) {
    use tauri::Manager;
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = tauri::Emitter::emit(
            &main_win,
            "delivery-stall-notice",
            json!({
                "severity": severity,
                "code": code,
                "message": message
            }),
        );
    }
}

/// 完了判定の純粋ステートマシン（経過秒数を外部から注入可能、単体テスト・実運用共通）。
/// 1) 送信後に末尾 user 状態を観測後の末尾 assistant 反転、またはアンカー位置・件数・本文変化による新規返信出現
/// 2) 末尾 user 滞留時の配信未確認（即失敗）・18秒早期警告・60秒 idle 滞留フェイルセーフ (Issue #113)
/// 3) avatar_state が非ビジーであること
/// 4) 直近 2 回連続のポーリングで latest_assistant.text が一致していること
pub fn evaluate_reply_completion_at(
    job: &mut McpJob,
    meta: &BridgeMessagesMeta,
    avatar_state: &str,
    elapsed_secs: u64,
) -> CompletionEval {
    let is_avatar_busy = is_busy_avatar_state(avatar_state);
    let meta_is_gen = meta.is_generating.unwrap_or(false);
    let is_busy = is_avatar_busy || meta_is_gen;
    if is_busy {
        job.observed_generating = true;
        if job.first_working_elapsed_secs.is_none() {
            job.first_working_elapsed_secs = Some(elapsed_secs);
        }
    }

    let delivery_status = meta
        .delivery_status
        .as_deref()
        .unwrap_or("ok")
        .trim()
        .to_ascii_lowercase();
    let detail = meta.delivery_detail.clone();
    job.last_observed_state = avatar_state.to_string();
    job.last_observed_delivery = delivery_status.clone();

    // 非 busy + is_generating=true の連続滞留秒を追跡（総経過秒による誤爆防止・Issue #147）
    if !is_avatar_busy && meta_is_gen {
        job.idle_gen_since_secs.get_or_insert(elapsed_secs);
    } else {
        job.idle_gen_since_secs = None;
    }

    // 送信メッセージが末尾に表示中（まだ assistant がその後に来ていない）なら配信状態と滞留を評価
    if meta.last_user_index > meta.last_assistant_index {
        // ジョブ開始時のベースラインと突合し、今回の送信が末尾にあるかを判定 (Issue #113)
        // （仮想スクロールで件数頭打ちの場合も、末尾反転や last_user_index 変化で観測する）
        let belongs_to_this_job = job.seen_user_at_tail
            || meta.last_user_index > job.baseline_last_user_index
            || meta.user_count > job.baseline_user_count
            || meta.total_count > job.baseline_total_count
            || (job.baseline_last_user_index >= 0
                && meta.last_user_index >= job.anchor_user_index);

        if belongs_to_this_job {
            job.seen_user_at_tail = true;

            // DOM 上で配信未確認・送信失敗を明確に検知した場合は即座に失敗終了
            if delivery_status == "unconfirmed" || delivery_status == "failed" {
                return CompletionEval::DeliveryUnconfirmed {
                    delivery_status,
                    detail,
                };
            }

            // delivery=sending かつアバター非 busy の連続滞留秒を追跡（Issue #147）
            let sending_idle_streak = if delivery_status == "sending" && !is_avatar_busy {
                let since = *job.sending_idle_since_secs.get_or_insert(elapsed_secs);
                Some(elapsed_secs.saturating_sub(since))
            } else {
                job.sending_idle_since_secs = None;
                None
            };

            // 1) 一度も生成状態（working / making_something / thinking / 停止ボタン等）に入らず idle 滞留している場合（従来通り 18s 警告 / 60s 失敗）
            if !is_busy && !job.observed_generating {
                if elapsed_secs >= SEND_STALLED_IDLE_FAIL_SECS {
                    return CompletionEval::SendStalledIdle {
                        elapsed_secs,
                        delivery_status,
                        detail,
                    };
                }
                if !job.early_stall_warned && elapsed_secs >= DELIVERY_EARLY_WARN_SECS {
                    job.early_stall_warned = true;
                    return CompletionEval::EarlyStallWarning {
                        elapsed_secs,
                        delivery_status,
                        detail,
                    };
                }
            } else if let Some(streak_secs) = sending_idle_streak {
                // 2) 停止ボタンが出続けていても delivery=sending かつアバター非 busy が連続継続している場合（連続 18s 警告 / 連続 90s fail-closed）
                if streak_secs >= SENDING_IDLE_STALL_FAIL_SECS {
                    return CompletionEval::SendStalledIdle {
                        elapsed_secs,
                        delivery_status,
                        detail,
                    };
                }
                if !job.early_stall_warned && streak_secs >= DELIVERY_EARLY_WARN_SECS {
                    job.early_stall_warned = true;
                    return CompletionEval::EarlyStallWarning {
                        elapsed_secs,
                        delivery_status,
                        detail,
                    };
                }
            }
        }
        return CompletionEval::Waiting;
    } else {
        job.sending_idle_since_secs = None;
    }

    let Some(latest) = meta.latest_assistant.as_ref() else {
        return CompletionEval::Waiting;
    };
    let latest_trimmed = latest.text.trim();
    if latest_trimmed.is_empty() {
        return CompletionEval::Waiting;
    }

    let tail_is_assistant = meta.last_assistant_index > meta.last_user_index;
    let new_reply_detected = if job.seen_user_at_tail {
        tail_is_assistant
    } else {
        meta.last_assistant_index > job.anchor_user_index
            || (tail_is_assistant
                && (meta.assistant_count > job.baseline_assistant_count
                    || meta.total_count > job.baseline_total_count
                    || job.baseline_assistant_text.as_deref() != Some(latest_trimmed)))
    };

    if !new_reply_detected {
        return CompletionEval::Waiting;
    }

    // 条件2: アバターが非ビジー状態
    if is_busy {
        job.last_observed_assistant_text = Some(latest_trimmed.to_string());
        job.stable_poll_count = 0;
        return CompletionEval::Waiting;
    }

    // 条件3: 直近 2 回連続で本文変化なし（ストリーミング途中打ち切り防止）
    if job.last_observed_assistant_text.as_deref() == Some(latest_trimmed) {
        job.stable_poll_count = job.stable_poll_count.saturating_add(1);
    } else {
        job.last_observed_assistant_text = Some(latest_trimmed.to_string());
        job.stable_poll_count = 1;
    }

    if job.stable_poll_count >= 2 {
        let formatted = format_reply_plain_text(latest);
        return CompletionEval::Completed(formatted);
    }

    CompletionEval::Waiting
}

#[cfg(test)]
pub fn evaluate_reply_completion(
    job: &mut McpJob,
    meta: &BridgeMessagesMeta,
    avatar_state: &str,
) -> CompletionEval {
    let elapsed_secs = job.sent_at.elapsed().as_secs();
    evaluate_reply_completion_at(job, meta, avatar_state, elapsed_secs)
}

async fn handle_tools_call(app: &AppHandle, id: Value, params: &Value) -> Value {
    let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let spec = provider::current_provider();
    let send_tool = format!("{}_send_message", spec.mcp_tool_prefix);
    let reply_tool = format!("{}_get_reply", spec.mcp_tool_prefix);
    let profile_tool = format!("{}_get_stage_profile", spec.mcp_tool_prefix);
    let render_tool = format!("{}_render_speech", spec.mcp_tool_prefix);
    let participation_tool = format!("{}_stage_participation", spec.mcp_tool_prefix);

    if tool_name == send_tool {
        handle_send_message_tool(app, id, &args).await
    } else if tool_name == reply_tool {
        handle_get_reply_tool(app, id, &args).await
    } else if tool_name == profile_tool {
        if !load_config_internal(app).stage_bridge_enabled {
            return jsonrpc_tool_text(
                id,
                "AI on Stage 連携が無効です。設定画面の「MCP サーバー連携」で AI on Stage 連携を有効にしてください。".to_string(),
                true,
            );
        }
        let app_clone = app.clone();
        let res = tokio::task::spawn_blocking(move || crate::stage_bridge::collect_stage_profile(&app_clone))
            .await
            .map_err(|e| format!("stage profile task failed: {}", e));
        match res {
            Ok(profile) => match serde_json::to_string(&profile) {
                Ok(json_text) => jsonrpc_tool_text(id, json_text, false),
                Err(e) => jsonrpc_tool_text(id, format!("profile serialize error: {}", e), true),
            },
            Err(e) => jsonrpc_tool_text(id, e, true),
        }
    } else if tool_name == render_tool {
        if !load_config_internal(app).stage_bridge_enabled {
            return jsonrpc_tool_text(
                id,
                "AI on Stage 連携が無効です。設定画面の「MCP サーバー連携」で AI on Stage 連携を有効にしてください。".to_string(),
                true,
            );
        }
        let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
        let emotion = args
            .get("emotion")
            .and_then(|v| v.as_str())
            .unwrap_or("neutral");
        let max_dur = args
            .get("max_duration_secs")
            .and_then(|v| v.as_u64())
            .unwrap_or(crate::stage_bridge::MAX_STAGE_RENDER_DURATION_SECS);
        match crate::stage_bridge::render_stage_speech(app, text, emotion, max_dur).await {
            Ok(rendered) => match serde_json::to_string(&rendered) {
                Ok(json_text) => jsonrpc_tool_text(id, json_text, false),
                Err(e) => jsonrpc_tool_text(id, format!("render serialize error: {}", e), true),
            },
            Err(e) => jsonrpc_tool_text(id, e, true),
        }
    } else if tool_name == participation_tool {
        if !load_config_internal(app).stage_bridge_enabled {
            return jsonrpc_tool_text(
                id,
                "AI on Stage 連携が無効です。設定画面の「MCP サーバー連携」で AI on Stage 連携を有効にしてください。".to_string(),
                true,
            );
        }
        let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
        let lease_id = args.get("lease_id").and_then(|v| v.as_str());
        let ttl_secs = args.get("ttl_secs").and_then(|v| v.as_u64());
        let stage_name = args.get("stage_name").and_then(|v| v.as_str());
        match crate::stage_bridge::handle_stage_participation_action(
            app, action, lease_id, ttl_secs, stage_name,
        ) {
            Ok(resp) => match serde_json::to_string(&resp) {
                Ok(json_text) => jsonrpc_tool_text(id, json_text, false),
                Err(e) => jsonrpc_tool_text(id, format!("participation serialize error: {}", e), true),
            },
            Err(e) => jsonrpc_tool_text(id, e, true),
        }
    } else {
        jsonrpc_error(id, -32602, format!("Unknown tool: {}", tool_name))
    }
}

async fn handle_send_message_tool(app: &AppHandle, id: Value, args: &Value) -> Value {
    // 0. チャレンジ停止ゲート確認（最優先: 再試行禁止を明示して拒否）
    if safety::is_challenge_blocked() {
        return jsonrpc_tool_text(id, safety::challenge_gate_status().format_mcp_error(), true);
    }

    let text = args
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .unwrap_or("");
    if text.is_empty() {
        return jsonrpc_tool_text(
            id,
            "送信テキスト (text) が空です。送信するメッセージを指定してください。".to_string(),
            true,
        );
    }

    let spec = crate::provider::current_provider();
    let provider_name = spec.display_name;
    let get_reply_tool = format!("{}_get_reply", spec.mcp_tool_prefix);

    // 並行 MCP 送信を入口で非ブロッキング排他し、ジョブ登録前の二重送信レースを防ぐ (Issue #93)
    let Some(_in_flight_guard) = McpSendInFlightGuard::try_acquire(&MCP_SEND_IN_FLIGHT) else {
        return jsonrpc_tool_text(id, MCP_SEND_IN_FLIGHT_ERROR.to_string(), true);
    };

    let (pending_id_opt, expired_on_send) = if let Ok(mut store) = job_store_mutex().lock() {
        store.active_pending_job_id_with_expired()
    } else {
        (None, Vec::new())
    };
    if !expired_on_send.is_empty() {
        log_expired_pending_jobs(Some(app), &expired_on_send, "ttl_300s_sweep_before_send");
    }
    if let Some(pending_id) = pending_id_opt {
        return jsonrpc_tool_text(
            id,
            format!(
                "現在別のメッセージに対する {} の返信を待機中です（job_id: {}）。先に {} で完了を確認してください。",
                provider_name, pending_id, get_reply_tool
            ),
            true,
        );
    }

    let session = match ensure_session_window(app) {
        Ok(w) => w,
        Err(e) => {
            return jsonrpc_tool_text(
                id,
                format!("{} セッション画面を取得できませんでした: {}", provider_name, e),
                true,
            );
        }
    };

    // 0.5. 送信前リカバリ（進行中リロード完了待ち・スリープ復帰保留リカバリ回収）を入力バー送信と統一 (Issue #93)
    // check_health・レート制限消費・ベースライン取得の前に実行し、待機上限超過時は未送信エラーで安全に打ち切る。
    let pre_send = prepare_session_before_bridge_send(app, &session, "mcp_send_message").await;
    if let Some(err_msg) = pre_send.not_sent_retryable_error() {
        return jsonrpc_tool_text(id, err_msg.to_string(), true);
    }

    // 1. 入力欄・ログイン・チャレンジ確認（5xx / ブラウザエラー画面検知時は安全ガード確認の上で1回のみ自動リロード・Issue #161）
    let mut initial_health = run_bridge_action(&session, "check_health", &json!({}), 5000).await;
    if initial_health.is_err() {
        let cur_url = session.url().ok().map(|u| u.to_string()).unwrap_or_default();
        if crate::is_browser_error_url(&cur_url) {
            let synthetic = json!({
                "session_state": "error",
                "challenge": { "detected": false },
                "r3_input": { "ok": false },
                "page_diag": {
                    "url_path": cur_url,
                    "doc_title": "",
                    "ready_state": "complete",
                    "http_status": serde_json::Value::Null,
                    "is_explicit_login": false,
                    "page_error_kind": "chrome_error"
                }
            });
            crate::append_recovery_log(
                app,
                "pre_send_health_not_ready",
                &format!("trigger=mcp_send_message, {}", crate::format_page_diag_summary(&synthetic)),
            );
            if let Some(reload_res) =
                crate::try_recover_session_from_server_error(app, &session, "pre_send_server_error", &synthetic).await
            {
                if reload_res.executed && reload_res.ready {
                    initial_health = run_bridge_action(&session, "check_health", &json!({}), 5000).await;
                }
            }
        }
    }

    match initial_health {
        Ok(mut health) => {
            if let Some(ch) = health.get("challenge") {
                if evaluate_challenge_from_bridge_value(app, ch) {
                    return jsonrpc_tool_text(
                        id,
                        safety::challenge_gate_status().format_mcp_error(),
                        true,
                    );
                }
            }
            let mut input_ok = health
                .get("r3_input")
                .and_then(|v| v.get("ok"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !input_ok {
                crate::append_recovery_log(
                    app,
                    "pre_send_health_not_ready",
                    &format!("trigger=mcp_send_message, {}", crate::format_page_diag_summary(&health)),
                );
                if let Some(reload_res) =
                    crate::try_recover_session_from_server_error(app, &session, "pre_send_server_error", &health).await
                {
                    if reload_res.executed && reload_res.ready {
                        if let Ok(rechecked) = run_bridge_action(&session, "check_health", &json!({}), 5000).await {
                            health = rechecked;
                            if let Some(ch2) = health.get("challenge") {
                                if evaluate_challenge_from_bridge_value(app, ch2) {
                                    return jsonrpc_tool_text(
                                        id,
                                        safety::challenge_gate_status().format_mcp_error(),
                                        true,
                                    );
                                }
                            }
                            input_ok = health
                                .get("r3_input")
                                .and_then(|v| v.get("ok"))
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                        }
                    }
                }
            }
            if !input_ok {
                let err_kind = health
                    .get("page_diag")
                    .and_then(|d| d.get("page_error_kind"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("none");
                if err_kind == "http_5xx" || err_kind == "chrome_error" {
                    let status_note = health
                        .get("page_diag")
                        .and_then(|d| d.get("http_status"))
                        .and_then(|v| v.as_u64())
                        .map(|s| format!("HTTP {}", s))
                        .unwrap_or_else(|| err_kind.to_string());
                    return jsonrpc_tool_text(
                        id,
                        format!(
                            "{} セッション画面がサーバー／通信エラー（{}）の状態のため未送信で中断しました。自動再読み込みで復旧できなかったか再試行クールダウン中です。セッション画面を開いて再読み込みをお試しください。",
                            provider_name, status_note
                        ),
                        true,
                    );
                }
                return jsonrpc_tool_text(
                    id,
                    format!(
                        "{} チャットの入力欄が見つかりません。セッション画面でログインおよびチャット画面が開かれているか確認してください。",
                        provider_name
                    ),
                    true,
                );
            }
        }
        Err(e) => {
            return jsonrpc_tool_text(
                id,
                format!(
                    "{} セッション画面の状態確認に失敗しました（未ログインまたは読み込み中の可能性があります）: {}",
                    provider_name, e
                ),
                true,
            );
        }
    }

    // 2. プロバイダ応答生成中ビジーチェック（レート制限カウントより先に検証し、拒否送信で枠を消費しない・Issue #148）
    if let Ok(state_val) = run_bridge_action(&session, "get_avatar_state", &json!({}), 4000).await {
        let raw_state = state_val
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("idle");
        let source = state_val.get("source").and_then(|v| v.as_str());
        let effective_state = effective_mcp_avatar_state(raw_state, source);
        if is_busy_avatar_state(effective_state) {
            let source_label = source.unwrap_or("unknown");
            return jsonrpc_tool_text(
                id,
                format!(
                    "{} は現在応答を生成中です（状態: {}, 判定: {}）。完了後に再度送信してください。",
                    provider_name, effective_state, source_label
                ),
                true,
            );
        }
    }
    if let Ok(safety) =
        run_bridge_action(&session, "inspect_reload_safety", &json!({}), 3000).await
    {
        if safety
            .get("isGenerating")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return jsonrpc_tool_text(
                id,
                format!(
                    "{} は現在回答を生成中です（判定: stop_button）。完了後に再度送信してください。",
                    provider_name
                ),
                true,
            );
        }
    }

    // 2.5. 共通送信レート上限チェック（暴走防止: 最小10秒・3件/分・30件/時。ビジー拒否時は消費しない・Issue #148）
    if let Err(rej) = safety::check_and_record_send(safety::SendChannel::Mcp) {
        crate::append_recovery_log(
            app,
            "mcp_rate_limit_rejected",
            &format!("retry_after_secs={}, reason={}", rej.retry_after_secs, rej.reason),
        );
        return jsonrpc_tool_text(id, rej.reason, true);
    }

    // 3. 送信前ベースライン取得
    let pre_meta: BridgeMessagesMeta = match run_bridge_action(
        &session,
        "get_messages_meta",
        &json!({ "limit": 5, "includeMessages": false }),
        8000,
    )
    .await
    {
        Ok(val) => serde_json::from_value(val).unwrap_or(BridgeMessagesMeta {
            total_count: 0,
            assistant_count: 0,
            user_count: 0,
            last_user_index: -1,
            last_assistant_index: -1,
            latest_assistant: None,
            messages: vec![],
            delivery_status: None,
            delivery_detail: None,
            is_generating: None,
            stop_button_diag: None,
        }),
        Err(e) => {
            return jsonrpc_tool_text(
                id,
                format!("送信前のチャット履歴取得に失敗しました: {}", e),
                true,
            );
        }
    };

    // 4. メッセージ送信（入力バー送信と共通のブリッジ送信ヘルパーを経由, Issue #93, #134）
    // Issue #153: OS フォーカスを奪わずに WebView2 内の document.hasFocus() を true にする送信時限定 CDP ガード
    let mut cdp_focus_guard =
        CdpFocusEmulationGuard::acquire(app, &session, "mcp_send_message").await;
    let (send_res, pre_send_wake_attempted, pre_send_gap_secs) =
        send_message_via_bridge_with_diag(app, &session, text, "mcp_send_message").await;
    if let Err(e) = send_res {
        cdp_focus_guard.release("send_failed").await;
        return jsonrpc_tool_text(
            id,
            format!("{} へのメッセージ送信に失敗しました: {}", provider_name, e),
            true,
        );
    }

    // 5. 送信反映を短時間待ち、末尾 user メッセージのインデックスと観測フラグを確定する
    let mut anchor_user_index = pre_meta.total_count as isize;
    let mut seen_user_at_tail = false;
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Ok(val) = run_bridge_action(
            &session,
            "get_messages_meta",
            &json!({ "limit": 5, "includeMessages": false }),
            4000,
        )
        .await
        {
            if let Ok(post_meta) = serde_json::from_value::<BridgeMessagesMeta>(val) {
                if post_meta.last_user_index > post_meta.last_assistant_index {
                    seen_user_at_tail = true;
                    anchor_user_index = post_meta.last_user_index;
                    break;
                }
                if post_meta.last_user_index > pre_meta.last_user_index {
                    anchor_user_index = post_meta.last_user_index;
                    if post_meta.last_assistant_index > post_meta.last_user_index {
                        // 既に新しいアシスタント応答が始まっている場合
                        seen_user_at_tail = true;
                        break;
                    }
                }
            }
        }
    }

    let sent_text_chars = text.chars().count();
    let job_id = Uuid::new_v4().to_string();
    let job = McpJob {
        job_id: job_id.clone(),
        sent_at: Instant::now(),
        anchor_user_index,
        seen_user_at_tail,
        baseline_total_count: pre_meta.total_count,
        baseline_assistant_count: pre_meta.assistant_count,
        baseline_user_count: pre_meta.user_count,
        baseline_last_user_index: pre_meta.last_user_index,
        baseline_assistant_text: pre_meta.latest_assistant.map(|m| m.text),
        sent_text_chars,
        early_stall_warned: false,
        stage_lease_id: crate::stage_bridge::active_stage_lease_id(),
        stalled_now: false,
        unknown_since: None,
        observed_generating: false,
        first_working_elapsed_secs: None,
        idle_gen_suspect_logged: false,
        sending_idle_since_secs: None,
        idle_gen_since_secs: None,
        last_observed_state: "unknown".to_string(),
        last_observed_delivery: "ok".to_string(),
        terminal_logged: false,
        stage_tray_notified: false,
        pre_send_gap_secs,
        noactivate_wake_attempted: pre_send_wake_attempted,
        status: JobStatus::Pending,
        reply_text: None,
        error_message: None,
        last_observed_assistant_text: None,
        stable_poll_count: 0,
    };

    let is_focused = session.is_focused().unwrap_or(false);
    crate::append_recovery_log(
        app,
        "mcp_send_registered",
        &format!(
            "job_id={}, chars={}, seen_user_at_tail={}, anchor_user_index={}, focused={}",
            job_id, sent_text_chars, seen_user_at_tail, anchor_user_index, is_focused
        ),
    );

    if let Ok(mut store) = job_store_mutex().lock() {
        store.insert(job);
    }
    let observer_app = app.clone();
    let observer_job_id = job_id.clone();
    tauri::async_runtime::spawn(async move {
        let mut cdp_focus_guard = cdp_focus_guard;
        let result = observe_reply(&observer_app, observer_job_id.clone()).await;
        if let Ok(mut store) = job_store_mutex().lock() {
            if let Some(job) = store.jobs.get_mut(&observer_job_id) {
                if job.status == JobStatus::Pending {
                    job.status = JobStatus::Failed;
                    job.error_message = result["result"]["content"][0]["text"].as_str().map(str::to_owned);
                }
            }
        }
        cdp_focus_guard.release("observer_done").await;
    });

    jsonrpc_tool_text(
        id,
        format!(
            "{} にメッセージを送信しました（job_id: {}）。続けて {} を呼び出して返信を取得してください。",
            provider_name, job_id, get_reply_tool
        ),
        false,
    )
}

fn resolve_job_id_in_store_for_spec(
    store: &JobStore,
    requested_job_id: Option<&str>,
    spec: &crate::provider::ProviderSpec,
) -> Result<String, String> {
    let send_tool = format!("{}_send_message", spec.mcp_tool_prefix);
    match requested_job_id {
        Some(jid) => {
            if !store.jobs.contains_key(jid) {
                return Err(format!(
                    "指定された job_id ({}) が見つかりません（マスコット再起動による消失、または無効な ID の可能性があります）。必要に応じて {} からやり直してください。",
                    jid, send_tool
                ));
            }
            Ok(jid.to_string())
        }
        None => store.latest_job_id().ok_or_else(|| {
            format!(
                "対象となるジョブが見つかりません。先に {} でメッセージを送信してください。",
                send_tool
            )
        }),
    }
}

fn resolve_job_id_in_store(
    store: &JobStore,
    requested_job_id: Option<&str>,
) -> Result<String, String> {
    resolve_job_id_in_store_for_spec(store, requested_job_id, crate::provider::current_provider())
}

/// Push 型舞台クライアント（Issue #160）向けの内部チャット送受信ヘルパー。
/// 既存の `handle_send_message_tool`（単一飛行排他・チャレンジ停止ゲート・CDPフォーカス）をそのまま通り、
/// 完了まで最大 `max_wait_secs` 秒待機して返答本文を返す。
pub async fn send_message_and_wait_reply_for_stage(
    app: &AppHandle,
    prompt: &str,
    max_wait_secs: u64,
) -> Result<String, String> {
    let send_res = handle_send_message_tool(app, json!(1), &json!({ "text": prompt })).await;
    if send_res
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(|b| b.as_bool())
        == Some(true)
    {
        let err_msg = send_res
            .get("result")
            .and_then(|r| r.get("content"))
            .and_then(|c| c.get(0))
            .and_then(|i| i.get("text"))
            .and_then(|t| t.as_str())
            .unwrap_or("チャット送信に失敗しました");
        return Err(err_msg.to_string());
    }

    let target_job_id = {
        let store = job_store_mutex()
            .lock()
            .map_err(|_| "ジョブストアのロックに失敗しました".to_string())?;
        resolve_job_id_in_store(&store, None)?
    };

    let deadline = Instant::now() + Duration::from_secs(max_wait_secs.clamp(10, 240));
    loop {
        let job = job_store_mutex()
            .lock()
            .ok()
            .and_then(|store| store.jobs.get(&target_job_id).cloned());
        let Some(job) = job else {
            return Err("送信ジョブが見つかりません".to_string());
        };
        match job.status {
            JobStatus::Completed => {
                let text = job.reply_text.unwrap_or_default().trim().to_string();
                if text.is_empty() {
                    return Err("AI からの返答が空でした".to_string());
                }
                return Ok(text);
            }
            JobStatus::Failed => {
                return Err(job
                    .error_message
                    .unwrap_or_else(|| "AI 返答取得に失敗しました".to_string()));
            }
            JobStatus::Pending => {}
        }
        if Instant::now() >= deadline {
            return Err(format!("AI 返答待ちがタイムアウトしました（{}秒）", max_wait_secs));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn handle_get_reply_tool(app: &AppHandle, id: Value, args: &Value) -> Value {
    let spec = crate::provider::current_provider();
    let provider_name = spec.display_name;
    let get_reply_tool = format!("{}_get_reply", spec.mcp_tool_prefix);
    let requested_job_id = args
        .get("job_id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let wait_seconds = args
        .get("wait_seconds")
        .and_then(|v| v.as_u64())
        .unwrap_or(DEFAULT_WAIT_SECONDS)
        .clamp(1, MAX_WAIT_SECONDS);

    let target_job_id = {
        let Ok(store) = job_store_mutex().lock() else {
            return jsonrpc_tool_text(id, "ジョブストアのロックに失敗しました。".to_string(), true);
        };
        match resolve_job_id_in_store(&store, requested_job_id.as_deref()) {
            Ok(jid) => jid,
            Err(err_msg) => return jsonrpc_tool_text(id, err_msg, true),
        }
    };

    let deadline = Instant::now() + Duration::from_secs(wait_seconds);
    loop {
        let job = job_store_mutex().lock().ok().and_then(|store| store.jobs.get(&target_job_id).cloned());
        let Some(job) = job else {
            return jsonrpc_tool_text(id, "Job not found.".to_string(), true);
        };
        match job.status {
            JobStatus::Completed => return jsonrpc_tool_text(id, job.reply_text.unwrap_or_default(), false),
            JobStatus::Failed => {
                let mut response = jsonrpc_tool_text(id, job.error_message.unwrap_or_default(), true);
                if job.unknown_since.is_some() {
                    response["result"]["structuredContent"] = json!({
                        "wait_state": "unknown", "job_id": target_job_id,
                        "wake_available": stage_wake_target_is_current(&target_job_id)
                    });
                }
                return response;
            }
            JobStatus::Pending => {}
        }
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200).min(deadline.saturating_duration_since(Instant::now()))).await;
    }

    let (stalled, wait_elapsed_secs, last_state, wait_last_delivery, wait_observed_gen) = job_store_mutex()
        .lock()
        .ok()
        .and_then(|s| {
            s.jobs.get(&target_job_id).map(|j| {
                (
                    j.stalled_now,
                    j.sent_at.elapsed().as_secs(),
                    j.last_observed_state.clone(),
                    j.last_observed_delivery.clone(),
                    j.observed_generating,
                )
            })
        })
        .unwrap_or((false, 0, "unknown".to_string(), "unknown".to_string(), false));
    let wait_state = classify_reply_wait_state(stalled);
    let provider_key = provider::current_provider().key;
    crate::append_recovery_log(
        app,
        "mcp_get_reply_wait_ended",
        &format!(
            "provider={}, job_id={}, wait_secs={}, elapsed_secs={}, wait_state={}, last_state={}, last_delivery={}, observed_gen={}, warned={}",
            provider_key,
            target_job_id,
            wait_seconds,
            wait_elapsed_secs,
            wait_state,
            last_state,
            wait_last_delivery,
            wait_observed_gen,
            stalled
        ),
    );
    let stall_hint = if wait_state == "stalled_suspect" {
        "\n※送信中のまま滞留している可能性があります。セッション画面をクリックすると送信が進む場合があります（再送はしません）。"
    } else {
        ""
    };

    let mut response = jsonrpc_tool_text(
        id,
        format!(
            "status: pending\nwait_state: {}\nelapsed_secs: {}\n{} はまだ応答を生成中です（job_id: {}, 状態: {}）。少し待ってから同じ job_id で再度 {} を呼び出してください。{}",
            wait_state, wait_elapsed_secs, provider_name, target_job_id, last_state, get_reply_tool, stall_hint
        ),
        false,
    );
    response["result"]["structuredContent"] = json!({
        "wait_state": wait_state, "job_id": target_job_id, "elapsed_secs": wait_elapsed_secs,
        "wake_available": stage_wake_target_is_current(&target_job_id)
    });
    response
}

pub(crate) fn stage_wake_target_is_current(job_id: &str) -> bool {
    let Some(lease_id) = crate::stage_bridge::active_stage_lease_id() else {
        return false;
    };
    job_store_mutex()
        .lock()
        .is_ok_and(|store| store.can_wake_stage_job(job_id, &lease_id))
}

pub(crate) fn current_stage_wake_job() -> Option<String> {
    let lease_id = crate::stage_bridge::active_stage_lease_id()?;
    let store = job_store_mutex().lock().ok()?;
    let job_id = store.order.back()?;
    store.can_wake_stage_job(job_id, &lease_id).then(|| job_id.clone())
}

async fn observe_reply(app: &AppHandle, target_job_id: String) -> Value {
    let provider_name = provider::current_provider().display_name;
    let id = Value::Null;
    let session = match app.get_webview_window("session") {
        Some(w) => w,
        None => {
            return jsonrpc_tool_text(
                id,
                format!("{} セッション画面を取得できませんでした。", provider_name),
                true,
            );
        }
    };

    let mut last_state = "unknown".to_string();

    loop {
        if safety::is_challenge_blocked() {
            let err_msg = safety::challenge_gate_status().format_mcp_error();
            fail_all_pending_jobs_for_challenge(&err_msg);
            return jsonrpc_tool_text(id, err_msg, true);
        }

        // 5分超過チェック
        if let Ok(mut store) = job_store_mutex().lock() {
            if let Some(job) = store.jobs.get_mut(&target_job_id) {
                if job.status != JobStatus::Pending {
                    return Value::Null;
                }
                if job.sent_at.elapsed() >= Duration::from_secs(JOB_MAX_AGE_SECS) {
                    let elapsed_secs = job.sent_at.elapsed().as_secs();
                    let msg = format!(
                        "{} からの返信待ちが制限時間（5分）を超過したためタイムアウトしました。",
                        provider_name
                    );
                    job.status = JobStatus::Failed;
                    job.error_message = Some(msg.clone());
                    if !job.terminal_logged {
                        job.terminal_logged = true;
                        let provider_key = provider::current_provider().key;
                        crate::append_recovery_log(
                            app,
                            "mcp_job_timeout",
                            &format!(
                                "provider={}, job_id={}, reason=get_reply_ttl_300s, chars={}, elapsed_secs={}, last_state={}, last_delivery={}, observed_generating={}",
                                provider_key,
                                target_job_id,
                                job.sent_text_chars,
                                elapsed_secs,
                                last_state,
                                job.last_observed_delivery,
                                job.observed_generating
                            ),
                        );
                    }
                    return jsonrpc_tool_text(id, msg, true);
                }
            }
        }

        if let Ok(ch_val) = run_bridge_action(&session, "detect_challenge", &json!({}), 3000).await {
            if evaluate_challenge_from_bridge_value(app, &ch_val) {
                let err_msg = safety::challenge_gate_status().format_mcp_error();
                return jsonrpc_tool_text(id, err_msg, true);
            }
        }

        let state_res = run_bridge_action(&session, "get_avatar_state", &json!({}), 4000).await;
        if let Ok(sv) = state_res {
            if let Some(s) = sv.get("state").and_then(|v| v.as_str()) {
                let src = sv.get("source").and_then(|v| v.as_str());
                last_state = effective_mcp_avatar_state(s, src).to_string();
            }
        }

        if let Ok(meta_val) = run_bridge_action(
            &session,
            "get_messages_meta",
            &json!({ "limit": 5, "includeMessages": false }),
            10000,
        )
        .await
        {
            if let Ok(meta) = serde_json::from_value::<BridgeMessagesMeta>(meta_val) {
                let meta_is_gen = meta.is_generating.unwrap_or(false);
                let stop_diag_str = meta.stop_button_diag.as_deref().unwrap_or("none");
                let delivery_str = meta.delivery_status.as_deref().unwrap_or("ok");
                let eval_outcome: Option<(CompletionEval, usize, u64, bool, u64, Option<u64>, Option<u64>, bool)> =
                    if let Ok(mut store) = job_store_mutex().lock() {
                        if let Some(job) = store.jobs.get_mut(&target_job_id) {
                            let elapsed = job.sent_at.elapsed().as_secs();
                            let sent_chars = job.sent_text_chars;
                            let wake_attempted = job.noactivate_wake_attempted;
                            let gap_secs = job.pre_send_gap_secs;
                            let prev_first_working = job.first_working_elapsed_secs;
                            let ev = evaluate_reply_completion_at(job, &meta, &last_state, elapsed);
                            job.stalled_now = stage_stall_is_current(job, &meta, elapsed);
                            let new_first_working = job.first_working_elapsed_secs;
                            let working_just_detected =
                                prev_first_working.is_none() && new_first_working.is_some();
                            let working_log_secs = if working_just_detected {
                                new_first_working
                            } else {
                                None
                            };
                            let idle_gen_continuous_secs = job
                                .idle_gen_since_secs
                                .map(|since| elapsed.saturating_sub(since))
                                .unwrap_or(0);
                            let idle_gen_suspect_now =
                                matches!(ev, CompletionEval::Waiting)
                                    && should_log_idle_gen_suspect(
                                        job.idle_gen_suspect_logged,
                                        &last_state,
                                        meta_is_gen,
                                        idle_gen_continuous_secs,
                                    );
                            if idle_gen_suspect_now {
                                job.idle_gen_suspect_logged = true;
                            }
                            match &ev {
                                CompletionEval::Completed(reply_text) => {
                                    job.status = JobStatus::Completed;
                                    job.reply_text = Some(reply_text.clone());
                                    job.terminal_logged = true;
                                }
                                CompletionEval::DeliveryUnconfirmed {
                                    delivery_status,
                                    detail,
                                } => {
                                    let err_msg = format_delivery_unconfirmed_error(
                                        provider_name,
                                        delivery_status,
                                        detail.as_deref(),
                                    );
                                    job.status = JobStatus::Failed;
                                    job.error_message = Some(err_msg);
                                    job.terminal_logged = true;
                                }
                                CompletionEval::SendStalledIdle {
                                    elapsed_secs,
                                    delivery_status,
                                    detail,
                                } => {
                                    let err_msg = format_send_stalled_idle_error(
                                        provider_name,
                                        *elapsed_secs,
                                        delivery_status,
                                        detail.as_deref(),
                                    );
                                    job.unknown_since = Some(Instant::now());
                                    job.status = JobStatus::Failed;
                                    job.error_message = Some(err_msg);
                                    job.terminal_logged = true;
                                }
                                CompletionEval::EarlyStallWarning { .. }
                                | CompletionEval::Waiting => {}
                            }
                            Some((
                                ev,
                                sent_chars,
                                elapsed,
                                wake_attempted,
                                gap_secs,
                                working_log_secs,
                                new_first_working,
                                idle_gen_suspect_now,
                            ))
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                if let Some((
                    ev,
                    sent_chars,
                    elapsed,
                    wake_attempted,
                    gap_secs,
                    working_just_secs,
                    first_working_secs,
                    idle_gen_suspect_now,
                )) = eval_outcome
                {
                    let is_focused = session.is_focused().unwrap_or(false);
                    let provider_key = provider::current_provider().key;
                    if let Some(fw_secs) = working_just_secs {
                        crate::append_recovery_log(
                            app,
                            "mcp_job_working",
                            &format!(
                                "provider={}, job_id={}, chars={}, first_working_secs={}, last_state={}, is_gen={}, stop_diag={}, focused={}",
                                provider_key,
                                target_job_id,
                                sent_chars,
                                fw_secs,
                                last_state,
                                meta_is_gen,
                                stop_diag_str,
                                is_focused
                            ),
                        );
                    }
                    if idle_gen_suspect_now {
                        crate::append_recovery_log(
                            app,
                            "mcp_job_idle_gen_suspect",
                            &format!(
                                "provider={}, job_id={}, elapsed_secs={}, last_state={}, is_gen={}, delivery={}, stop_diag={}, focused={}",
                                provider_key,
                                target_job_id,
                                elapsed,
                                last_state,
                                meta_is_gen,
                                delivery_str,
                                stop_diag_str,
                                is_focused
                            ),
                        );
                    }
                    match ev {
                        CompletionEval::Completed(reply_text) => {
                            let (fw_str, gen_str) =
                                format_job_working_metrics(first_working_secs, elapsed);
                            crate::append_recovery_log(
                                app,
                                "mcp_job_completed",
                                &format!(
                                    "provider={}, job_id={}, chars={}, reply_chars={}, elapsed_secs={}, first_working_secs={}, gen_secs={}, focused={}",
                                    provider_key,
                                    target_job_id,
                                    sent_chars,
                                    reply_text.chars().count(),
                                    elapsed,
                                    fw_str,
                                    gen_str,
                                    is_focused
                                ),
                            );
                            return jsonrpc_tool_text(id, reply_text, false);
                        }
                        CompletionEval::DeliveryUnconfirmed {
                            delivery_status,
                            detail,
                        } => {
                            let err_msg = format_delivery_unconfirmed_error(
                                provider_name,
                                &delivery_status,
                                detail.as_deref(),
                            );
                            crate::append_recovery_log(
                                app,
                                "mcp_delivery_unconfirmed",
                                &format!(
                                    "job_id={}, chars={}, elapsed_secs={}, status={}, detail={:?}, focused={}",
                                    target_job_id,
                                    sent_chars,
                                    elapsed,
                                    delivery_status,
                                    detail,
                                    is_focused
                                ),
                            );
                            emit_delivery_stall_notice(
                                app,
                                "error",
                                "DELIVERY_UNCONFIRMED",
                                "送信の配信が確認できませんでした。セッション画面を確認してください。",
                            );
                            return jsonrpc_tool_text(id, err_msg, true);
                        }
                        CompletionEval::SendStalledIdle {
                            elapsed_secs,
                            delivery_status,
                            detail,
                        } => {
                            let err_msg = format_send_stalled_idle_error(
                                provider_name,
                                elapsed_secs,
                                &delivery_status,
                                detail.as_deref(),
                            );
                            crate::append_recovery_log(
                                app,
                                "mcp_send_stalled_idle",
                                &format!(
                                    "job_id={}, chars={}, elapsed_secs={}, status={}, detail={:?}, last_state={}, is_gen={}, focused={}",
                                    target_job_id,
                                    sent_chars,
                                    elapsed_secs,
                                    delivery_status,
                                    detail,
                                    last_state,
                                    meta_is_gen,
                                    is_focused
                                ),
                            );
                            emit_delivery_stall_notice(
                                app,
                                "error",
                                "SEND_STALLED_IDLE",
                                &format!(
                                    "送信後 {} 秒経過しても応答が開始されませんでした。セッション画面をクリック・確認してください。",
                                    elapsed_secs
                                ),
                            );
                            return jsonrpc_tool_text(id, err_msg, true);
                        }
                        CompletionEval::EarlyStallWarning {
                            elapsed_secs,
                            delivery_status,
                            detail,
                        } => {
                            let is_visible = session.is_visible().unwrap_or(false);
                            let is_minimized = session.is_minimized().unwrap_or(false);
                            let fullscreen_busy = is_user_in_fullscreen_or_presentation();
                            let should_wake = should_wake_on_stall_warning(
                                wake_attempted,
                                gap_secs,
                                is_visible,
                                is_minimized,
                                is_focused,
                                fullscreen_busy,
                            );
                            let mut wake_actually_applied = false;
                            if should_wake {
                                let restore = try_show_session_noactivate(&session);
                                wake_actually_applied = restore.is_some();
                                let show_ret = restore.map(|r| r.show_ret).unwrap_or(-1);
                                let wake_gen = restore.map(|r| r.generation).unwrap_or(0);
                                if wake_actually_applied {
                                    if let Ok(mut store) = job_store_mutex().lock() {
                                        if let Some(job) = store.jobs.get_mut(&target_job_id) {
                                            job.noactivate_wake_attempted = true;
                                        }
                                    }
                                }
                                crate::append_recovery_log(
                                    app,
                                    "noactivate_wake_start",
                                    &format!(
                                        "phase=stall_warning, job_id={}, gap_secs={}, was_visible={}, was_minimized={}, focused={}, applied={}, show_ret={}, gen={}",
                                        target_job_id,
                                        gap_secs,
                                        is_visible,
                                        is_minimized,
                                        is_focused,
                                        wake_actually_applied,
                                        show_ret,
                                        wake_gen
                                    ),
                                );
                                if let Some(r) = restore {
                                    spawn_noactivate_wake_restore_task(
                                        app.clone(),
                                        session.clone(),
                                        r,
                                        "stall_warning",
                                    );
                                }
                            } else {
                                let skip_reason = crate::classify_wake_skip_reason(
                                    wake_attempted,
                                    gap_secs,
                                    crate::NO_ACTIVATE_WAKE_STALL_GAP_SECS,
                                    is_visible,
                                    is_minimized,
                                    fullscreen_busy,
                                )
                                .unwrap_or("unknown");
                                crate::append_recovery_log(
                                    app,
                                    "noactivate_wake_skipped",
                                    &format!(
                                        "phase=stall_warning, provider={}, job_id={}, reason={}, gap_secs={}, threshold_secs={}, visible={}, minimized={}, focused={}, fullscreen={}",
                                        provider_key,
                                        target_job_id,
                                        skip_reason,
                                        gap_secs,
                                        crate::NO_ACTIVATE_WAKE_STALL_GAP_SECS,
                                        is_visible,
                                        is_minimized,
                                        is_focused,
                                        fullscreen_busy
                                    ),
                                );
                            }
                            crate::append_recovery_log(
                                app,
                                "mcp_delivery_stall_warning",
                                &format!(
                                    "job_id={}, chars={}, elapsed_secs={}, status={}, detail={:?}, last_state={}, is_gen={}, focused={}, wake_attempted={}, gap_secs={}",
                                    target_job_id,
                                    sent_chars,
                                    elapsed_secs,
                                    delivery_status,
                                    detail,
                                    last_state,
                                    meta_is_gen,
                                    is_focused,
                                    wake_actually_applied || wake_attempted,
                                    gap_secs
                                ),
                            );
                            emit_delivery_stall_notice(
                                app,
                                "warning",
                                "DELIVERY_STALL_WARNING",
                                "送信中のまま止まっています（セッション画面をクリックすると進む場合があります）。",
                            );
                            if crate::stage_bridge::is_stage_participating() && !is_focused {
                                let should_notify_tray = job_store_mutex()
                                    .lock()
                                    .ok()
                                    .and_then(|mut s| {
                                        s.jobs.get_mut(&target_job_id).map(|j| {
                                            if j.stage_tray_notified {
                                                false
                                            } else {
                                                j.stage_tray_notified = true;
                                                true
                                            }
                                        })
                                    })
                                    .unwrap_or(false);
                                if should_notify_tray {
                                    crate::stage_bridge::notify_stage_stall_fallback(
                                        app,
                                        &target_job_id,
                                    );
                                }
                            }
                        }
                        CompletionEval::Waiting => {}
                    }
                }
            }
        }

        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_headers(host: &str, token: Option<&str>, origin: Option<&str>) -> HashMap<String, String> {
        let mut h = HashMap::new();
        h.insert("host".to_string(), host.to_string());
        if let Some(t) = token {
            h.insert("authorization".to_string(), format!("Bearer {}", t));
        }
        if let Some(o) = origin {
            h.insert("origin".to_string(), o.to_string());
        }
        h
    }

    fn make_job(anchor_user_index: isize, base_total: usize, base_asst: usize) -> McpJob {
        let base_user = base_total.saturating_sub(base_asst);
        McpJob {
            job_id: "job-1".to_string(),
            sent_at: Instant::now(),
            anchor_user_index,
            seen_user_at_tail: false,
            baseline_total_count: base_total,
            baseline_assistant_count: base_asst,
            baseline_user_count: base_user,
            baseline_last_user_index: if base_total > 0 {
                (base_total as isize) - 2
            } else {
                -1
            },
            baseline_assistant_text: Some("うん".to_string()),
            sent_text_chars: 120,
            early_stall_warned: false,
            stage_lease_id: None,
            stalled_now: false,
            unknown_since: None,
            observed_generating: false,
            first_working_elapsed_secs: None,
            idle_gen_suspect_logged: false,
            sending_idle_since_secs: None,
            idle_gen_since_secs: None,
            last_observed_state: "unknown".to_string(),
            last_observed_delivery: "ok".to_string(),
            terminal_logged: false,
            stage_tray_notified: false,
            pre_send_gap_secs: 0,
            noactivate_wake_attempted: false,
            status: JobStatus::Pending,
            reply_text: None,
            error_message: None,
            last_observed_assistant_text: None,
            stable_poll_count: 0,
        }
    }

    #[test]
    fn test_constant_time_eq_and_token_generation() {
        let tok1 = generate_auth_token();
        let tok2 = generate_auth_token();
        assert_eq!(tok1.len(), 64);
        assert_ne!(tok1, tok2);
        assert!(constant_time_eq(tok1.as_bytes(), tok1.as_bytes()));
        assert!(!constant_time_eq(tok1.as_bytes(), tok2.as_bytes()));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn test_validate_http_request_security_checks() {
        let tok = "secret_token_123";
        // OK (127.0.0.1 / localhost)
        assert!(validate_http_request(
            "POST",
            "/mcp",
            &base_headers("127.0.0.1:18765", Some(tok), None),
            18765,
            tok
        )
        .is_ok());
        assert!(validate_http_request(
            "DELETE",
            "/mcp",
            &base_headers("localhost:18765", Some(tok), None),
            18765,
            tok
        )
        .is_ok());

        // Host 不正 -> 403
        let rej_host = validate_http_request(
            "POST",
            "/mcp",
            &base_headers("evil.example:18765", Some(tok), None),
            18765,
            tok,
        )
        .unwrap_err();
        assert_eq!(rej_host.status_code, 403);

        // Origin ヘッダあり -> 403
        let rej_origin = validate_http_request(
            "POST",
            "/mcp",
            &base_headers("127.0.0.1:18765", Some(tok), Some("https://evil.com")),
            18765,
            tok,
        )
        .unwrap_err();
        assert_eq!(rej_origin.status_code, 403);

        // トークン不一致 / 欠如 -> 401
        let rej_auth = validate_http_request(
            "POST",
            "/mcp",
            &base_headers("127.0.0.1:18765", Some("wrong"), None),
            18765,
            tok,
        )
        .unwrap_err();
        assert_eq!(rej_auth.status_code, 401);

        // 別パス -> 404
        let rej_path = validate_http_request(
            "POST",
            "/other",
            &base_headers("127.0.0.1:18765", Some(tok), None),
            18765,
            tok,
        )
        .unwrap_err();
        assert_eq!(rej_path.status_code, 404);

        // GET -> 405
        let rej_method = validate_http_request(
            "GET",
            "/mcp",
            &base_headers("127.0.0.1:18765", Some(tok), None),
            18765,
            tok,
        )
        .unwrap_err();
        assert_eq!(rej_method.status_code, 405);
    }

    #[test]
    fn test_jsonrpc_initialize_and_tools_list() {
        let init_res = handle_initialize(json!(1));
        assert_eq!(init_res["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(
            init_res["result"]["serverInfo"]["name"],
            "desktop-mascot-for-muse"
        );

        let list_res = handle_tools_list(json!(2));
        let tools = list_res["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["name"], "muse_send_message");
        assert_eq!(tools[1]["name"], "muse_get_reply");
        assert!(tools[1]["description"]
            .as_str()
            .unwrap()
            .contains("要約・言い換えをせず"));

        let list_stage = handle_tools_list_for(json!(3), true);
        let stage_tools = list_stage["result"]["tools"].as_array().unwrap();
        assert_eq!(stage_tools.len(), 5);
        assert_eq!(stage_tools[2]["name"], "muse_get_stage_profile");
        assert_eq!(stage_tools[3]["name"], "muse_render_speech");
        assert_eq!(stage_tools[4]["name"], "muse_stage_participation");
    }

    #[test]
    fn test_evaluate_reply_completion_identical_short_reply_and_repeat_prompt() {
        // 送信前: [..., assistant("うん")] (total=10, asst=5, last_asst_idx=9)
        // 送信後: [..., assistant("うん"), user("こんにちは")] (anchor_user_index=10, total=11)
        let mut job = make_job(10, 10, 5);

        // まだ assistant がアンカーより後ろに出ていない -> Waiting
        let meta_before_reply = BridgeMessagesMeta {
            total_count: 11,
            assistant_count: 5,
            user_count: 6,
            last_user_index: 10,
            last_assistant_index: 9,
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "うん".to_string(),
                options: vec![],
            }),
            messages: vec![],
            delivery_status: None,
            delivery_detail: None,
            is_generating: None,
            stop_button_diag: None,
        };
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta_before_reply, "idle"),
            CompletionEval::Waiting
        );

        // 前回と一言一句同じ「うん」が index=11 で出現（ただし thinking 中） -> Waiting
        let meta_streaming = BridgeMessagesMeta {
            total_count: 12,
            assistant_count: 6,
            user_count: 6,
            last_user_index: 10,
            last_assistant_index: 11,
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "うん".to_string(),
                options: vec![],
            }),
            messages: vec![],
            delivery_status: None,
            delivery_detail: None,
            is_generating: None,
            stop_button_diag: None,
        };
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta_streaming, "thinking"),
            CompletionEval::Waiting
        );

        // idle になった 1 回目のポーリング -> 安定カウント=1 なので Waiting
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta_streaming, "idle"),
            CompletionEval::Waiting
        );

        // idle かつ同一本文の 2 回目のポーリング -> 完了！
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta_streaming, "idle"),
            CompletionEval::Completed("うん".to_string())
        );
    }

    #[test]
    fn test_evaluate_reply_completion_resets_stability_while_streaming_text_changes() {
        let mut job = make_job(10, 10, 5);
        let meta1 = BridgeMessagesMeta {
            total_count: 12,
            assistant_count: 6,
            user_count: 6,
            last_user_index: 10,
            last_assistant_index: 11,
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "はい、確認".to_string(),
                options: vec![],
            }),
            messages: vec![],
            delivery_status: None,
            delivery_detail: None,
            is_generating: None,
            stop_button_diag: None,
        };
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta1, "idle"),
            CompletionEval::Waiting
        );

        // 本文が伸びた（ストリーミング継続）場合はカウントが 1 にリセットされる
        let meta2 = BridgeMessagesMeta {
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "はい、確認しました！".to_string(),
                options: vec!["次へ".to_string()],
            }),
            ..meta1.clone()
        };
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta2, "idle"),
            CompletionEval::Waiting
        );
        // 次のポーリングで安定 -> 完了（選択肢も付記）
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta2, "idle"),
            CompletionEval::Completed("はい、確認しました！\n\n[選択肢]\n- 次へ".to_string())
        );
    }

    #[test]
    fn test_resolve_job_id_in_store_unknown_and_empty() {
        let mut store = JobStore::default();
        // 空ストア + job_id 省略
        let err_empty = resolve_job_id_in_store(&store, None).unwrap_err();
        assert!(err_empty.contains("muse_send_message"));

        // 未知 job_id（再起動による消失想定）
        let err_unknown = resolve_job_id_in_store(&store, Some("missing-job-999")).unwrap_err();
        assert!(err_unknown.contains("missing-job-999"));
        assert!(err_unknown.contains("再起動"));

        // 登録後は取得可能
        store.insert(make_job(3, 3, 1));
        assert_eq!(resolve_job_id_in_store(&store, None).unwrap(), "job-1");
        assert_eq!(
            resolve_job_id_in_store(&store, Some("job-1")).unwrap(),
            "job-1"
        );

        // Issue #102: Gemini プロバイダ指定時は gemini_send_message が案内され muse_send_message が出ないこと
        let empty_store = JobStore::default();
        let gem_empty =
            resolve_job_id_in_store_for_spec(&empty_store, None, &crate::provider::GEMINI_PROVIDER)
                .unwrap_err();
        assert!(gem_empty.contains("gemini_send_message"));
        assert!(!gem_empty.contains("muse_send_message"));

        let gem_unknown = resolve_job_id_in_store_for_spec(
            &empty_store,
            Some("missing-gem-1"),
            &crate::provider::GEMINI_PROVIDER,
        )
        .unwrap_err();
        assert!(gem_unknown.contains("gemini_send_message"));
        assert!(!gem_unknown.contains("muse_send_message"));
    }

    #[test]
    fn test_evaluate_reply_completion_virtual_scroll_shifted_indices() {
        // 仮想スクロールで DOM 件数が 20 で頭打ちのケース
        // 送信直前: total=20, asst=10, last_asst_idx=19, last_user_idx=18
        // 送信直後: 古い要素が押し出され total=20 のまま last_user_idx=19, last_assistant_idx=18
        let mut job = make_job(19, 20, 10);

        let meta_after_send = BridgeMessagesMeta {
            total_count: 20,
            assistant_count: 10,
            user_count: 10,
            last_user_index: 19,
            last_assistant_index: 18,
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "うん".to_string(),
                options: vec![],
            }),
            messages: vec![],
            delivery_status: None,
            delivery_detail: None,
            is_generating: None,
            stop_button_diag: None,
        };
        // 送信直後の状態観測で seen_user_at_tail = true になる
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta_after_send, "idle"),
            CompletionEval::Waiting
        );
        assert!(job.seen_user_at_tail);

        // 返信後: さらに押し出され total=20 のまま last_user_idx=18, last_assistant_idx=19 (== anchor_user_index)
        // かつ返信が前回と同じ「うん」でも、末尾反転により完了検知できること
        let meta_after_reply = BridgeMessagesMeta {
            total_count: 20,
            assistant_count: 10,
            user_count: 10,
            last_user_index: 18,
            last_assistant_index: 19,
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "うん".to_string(),
                options: vec![],
            }),
            messages: vec![],
            delivery_status: None,
            delivery_detail: None,
            is_generating: None,
            stop_button_diag: None,
        };
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta_after_reply, "idle"),
            CompletionEval::Waiting
        );
        assert_eq!(
            evaluate_reply_completion(&mut job, &meta_after_reply, "idle"),
            CompletionEval::Completed("うん".to_string())
        );
    }

    #[test]
    fn test_stateless_session_accepts_stale_or_missing_session_id_after_restart() {
        let tok = "valid_bearer_token_abc";

        // 1. Mcp-Session-Id 未提示 + 正当 Bearer トークン -> 許可
        let headers_no_sid = base_headers("127.0.0.1:18765", Some(tok), None);
        assert!(validate_http_request("POST", "/mcp", &headers_no_sid, 18765, tok).is_ok());
        let mut restarted_sessions: HashSet<String> = HashSet::new();
        assert_eq!(
            resolve_session_acceptance(&headers_no_sid, &mut restarted_sessions),
            None
        );
        assert!(restarted_sessions.is_empty());

        // 2. サーバー再起動後（空の sessions）に旧 Mcp-Session-Id を提示 + 正当 Bearer トークン -> 透過受け入れ（404 にしない）
        let mut headers_stale_sid = base_headers("127.0.0.1:18765", Some(tok), None);
        headers_stale_sid.insert(
            "mcp-session-id".to_string(),
            "stale-session-from-previous-process".to_string(),
        );
        assert!(validate_http_request("POST", "/mcp", &headers_stale_sid, 18765, tok).is_ok());
        let accepted_sid = resolve_session_acceptance(&headers_stale_sid, &mut restarted_sessions);
        assert_eq!(
            accepted_sid.as_deref(),
            Some("stale-session-from-previous-process")
        );
        assert!(restarted_sessions.contains("stale-session-from-previous-process"));

        // 3. 旧 Mcp-Session-Id があっても Bearer トークン不正なら 401 拒否される
        let mut headers_bad_auth = base_headers("127.0.0.1:18765", Some("wrong_token"), None);
        headers_bad_auth.insert(
            "mcp-session-id".to_string(),
            "stale-session-from-previous-process".to_string(),
        );
        let rej = validate_http_request("POST", "/mcp", &headers_bad_auth, 18765, tok).unwrap_err();
        assert_eq!(rej.status_code, 401);
    }

    #[test]
    fn test_should_skip_mcp_rebind_and_rapid_rebind_after_stop() {
        assert!(should_skip_mcp_rebind(
            true,
            18765,
            "tok_abc",
            true,
            18765,
            "tok_abc"
        ));
        assert!(!should_skip_mcp_rebind(
            false,
            18765,
            "tok_abc",
            true,
            18765,
            "tok_abc"
        ));
        assert!(!should_skip_mcp_rebind(
            true,
            18765,
            "tok_abc",
            true,
            18766,
            "tok_abc"
        ));
        assert!(!should_skip_mcp_rebind(
            true,
            18765,
            "tok_abc",
            true,
            18765,
            "tok_xyz"
        ));
        assert!(!should_skip_mcp_rebind(
            true,
            18765,
            "tok_abc",
            false,
            18765,
            "tok_abc"
        ));

        // 停止通知で drop(listener) 完了を待てば同一ポートに即座に再バインドできること
        tauri::async_runtime::block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let bound_port = listener.local_addr().unwrap().port();
            let (tx, mut rx) = oneshot::channel::<()>();
            let (stopped_tx, stopped_rx) = oneshot::channel::<()>();

            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.try_recv() {
                        Ok(()) | Err(tokio::sync::oneshot::error::TryRecvError::Closed) => break,
                        Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
                    }
                    let _ = tokio::time::timeout(Duration::from_millis(50), listener.accept()).await;
                }
                drop(listener);
                let _ = stopped_tx.send(());
            });

            let _ = tx.send(());
            tokio::time::timeout(Duration::from_millis(500), stopped_rx)
                .await
                .expect("listener stop wait should not timeout")
                .expect("stopped_tx should send");

            let rebind = TcpListener::bind(format!("127.0.0.1:{}", bound_port)).await;
            assert!(rebind.is_ok(), "rebind after stop failed: {:?}", rebind.err());
        });
    }

    #[test]
    fn test_mcp_send_in_flight_guard_raii_drop_paths() {
        assert!(MCP_SEND_IN_FLIGHT_ERROR.contains("[NOT_SENT:SEND_IN_FLIGHT]"));
        assert!(MCP_SEND_IN_FLIGHT_ERROR.contains("未送信"));

        let flag = AtomicBool::new(false);

        // 1. 取得中は並行リクエストを非ブロッキングで拒否し、スコープ抜出（正常終了）で解放される
        {
            let guard = McpSendInFlightGuard::try_acquire(&flag);
            assert!(guard.is_some());
            assert!(flag.load(Ordering::Acquire));
            assert!(McpSendInFlightGuard::try_acquire(&flag).is_none());
        }
        assert!(!flag.load(Ordering::Acquire));

        // 2. 早期 return 経路でも Drop により必ず解放される
        fn early_return_path(f: &AtomicBool) -> bool {
            let Some(_guard) = McpSendInFlightGuard::try_acquire(f) else {
                return false;
            };
            assert!(f.load(Ordering::Acquire));
            if true {
                return true;
            }
            false
        }
        assert!(early_return_path(&flag));
        assert!(!flag.load(Ordering::Acquire));

        // 3. `?` 演算子によるエラー伝播経路でも Drop により必ず解放される
        fn question_mark_err_path(f: &AtomicBool) -> Result<(), &'static str> {
            let _guard = McpSendInFlightGuard::try_acquire(f).ok_or("already_in_flight")?;
            assert!(f.load(Ordering::Acquire));
            let failing: Result<(), &'static str> = Err("bridge_failed");
            failing?;
            Ok(())
        }
        assert_eq!(question_mark_err_path(&flag), Err("bridge_failed"));
        assert!(!flag.load(Ordering::Acquire));

        // 解放後に再取得できること
        let reacquired = McpSendInFlightGuard::try_acquire(&flag);
        assert!(reacquired.is_some());
        drop(reacquired);
        assert!(!flag.load(Ordering::Acquire));
    }

    #[test]
    fn test_muse_and_gemini_mcp_send_share_unified_pre_send_recovery_path() {
        // Muse (18765) / Gemini (18766) 双方のプロバイダ定義を確認
        assert_eq!(crate::provider::MUSE_PROVIDER.default_mcp_port, 18765);
        assert_eq!(crate::provider::MUSE_PROVIDER.mcp_tool_prefix, "muse");
        assert_eq!(crate::provider::GEMINI_PROVIDER.default_mcp_port, 18766);
        assert_eq!(crate::provider::GEMINI_PROVIDER.mcp_tool_prefix, "gemini");

        // handle_send_message_tool が共通の送信前リカバリと統一ブリッジ送信ヘルパーを経由し、
        // 生の run_bridge_action(&session, "send_message", ...) 直叩きが残っていないことを検証 (Issue #93)
        let src = include_str!("mcp_server.rs");
        let fn_start = src
            .find("async fn handle_send_message_tool(")
            .expect("handle_send_message_tool must exist");
        let fn_end = src[fn_start..]
            .find("\nfn resolve_job_id_in_store_for_spec(")
            .map(|offset| fn_start + offset)
            .expect("end of handle_send_message_tool");
        let send_fn_body = &src[fn_start..fn_end];

        assert!(send_fn_body.contains("McpSendInFlightGuard::try_acquire(&MCP_SEND_IN_FLIGHT)"));
        assert!(send_fn_body.contains("prepare_session_before_bridge_send(app, &session, \"mcp_send_message\")"));
        assert!(send_fn_body.contains("send_message_via_bridge_with_diag(app, &session, text, \"mcp_send_message\")"));
        assert!(
            !send_fn_body.contains("run_bridge_action(&session, \"send_message\""),
            "handle_send_message_tool must not bypass send_message_via_bridge"
        );

        // prepare_session_before_bridge_send が check_health・レート制限消費・ベースライン取得より前にあること
        let prep_pos = send_fn_body
            .find("prepare_session_before_bridge_send(")
            .unwrap();
        let health_pos = send_fn_body.find("\"check_health\"").unwrap();
        let busy_pos = send_fn_body.find("\"get_avatar_state\"").unwrap();
        let safety_pos = send_fn_body.find("\"inspect_reload_safety\"").unwrap();
        let rate_pos = send_fn_body.find("check_and_record_send").unwrap();
        let meta_pos = send_fn_body.find("\"get_messages_meta\"").unwrap();
        assert!(prep_pos < health_pos, "pre-send recovery must run before check_health");
        assert!(prep_pos < rate_pos, "pre-send recovery must run before rate limit check");
        assert!(prep_pos < meta_pos, "pre-send recovery must run before pre_meta baseline");
        // Issue #148: ビジーチェックで拒否された未送信でレート制限を消費しないこと
        assert!(busy_pos < rate_pos, "avatar busy check must run before rate limit recording");
        assert!(safety_pos < rate_pos, "stop-button busy check must run before rate limit recording");
        assert!(rate_pos < meta_pos, "rate limit check must run before pre_meta baseline");
    }

    #[test]
    fn test_issue148_blob_size_avatar_state_does_not_block_mcp_send_or_completion() {
        // blob_size 推定はカスタムアバターで誤判定するため MCP では idle 扱い
        assert_eq!(effective_mcp_avatar_state("making_something", Some("blob_size")), "idle");
        assert_eq!(effective_mcp_avatar_state("working", Some("blob_size")), "idle");
        assert!(!is_busy_avatar_state(effective_mcp_avatar_state(
            "making_something",
            Some("blob_size")
        )));

        // Fiber / xpath_status / xpath_status_override 等の正規判定ソースは引き続きビジー扱い
        assert_eq!(effective_mcp_avatar_state("making_something", Some("fiber")), "making_something");
        assert!(is_busy_avatar_state(effective_mcp_avatar_state(
            "making_something",
            Some("fiber")
        )));
        assert!(is_busy_avatar_state(effective_mcp_avatar_state(
            "working",
            Some("xpath_status_override")
        )));
        assert!(is_busy_avatar_state(effective_mcp_avatar_state("working", None)));

        // 完了判定でも blob_size 由来の making_something でブロックされず 2 回安定で完了できること
        let mut job = make_job(10, 10, 5);
        let meta_replied = BridgeMessagesMeta {
            total_count: 12,
            assistant_count: 6,
            user_count: 6,
            last_user_index: 10,
            last_assistant_index: 11,
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "カスタムアバターでも完了するよ".to_string(),
                options: vec![],
            }),
            messages: vec![],
            delivery_status: Some("ok".to_string()),
            delivery_detail: None,
            is_generating: Some(false),
            stop_button_diag: None,
        };
        let eff = effective_mcp_avatar_state("making_something", Some("blob_size"));
        assert_eq!(
            evaluate_reply_completion_at(&mut job, &meta_replied, eff, 5),
            CompletionEval::Waiting
        );
        assert_eq!(
            evaluate_reply_completion_at(&mut job, &meta_replied, eff, 7),
            CompletionEval::Completed("カスタムアバターでも完了するよ".to_string())
        );
    }

    #[test]
    fn test_evaluate_reply_completion_delivery_unconfirmed_and_stall_lifecycle() {
        // 1. DOM で「配信が確認されていません」を検知 -> 経過秒数に関わらず即 DeliveryUnconfirmed
        let mut job_unconfirmed = make_job(10, 10, 5);
        let meta_unconfirmed = BridgeMessagesMeta {
            total_count: 11,
            assistant_count: 5,
            user_count: 6,
            last_user_index: 10,
            last_assistant_index: 9,
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "うん".to_string(),
                options: vec![],
            }),
            messages: vec![],
            delivery_status: Some("unconfirmed".to_string()),
            delivery_detail: Some("配信が確認されていません".to_string()),
            is_generating: None,
            stop_button_diag: None,
        };
        assert_eq!(
            evaluate_reply_completion_at(&mut job_unconfirmed, &meta_unconfirmed, "idle", 3),
            CompletionEval::DeliveryUnconfirmed {
                delivery_status: "unconfirmed".to_string(),
                detail: Some("配信が確認されていません".to_string()),
            }
        );

        let err_unconfirmed = format_delivery_unconfirmed_error(
            "Muse",
            "unconfirmed",
            Some("配信が確認されていません"),
        );
        assert!(err_unconfirmed.starts_with(DELIVERY_UNCONFIRMED_ERROR_PREFIX));
        assert!(!err_unconfirmed.contains("[NOT_SENT:"));
        assert!(err_unconfirmed.contains("自動再送は行いません"));

        // 2. 送信中 (sending) + idle 滞留 -> 17秒は Waiting、18秒で 1回だけ EarlyStallWarning、25秒は Waiting、60秒で SendStalledIdle
        let mut job_stalled = make_job(10, 10, 5);
        let meta_sending = BridgeMessagesMeta {
            delivery_status: Some("sending".to_string()),
            delivery_detail: Some("送信中".to_string()),
            ..meta_unconfirmed.clone()
        };
        assert_eq!(
            evaluate_reply_completion_at(&mut job_stalled, &meta_sending, "idle", 17),
            CompletionEval::Waiting
        );
        assert_eq!(
            evaluate_reply_completion_at(&mut job_stalled, &meta_sending, "idle", 18),
            CompletionEval::EarlyStallWarning {
                elapsed_secs: 18,
                delivery_status: "sending".to_string(),
                detail: Some("送信中".to_string()),
            }
        );
        // 早期警告は重複発火しない
        assert_eq!(
            evaluate_reply_completion_at(&mut job_stalled, &meta_sending, "idle", 25),
            CompletionEval::Waiting
        );
        assert!(stage_stall_is_current(&job_stalled, &meta_sending, 25));
        let mut recovered_job = job_stalled.clone();
        evaluate_reply_completion_at(&mut recovered_job, &meta_sending, "working", 26);
        assert!(recovered_job.early_stall_warned);
        assert!(!stage_stall_is_current(&recovered_job, &meta_sending, 26));
        assert_eq!(
            evaluate_reply_completion_at(&mut job_stalled, &meta_sending, "idle", 90),
            CompletionEval::SendStalledIdle {
                elapsed_secs: 90,
                delivery_status: "sending".to_string(),
                detail: Some("送信中".to_string()),
            }
        );

        let err_stalled =
            format_send_stalled_idle_error("Gemini", 60, "ok", None);
        assert!(err_stalled.starts_with(SEND_STALLED_IDLE_ERROR_PREFIX));
        assert!(!err_stalled.contains("[NOT_SENT:"));
        assert!(err_stalled.contains("自動再送は行いません"));

        // 3. 一度でも生成中 (working) を観測した後の長考では SendStalledIdle を誤爆しない
        let mut job_long_think = make_job(10, 10, 5);
        let meta_ok_tail = BridgeMessagesMeta {
            delivery_status: Some("ok".to_string()),
            delivery_detail: None,
            ..meta_unconfirmed.clone()
        };
        assert_eq!(
            evaluate_reply_completion_at(&mut job_long_think, &meta_ok_tail, "working", 5),
            CompletionEval::Waiting
        );
        assert!(job_long_think.observed_generating);
        assert_eq!(
            evaluate_reply_completion_at(&mut job_long_think, &meta_ok_tail, "idle", 75),
            CompletionEval::Waiting
        );

        // 4. ベースライン突合: 送信前の古い末尾 user のまま変化なしなら滞留失敗を誤爆しない
        let mut job_stale_user = make_job(11, 11, 5);
        job_stale_user.baseline_user_count = 6;
        job_stale_user.baseline_last_user_index = 10;
        assert_eq!(
            evaluate_reply_completion_at(&mut job_stale_user, &meta_ok_tail, "idle", 70),
            CompletionEval::Waiting
        );

        // 5. 案1 (Issue #134): delivery=ok かつ停止ボタン検知 (is_generating=Some(true)) があれば
        //    アバター状態が idle でも生成中とみなして EarlyStallWarning / SendStalledIdle を誤爆しないこと
        //    （※ delivery=sending + idle + 停止ボタンは Issue #147 側テストで 18s 警告 / 90s fail-closed を検証）
        let mut job_stop_btn = make_job(10, 10, 5);
        let meta_stop_btn = BridgeMessagesMeta {
            is_generating: Some(true),
            stop_button_diag: None,
            ..meta_ok_tail.clone()
        };
        assert_eq!(
            evaluate_reply_completion_at(&mut job_stop_btn, &meta_stop_btn, "idle", 25),
            CompletionEval::Waiting
        );
        assert!(job_stop_btn.observed_generating);
        assert_eq!(
            evaluate_reply_completion_at(&mut job_stop_btn, &meta_stop_btn, "idle", 75),
            CompletionEval::Waiting
        );
        // Issue #146: 初回 working 検知秒は最初に検知した値で固定され、以降の再評価で上書きされないこと
        assert_eq!(job_stop_btn.first_working_elapsed_secs, Some(25));
        assert_eq!(format_job_working_metrics(Some(25), 75), ("25".to_string(), "50".to_string()));
        assert_eq!(format_job_working_metrics(None, 12), ("none".to_string(), "none".to_string()));
    }

    #[test]
    fn test_issue147_should_log_idle_gen_suspect() {
        assert!(!should_log_idle_gen_suspect(false, "idle", false, 45));
        assert!(!should_log_idle_gen_suspect(false, "working", true, 45));
        assert!(!should_log_idle_gen_suspect(false, "idle", true, 34));
        assert!(should_log_idle_gen_suspect(false, "idle", true, 35));
        assert!(!should_log_idle_gen_suspect(true, "idle", true, 60));
    }

    #[test]
    fn test_issue147_sending_idle_with_stop_button_warns_and_fails_safely() {
        let meta_sending_stop = BridgeMessagesMeta {
            total_count: 3,
            assistant_count: 1,
            user_count: 2,
            last_user_index: 2,
            last_assistant_index: 1,
            latest_assistant: Some(BridgeMessageItem {
                role: "assistant".to_string(),
                text: "前の返信".to_string(),
                options: vec![],
            }),
            messages: vec![],
            delivery_status: Some("sending".to_string()),
            delivery_detail: Some("送信中".to_string()),
            is_generating: Some(true),
            stop_button_diag: Some("label=停止|rect=32x32".to_string()),
        };

        let mut job = make_job(2, 1, 1);
        // 0秒時点で sending + idle + 停止ボタン 開始
        assert_eq!(
            evaluate_reply_completion_at(&mut job, &meta_sending_stop, "idle", 0),
            CompletionEval::Waiting
        );
        // 連続 18秒: 停止ボタンがあっても delivery=sending + idle なら早期警告
        assert_eq!(
            evaluate_reply_completion_at(&mut job, &meta_sending_stop, "idle", 18),
            CompletionEval::EarlyStallWarning {
                elapsed_secs: 18,
                delivery_status: "sending".to_string(),
                detail: Some("送信中".to_string()),
            }
        );
        // 連続 54秒: 13:45:22 のようなウェイクアップ自然回復を許容するためまだ Waiting
        assert_eq!(
            evaluate_reply_completion_at(&mut job, &meta_sending_stop, "idle", 54),
            CompletionEval::Waiting
        );
        // 連続 90秒: 自動再送せず SendStalledIdle で fail-closed 終了
        assert_eq!(
            evaluate_reply_completion_at(&mut job, &meta_sending_stop, "idle", 90),
            CompletionEval::SendStalledIdle {
                elapsed_secs: 90,
                delivery_status: "sending".to_string(),
                detail: Some("送信中".to_string()),
            }
        );
        // 境界テスト: 85秒まで working で長考し、86秒から sending + idle になった場合、90秒時点（連続4秒）では切らないこと
        let mut job_long_think = make_job(2, 1, 1);
        assert_eq!(
            evaluate_reply_completion_at(&mut job_long_think, &meta_sending_stop, "working", 85),
            CompletionEval::Waiting
        );
        assert_eq!(
            evaluate_reply_completion_at(&mut job_long_think, &meta_sending_stop, "idle", 86),
            CompletionEval::Waiting
        );
        assert_eq!(
            evaluate_reply_completion_at(&mut job_long_think, &meta_sending_stop, "idle", 90),
            CompletionEval::Waiting
        );
        // 86 + 90 = 176秒（連続 90秒）で初めて fail-closed
        assert_eq!(
            evaluate_reply_completion_at(&mut job_long_think, &meta_sending_stop, "idle", 176),
            CompletionEval::SendStalledIdle {
                elapsed_secs: 176,
                delivery_status: "sending".to_string(),
                detail: Some("送信中".to_string()),
            }
        );
        // アバター自身が working 中、または delivery=ok + is_generating=true の通常生成中は切らない
        assert_eq!(
            evaluate_reply_completion_at(&mut job, &meta_sending_stop, "working", 90),
            CompletionEval::Waiting
        );
        let mut meta_ok_stop = meta_sending_stop.clone();
        meta_ok_stop.delivery_status = Some("ok".to_string());
        meta_ok_stop.delivery_detail = None;
        assert_eq!(
            evaluate_reply_completion_at(&mut job, &meta_ok_stop, "idle", 90),
            CompletionEval::Waiting
        );
    }

    #[test]
    fn test_issue147_expired_pending_job_emits_log_once_on_sweep() {
        let mut store = JobStore::default();
        let mut job = make_job(2, 1, 1);
        job.sent_at = Instant::now() - Duration::from_secs(JOB_MAX_AGE_SECS + 5);
        job.last_observed_state = "idle".to_string();
        job.last_observed_delivery = "sending".to_string();
        store.insert(job);

        let (active1, expired1) = store.active_pending_job_id_with_expired();
        assert!(active1.is_none());
        assert_eq!(expired1.len(), 1);
        assert_eq!(expired1[0].last_state, "idle");
        assert_eq!(expired1[0].last_delivery, "sending");

        // 2回目は既に Failed & terminal_logged=true のため重複出力されない
        let (active2, expired2) = store.active_pending_job_id_with_expired();
        assert!(active2.is_none());
        assert!(expired2.is_empty());
    }

    #[test]
    fn test_issue149_internal_stage_wake_endpoint_security_and_ai_hidden() {
        let tok = "stage-secret-tok";
        let h_ok = base_headers("127.0.0.1:18765", Some(tok), None);
        assert!(validate_http_request("POST", STAGE_WAKE_INTERNAL_PATH, &h_ok, 18765, tok).is_ok());

        // GET / DELETE は 405
        assert_eq!(
            validate_http_request("GET", STAGE_WAKE_INTERNAL_PATH, &h_ok, 18765, tok)
                .unwrap_err()
                .status_code,
            405
        );
        assert_eq!(
            validate_http_request("DELETE", STAGE_WAKE_INTERNAL_PATH, &h_ok, 18765, tok)
                .unwrap_err()
                .status_code,
            405
        );

        // Origin 付きは 403、トークン不正は 401
        let h_origin = base_headers("127.0.0.1:18765", Some(tok), Some("http://127.0.0.1:18765"));
        assert_eq!(
            validate_http_request("POST", STAGE_WAKE_INTERNAL_PATH, &h_origin, 18765, tok)
                .unwrap_err()
                .status_code,
            403
        );
        let h_bad = base_headers("127.0.0.1:18765", Some("wrong"), None);
        assert_eq!(
            validate_http_request("POST", STAGE_WAKE_INTERNAL_PATH, &h_bad, 18765, tok)
                .unwrap_err()
                .status_code,
            401
        );

        // AI 向け tools/list には wake_session を公開しないこと（自動フォーカス奪取の裏口を塞ぐ）
        let tools_res = handle_tools_list_for(json!(1), true);
        let tools_str = tools_res.to_string();
        assert!(!tools_str.contains("wake_session"));
    }

    #[test]
    fn test_issue149_classify_reply_wait_state() {
        assert_eq!(classify_reply_wait_state(false), "pending");
        assert_eq!(classify_reply_wait_state(true), "stalled_suspect");
        let err = format_send_stalled_idle_error("Muse", 90, "sending", Some("送信中"));
        assert!(err.contains("wait_state=unknown"));
    }

    #[test]
    fn stage_wake_requires_current_job_and_lease() {
        let mut store = JobStore::default();
        let mut job = make_job(10, 10, 5);
        job.stage_lease_id = Some("current-lease".to_string());
        let job_id = job.job_id.clone();
        store.insert(job);
        assert!(!store.can_wake_stage_job(&job_id, "current-lease"));

        store.jobs.get_mut(&job_id).unwrap().stalled_now = true;
        assert!(store.can_wake_stage_job(&job_id, "current-lease"));
        assert!(!store.can_wake_stage_job(&job_id, "old-lease"));

        let job = store.jobs.get_mut(&job_id).unwrap();
        job.status = JobStatus::Failed;
        job.unknown_since = Some(Instant::now());
        assert!(store.can_wake_stage_job(&job_id, "current-lease"));
        let sent_at = store.jobs[&job_id].sent_at;
        store.jobs.get_mut(&job_id).unwrap().sent_at -= Duration::from_secs(JOB_MAX_AGE_SECS);
        assert!(!store.can_wake_stage_job(&job_id, "current-lease"));
        store.jobs.get_mut(&job_id).unwrap().sent_at = sent_at;
        let mut next = make_job(10, 10, 5);
        next.job_id = "next-job".to_string();
        store.insert(next);
        assert!(!store.can_wake_stage_job(&job_id, "current-lease"));
    }

    #[test]
    fn stage_wake_request_requires_explicit_target() {
        assert!(serde_json::from_str::<StageWakeRequest>("{}").is_err());
        assert!(serde_json::from_str::<StageWakeRequest>("{").is_err());
        let request = serde_json::from_value::<StageWakeRequest>(json!({
            "job_id": "job", "provider": "muse", "participant_id": "muse_stage_bridge", "lease_id": "lease"
        })).unwrap();
        assert_eq!(request.job_id, "job");
        assert_eq!(request.participant_id, crate::stage_bridge::stage_participant_id("muse"));
    }

    #[test]
    fn test_issue153_cdp_focus_emulation_policy_and_params() {
        assert_eq!(cdp_focus_emulation_params_json(true), r#"{"enabled":true}"#);
        assert_eq!(cdp_focus_emulation_params_json(false), r#"{"enabled":false}"#);

        // Muse かつ ChallengeGate 未発火時のみ有効化
        assert!(should_enable_cdp_focus_emulation("muse", false));
        // ChallengeGate 発火中は無効
        assert!(!should_enable_cdp_focus_emulation("muse", true));
        // 他プロバイダでは無効
        assert!(!should_enable_cdp_focus_emulation("gemini", false));
        assert!(!should_enable_cdp_focus_emulation("gemini", true));
    }

    #[test]
    fn test_issue153_cdp_focus_refcount_transitions() {
        let counter = CdpFocusRefCounter::new();
        assert_eq!(counter.count(), 0);
        // 0 -> 1 で有効化トリガ
        assert!(counter.acquire_should_enable());
        assert_eq!(counter.count(), 1);
        // 1 -> 2 は重複有効化しない
        assert!(!counter.acquire_should_enable());
        assert_eq!(counter.count(), 2);
        // 2 -> 1 はまだ無効化しない
        assert!(!counter.release_should_disable());
        assert_eq!(counter.count(), 1);
        // 1 -> 0 で無効化トリガ
        assert!(counter.release_should_disable());
        assert_eq!(counter.count(), 0);
        // 二重解放してもアンダーフローせず false
        assert!(!counter.release_should_disable());
        assert_eq!(counter.count(), 0);
    }

    #[test]
    fn test_issue153_mcp_send_scopes_cdp_focus_guard_to_send_and_observer() {
        let src = include_str!("mcp_server.rs");
        let send_fn_start = src
            .find("async fn handle_send_message_tool(")
            .expect("handle_send_message_tool must exist");
        let send_fn_end = src[send_fn_start..]
            .find("fn resolve_job_id_in_store_for_spec(")
            .map(|rel| send_fn_start + rel)
            .expect("resolve_job_id_in_store_for_spec must follow handle_send_message_tool");
        let send_fn = &src[send_fn_start..send_fn_end];
        let acquire_pos = send_fn
            .find("CdpFocusEmulationGuard::acquire(")
            .expect("CdpFocusEmulationGuard::acquire must be called in handle_send_message_tool");
        let bridge_send_pos = send_fn
            .find("send_message_via_bridge_with_diag(")
            .expect("send_message_via_bridge_with_diag must be called");
        let send_fail_release_pos = send_fn
            .find("cdp_focus_guard.release(\"send_failed\")")
            .expect("cdp_focus_guard must be released on send_failed");
        let observer_release_pos = send_fn
            .find("cdp_focus_guard.release(\"observer_done\")")
            .expect("cdp_focus_guard must be released on observer_done");
        assert!(acquire_pos < bridge_send_pos);
        assert!(bridge_send_pos < send_fail_release_pos);
        assert!(send_fail_release_pos < observer_release_pos);
        assert!(src.contains("impl Drop for CdpFocusEmulationGuard"));
    }
}
