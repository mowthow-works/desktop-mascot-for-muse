//! `speech_host` — Desktop Mascot 共有音声ホスト（`--speech-host`）およびローカル IPC クライアント
//!
//! - 単一バイナリ内の `--speech-host` モードとして Tauri/WebView2 を初期化せずに起動する。
//! - Muse / Gemini の2体で 1 つの `speech.cpp worker` を共有し、4GB VRAM 環境での OOM を防ぐ。
//! - 127.0.0.1 エフェメラルポート＋32バイト Bearer トークン＋`X-Mascot-IPC-Version` 検証の
//!   低レイテンシ直接ローカル IPC を提供する（将来の外部向け MCP ファサードは別層で被せる設計）。

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use crate::ipc_sync;
use crate::speech_core::{
    append_voice_design_trace, check_ipc_protocol_compatibility, enumerate_speech_devices,
    estimate_wav_median_f0_hz, evaluate_speech_vram_warning, is_local_tts_bridge_running,
    is_vulkan_loader_available, list_shared_voices_in_dir, query_live_gpu_vram_mib,
    query_speech_binary_version, required_vram_mib_for_model, resolve_speech_exe_path,
    select_best_speech_device, shared_speech_data_root, shared_voices_dir,
    speech_host_info_file_path, validate_and_normalize_speech_model, wav_duration_sec,
    AddVoiceRequest, CancelRequest, PcmChunkCoalescer, PlaybackAcquireRequest, PlaybackLeaseGrant,
    PlaybackLeaseRenew, PlaybackLeaseWatchResult, PlaybackReleaseRequest, PlaybackRenewRequest,
    PlaybackTurnManager, PrioritySynthQueue, ReconfigureRequest, SpeakRequest, SpeechDevice,
    SpeechHostStatus, SpeechStreamEvent, SpeechWorkerProcess, SynthSlotAcquireOutcome, TtsPriority,
    VoiceDesignTakeRequest, DEFAULT_PLAYBACK_WATCH_TIMEOUT_SEC, DEFAULT_PREEMPT_GRACE_SEC,
    DEFAULT_SPEECH_MODEL, DEFAULT_SYNTH_QUEUE_MAX_SIZE, IPC_PROTOCOL_VERSION,
    VOICE_DESIGN_SPEECH_MODEL, WORKER_BACKOFF_DELAYS_MS, WORKER_MAX_CONSECUTIVE_FAILURES,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

const HOST_STARTUP_GRACE_SEC: u64 = 15;
const HOST_IDLE_SHUTDOWN_GRACE_SEC: u64 = 10;
const HOST_WATCHDOG_POLL_MS: u64 = 2000;
const CLIENT_CONNECT_TIMEOUT_MS: u64 = 2000;
const CLIENT_SYNTH_TIMEOUT_SEC: u64 = 180;
const CLIENT_PLAYBACK_TIMEOUT_SEC: u64 = 180;
const MAX_HTTP_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SpeechHostInfo {
    pub pid: u32,
    pub port: u16,
    pub token: String,
    pub ipc_protocol_version: u32,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub device: Option<String>,
}

// ==========================================
// 共有音声調停サービス本体（トランスポート非依存・将来 MCP 接点）
// ==========================================

#[derive(Debug)]
pub enum SynthesizeOutcome {
    AudioWav(Vec<u8>),
    Skipped,
    QueueFull,
    Error(String),
}

pub enum VoiceDesignTakeOutcome {
    AudioWav { wav: Vec<u8>, model_name: String },
    Skipped,
    QueueFull,
    Error(String),
}

struct HostRuntimeState {
    /// 通常の読み上げに使うモデル（`irodori-tts-v5-mf:q8_0` / `f16`）。Voice Design 一時切替では書き換えない。
    primary_model: String,
    /// 現在ワーカーにロード中（またはロード予定）のモデル。
    model: String,
    /// 声質設計（`irodori-tts-v5:q8_0`）へ一時切替中か。
    voice_design_active: bool,
    preferred_device: Option<String>,
    selected_device: Option<String>,
    available_devices: Vec<SpeechDevice>,
    speech_exe: Option<PathBuf>,
    speech_version: Option<String>,
    worker_state: String,
    consecutive_failures: u32,
    last_error: Option<String>,
    loaded_voices: Vec<String>,
    vram_free_mib: Option<u64>,
    vram_total_mib: Option<u64>,
    local_tts_bridge_running: bool,
    vram_warning: Option<String>,
}

pub struct SpeechCoordinator {
    synth_queue: Arc<PrioritySynthQueue>,
    playback_turns: Arc<PlaybackTurnManager>,
    worker: Mutex<Option<SpeechWorkerProcess>>,
    active_stdin: Arc<Mutex<Option<Arc<Mutex<ChildStdin>>>>>,
    active_worker_pid: Mutex<Option<u32>>,
    host_shutdown_flag: Arc<AtomicBool>,
    vulkan_disable_f16: AtomicBool,
    vulkan_fp32_persisted: AtomicBool,
    state: Mutex<HostRuntimeState>,
}

impl SpeechCoordinator {
    pub fn new(initial_model: Option<&str>, preferred_device: Option<&str>) -> Arc<Self> {
        let model = validate_and_normalize_speech_model(initial_model)
            .unwrap_or_else(|_| DEFAULT_SPEECH_MODEL.to_string());
        let pref_dev = preferred_device
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let synth_queue = Arc::new(PrioritySynthQueue::new(DEFAULT_SYNTH_QUEUE_MAX_SIZE));
        let playback_turns = Arc::new(PlaybackTurnManager::new(DEFAULT_PREEMPT_GRACE_SEC));
        let active_stdin: Arc<Mutex<Option<Arc<Mutex<ChildStdin>>>>> = Arc::new(Mutex::new(None));

        // Reply 割込みや外部キャンセル時に speech worker へ JSON Lines `cancel` を即時送信する
        let stdin_for_hook = active_stdin.clone();
        synth_queue.set_active_cancel_hook(Arc::new(move |req_id: &str| {
            if let Ok(guard) = stdin_for_hook.lock() {
                if let Some(ref stdin_arc) = *guard {
                    let cancel_msg = serde_json::json!({
                        "type": "cancel",
                        "id": req_id,
                    });
                    let _ = SpeechWorkerProcess::send_json_line(stdin_arc, &cancel_msg);
                }
            }
        }));

        let coord = Arc::new(Self {
            synth_queue,
            playback_turns,
            worker: Mutex::new(None),
            active_stdin,
            active_worker_pid: Mutex::new(None),
            host_shutdown_flag: Arc::new(AtomicBool::new(false)),
            vulkan_disable_f16: AtomicBool::new(false),
            vulkan_fp32_persisted: AtomicBool::new(false),
            state: Mutex::new(HostRuntimeState {
                primary_model: model.clone(),
                model,
                voice_design_active: false,
                preferred_device: pref_dev,
                selected_device: None,
                available_devices: Vec::new(),
                speech_exe: None,
                speech_version: None,
                worker_state: "stopped".to_string(),
                consecutive_failures: 0,
                last_error: None,
                loaded_voices: Vec::new(),
                vram_free_mib: None,
                vram_total_mib: None,
                local_tts_bridge_running: false,
                vram_warning: None,
            }),
        });

        coord.refresh_environment_locked_safe();
        coord
    }

    fn refresh_environment_locked_safe(&self) {
        let exe = resolve_speech_exe_path();
        let (version, devices, err) = if let Some(ref exe_path) = exe {
            let ver = query_speech_binary_version(exe_path);
            if !is_vulkan_loader_available() {
                (
                    ver,
                    Vec::new(),
                    Some(
                        "Vulkan ランタイム（vulkan-1.dll）が検出できません。GPU ドライバを更新するか、外部ブリッジ（LocalTTSBridge：VOICEVOX 等）へ切り替えてください。"
                            .to_string(),
                    ),
                )
            } else {
                match enumerate_speech_devices(exe_path) {
                    Ok(devs) => (ver, devs, None),
                    Err(e) => (ver, Vec::new(), Some(e)),
                }
            }
        } else {
            (
                None,
                Vec::new(),
                Some("speech.cpp バイナリが未導入です（設定画面からセットアップしてください）".to_string()),
            )
        };

        let (pref_device, cur_model, worker_ready) = self
            .state
            .lock()
            .map(|st| {
                (
                    st.preferred_device.clone(),
                    st.model.clone(),
                    st.worker_state == "ready",
                )
            })
            .unwrap_or_else(|_| (None, DEFAULT_SPEECH_MODEL.to_string(), false));
        let selected_dev = select_best_speech_device(&devices, pref_device.as_deref());
        let (vram_free_mib, vram_total_mib) = query_live_gpu_vram_mib(selected_dev.as_ref());
        let bridge_running = is_local_tts_bridge_running();
        let loaded_model = if worker_ready {
            Some(cur_model.as_str())
        } else {
            None
        };
        let vram_warning = evaluate_speech_vram_warning(
            &cur_model,
            vram_free_mib,
            vram_total_mib,
            bridge_running,
            loaded_model,
        );

        if let Ok(mut st) = self.state.lock() {
            let selected = selected_dev.map(|d| d.name);
            st.speech_exe = exe;
            st.speech_version = version;
            st.available_devices = devices;
            st.selected_device = selected;
            st.vram_free_mib = vram_free_mib;
            st.vram_total_mib = vram_total_mib;
            st.local_tts_bridge_running = bridge_running;
            st.vram_warning = vram_warning;
            if let Some(e) = err {
                st.last_error = Some(e);
            }
        }
    }

    fn set_active_stdin(&self, stdin: Option<Arc<Mutex<ChildStdin>>>) {
        if let Ok(mut g) = self.active_stdin.lock() {
            *g = stdin;
        }
    }

    fn set_active_worker_pid(&self, pid: Option<u32>) {
        if let Ok(mut g) = self.active_worker_pid.lock() {
            *g = pid;
        }
    }

    pub fn signal_shutdown(&self) {
        self.host_shutdown_flag.store(true, Ordering::Release);
        let _ = self.synth_queue.cancel_all();
        self.playback_turns.notify_shutdown();
    }

    fn ensure_worker_ready_for_model(
        &self,
        worker_guard: &mut Option<SpeechWorkerProcess>,
        target_model: &str,
        voice_design: bool,
    ) -> Result<(), String> {
        let model_matches = self
            .state
            .lock()
            .map(|st| st.model == target_model)
            .unwrap_or(false);

        if let Some(ref mut w) = *worker_guard {
            let worker_model_matches = w.loaded_model_id == target_model;
            if w.is_alive() && model_matches && worker_model_matches {
                if let Ok(mut st) = self.state.lock() {
                    st.voice_design_active = voice_design;
                }
                return Ok(());
            }
            // モデル切替（MF ⇄ v5 通常版）または予期せぬ終了時は既存ワーカーを終了して VRAM を確実に解放
            w.shutdown();
            *worker_guard = None;
            self.set_active_stdin(None);
            self.set_active_worker_pid(None);
            if let Ok(mut st) = self.state.lock() {
                st.worker_state = "stopped".to_string();
                st.loaded_voices.clear();
            }
        }

        // 環境を再確認（未導入だった speech.exe が後からセットアップされたケースにも対応）
        self.refresh_environment_locked_safe();

        let (exe, device, failures) = {
            let mut st = self.state.lock().unwrap();
            if st.consecutive_failures >= WORKER_MAX_CONSECUTIVE_FAILURES {
                let reason = st
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "speech worker の連続起動失敗上限に達しました".to_string());
                return Err(format!(
                    "{}（自動再起動を停止し無音フォールバック中です。設定画面から再設定できます）",
                    reason
                ));
            }
            let Some(exe) = st.speech_exe.clone() else {
                st.worker_state = "error".to_string();
                let msg = "speech.cpp バイナリが見つかりません。設定画面の「speech.cpp をセットアップ」から導入してください。".to_string();
                st.last_error = Some(msg.clone());
                return Err(msg);
            };
            st.model = target_model.to_string();
            st.voice_design_active = voice_design;
            st.worker_state = "starting".to_string();
            (exe, st.selected_device.clone(), st.consecutive_failures)
        };

        if failures > 0 {
            let idx = ((failures - 1) as usize).min(WORKER_BACKOFF_DELAYS_MS.len() - 1);
            std::thread::sleep(Duration::from_millis(WORKER_BACKOFF_DELAYS_MS[idx]));
        }

        // 声質設計モードは `voice="none"` のみ使用するため初期参照音声のロードを省略して高速化する
        let initial_voices = if voice_design {
            Vec::new()
        } else {
            list_shared_voices_in_dir(&shared_voices_dir())
        };
        let mut disable_vk_f16 = self.vulkan_disable_f16.load(Ordering::Acquire);
        if !disable_vk_f16 {
            if let Some(dev) = device.as_deref().filter(|d| crate::speech_core::is_vulkan_device_name(d)) {
                let ver_hint = self
                    .state
                    .lock()
                    .ok()
                    .and_then(|st| st.speech_version.clone())
                    .or_else(|| crate::speech_core::query_speech_binary_version(&exe))
                    .unwrap_or_default();
                if !ver_hint.is_empty() {
                    let store = crate::speech_core::load_vulkan_fp32_overrides_from(
                        &crate::speech_core::vulkan_fp32_overrides_path(),
                    );
                    if crate::speech_core::has_vulkan_fp32_override(
                        &store,
                        dev,
                        target_model,
                        &ver_hint,
                    ) {
                        disable_vk_f16 = true;
                        self.vulkan_disable_f16.store(true, Ordering::Release);
                        self.vulkan_fp32_persisted.store(true, Ordering::Release);
                        eprintln!(
                            "[speech_host] [vulkan_fp32_override_applied] device={}, model={}, speech_version={}",
                            dev,
                            target_model,
                            crate::speech_core::normalize_speech_version_token(&ver_hint)
                        );
                    }
                }
            }
        }
        match SpeechWorkerProcess::spawn_with_options(
            &exe,
            target_model,
            device.as_deref(),
            &initial_voices,
            disable_vk_f16,
        ) {
            Ok(w) => {
                let stdin_h = w.stdin_handle();
                let worker_pid = w.pid();
                let mut voice_names: Vec<String> = w.loaded_voices.keys().cloned().collect();
                voice_names.sort();
                let ver = w.speech_version.clone();
                let ready_name = w.ready_model_name.clone();
                self.set_active_stdin(Some(stdin_h));
                self.set_active_worker_pid(Some(worker_pid));
                *worker_guard = Some(w);

                if voice_design {
                    append_voice_design_trace(
                        "host_worker_ready",
                        &format!(
                            "target_model={}, ready_model_name={}, pid={}, device={:?}",
                            target_model, ready_name, worker_pid, device
                        ),
                    );
                }

                let mut st = self.state.lock().unwrap();
                st.worker_state = "ready".to_string();
                st.consecutive_failures = 0;
                st.last_error = None;
                st.loaded_voices = voice_names;
                if ver.is_some() {
                    st.speech_version = ver;
                }
                Ok(())
            }
            Err(err) => {
                self.set_active_stdin(None);
                let mut st = self.state.lock().unwrap();
                st.consecutive_failures = st.consecutive_failures.saturating_add(1);
                st.worker_state = "error".to_string();
                st.last_error = Some(err.clone());
                if voice_design {
                    // 声質設計起動失敗時は通常モデル指定へ戻しておく（次回発話で MF 復帰）
                    st.model = st.primary_model.clone();
                    st.voice_design_active = false;
                }
                Err(err)
            }
        }
    }

    /// Issue #154: Vulkan デバイスで `out_of_range`（FP16 オーバーフロー）が起きた場合、
    /// `GGML_VK_DISABLE_F16=1` を有効にしてワーカーを停止・再起動可能にする（セッション中維持）。
    fn activate_vulkan_f16_fallback_if_applicable(
        &self,
        device_label: &str,
        model_label: &str,
        worker_guard: &mut Option<SpeechWorkerProcess>,
    ) -> bool {
        if !crate::speech_core::is_vulkan_device_name(device_label) {
            return false;
        }
        if self.vulkan_disable_f16.swap(true, Ordering::AcqRel) {
            return false;
        }
        if let Some(mut old) = worker_guard.take() {
            old.shutdown();
        }
        self.set_active_stdin(None);
        self.set_active_worker_pid(None);
        if let Ok(mut st) = self.state.lock() {
            st.worker_state = "starting".to_string();
            st.loaded_voices.clear();
        }
        eprintln!(
            "[speech_host] [vulkan_f16_fallback_enabled] device={}, model={}",
            device_label, model_label
        );
        true
    }

    /// Issue #155: FP32 自動切替後の合成が成功したら `(device, model, speech_version)` を永続記憶する（1プロセス1回）。
    fn persist_vulkan_fp32_override_if_needed(&self, active_model: Option<&str>) {
        if !self.vulkan_disable_f16.load(Ordering::Acquire) {
            return;
        }
        if self.vulkan_fp32_persisted.swap(true, Ordering::AcqRel) {
            return;
        }
        let (dev_opt, model_str, ver_opt) = if let Ok(st) = self.state.lock() {
            (
                st.selected_device.clone(),
                active_model
                    .map(|m| m.to_string())
                    .unwrap_or_else(|| st.model.clone()),
                st.speech_version.clone(),
            )
        } else {
            return;
        };
        let (Some(dev), Some(ver)) = (dev_opt, ver_opt) else {
            self.vulkan_fp32_persisted.store(false, Ordering::Release);
            return;
        };
        let path = crate::speech_core::vulkan_fp32_overrides_path();
        let mut store = crate::speech_core::load_vulkan_fp32_overrides_from(&path);
        if crate::speech_core::record_vulkan_fp32_override(&mut store, &dev, &model_str, &ver) {
            match crate::speech_core::save_vulkan_fp32_overrides_to(&path, &store) {
                Ok(()) => {
                    eprintln!(
                        "[speech_host] [vulkan_fp32_override_persisted] device={}, model={}, speech_version={}",
                        dev,
                        model_str,
                        crate::speech_core::normalize_speech_version_token(&ver)
                    );
                }
                Err(err) => {
                    eprintln!("[speech_host] [vulkan_fp32_override_persist_error] {}", err);
                }
            }
        }
    }

    fn ensure_primary_worker_ready(
        &self,
        worker_guard: &mut Option<SpeechWorkerProcess>,
    ) -> Result<(), String> {
        let primary = self
            .state
            .lock()
            .map(|st| st.primary_model.clone())
            .unwrap_or_else(|_| DEFAULT_SPEECH_MODEL.to_string());
        self.ensure_worker_ready_for_model(worker_guard, &primary, false)
    }

    /// 要求された参照音声を worker へ確実にロードし、合成に使う voice ID を返す（失敗時は `none`）。
    /// `voice_path` があればそのファイルを `requested_voice` の名前で登録し、無ければ共有フォルダから名前検索する。
    fn ensure_voice_loaded(
        &self,
        w: &mut SpeechWorkerProcess,
        requested_voice: &str,
        voice_path: Option<&str>,
    ) -> String {
        if requested_voice.eq_ignore_ascii_case("none") {
            return "none".to_string();
        }
        if w.loaded_voices.contains_key(requested_voice) {
            return requested_voice.to_string();
        }
        let explicit = voice_path
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_file());
        let (voice_id, path) = if let Some(p) = explicit {
            (requested_voice.to_string(), p)
        } else {
            let candidates = list_shared_voices_in_dir(&shared_voices_dir());
            match candidates
                .into_iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(requested_voice))
            {
                Some((n, p)) => (n, p),
                None => return "none".to_string(),
            }
        };
        if w.add_voice(&voice_id, &path).is_err() {
            return "none".to_string();
        }
        if let Ok(mut st) = self.state.lock() {
            if !st.loaded_voices.contains(&voice_id) {
                st.loaded_voices.push(voice_id.clone());
                st.loaded_voices.sort();
            }
        }
        voice_id
    }

    pub fn synthesize(&self, req: SpeakRequest) -> SynthesizeOutcome {
        let text = req.text.trim();
        if text.is_empty() {
            return SynthesizeOutcome::Skipped;
        }
        // 声質設計セッション中（複数テイク生成の合間を含む）は裏の独り言で MF へ戻さない
        if req.priority == TtsPriority::Monologue
            && self
                .state
                .lock()
                .map(|st| st.voice_design_active)
                .unwrap_or(false)
        {
            return SynthesizeOutcome::Skipped;
        }
        let req_id = req
            .request_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("req-{}", Uuid::new_v4().simple()));
        let client_id = if req.client_id.trim().is_empty() {
            "default".to_string()
        } else {
            req.client_id.trim().to_string()
        };

        let (outcome, cancel_flag) =
            self.synth_queue
                .acquire_slot(&req_id, &client_id, req.priority, req.max_wait_sec);

        match outcome {
            SynthSlotAcquireOutcome::Acquired => {}
            SynthSlotAcquireOutcome::Expired | SynthSlotAcquireOutcome::Cancelled => {
                return SynthesizeOutcome::Skipped;
            }
            SynthSlotAcquireOutcome::QueueFull => {
                return SynthesizeOutcome::QueueFull;
            }
        }

        // スロット解放を確実に保証するドロップガード
        struct SlotReleaseGuard<'a> {
            queue: &'a PrioritySynthQueue,
            req_id: String,
        }
        impl Drop for SlotReleaseGuard<'_> {
            fn drop(&mut self) {
                self.queue.release_slot(&self.req_id);
            }
        }
        let _release_guard = SlotReleaseGuard {
            queue: &self.synth_queue,
            req_id: req_id.clone(),
        };

        let requested_voice = req
            .voice
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("none");

        // ワーカー異常終了時または out_of_range 時は最大 1 回だけ安全設定でリトライする（Issue #154）
        let mut effective_instructions = req.instructions.as_deref();
        let mut effective_seed = req.seed;
        let mut out_of_range_retried = false;
        let mut worker_restart_retried = false;

        loop {
            if cancel_flag.load(Ordering::Acquire) {
                return SynthesizeOutcome::Skipped;
            }

            let mut worker_guard = self.worker.lock().unwrap();
            if let Err(e) = self.ensure_primary_worker_ready(&mut worker_guard) {
                return SynthesizeOutcome::Error(e);
            }

            let Some(ref mut w) = *worker_guard else {
                return SynthesizeOutcome::Error("speech worker が初期化されていません".to_string());
            };

            // 要求された参照音声が未ロードなら遅延ロード（voice_path 優先、無ければ共有フォルダを検索）
            let effective_voice =
                self.ensure_voice_loaded(w, requested_voice, req.voice_path.as_deref());

            match w.synthesize_wav(
                &req_id,
                text,
                &effective_voice,
                effective_instructions,
                req.voice_caption.as_deref(),
                None,
                effective_seed,
                &cancel_flag,
                Some(&self.host_shutdown_flag),
            ) {
                Ok(Some(wav)) => {
                    self.persist_vulkan_fp32_override_if_needed(None);
                    return SynthesizeOutcome::AudioWav(wav);
                }
                Ok(None) => {
                    // キャンセル猶予超過等でワーカーが強制終了されていた場合は次回クリーン再起動できるよう片付ける
                    if !w.is_alive() {
                        w.shutdown();
                        *worker_guard = None;
                        self.set_active_stdin(None);
                        self.set_active_worker_pid(None);
                        if let Ok(mut st) = self.state.lock() {
                            st.worker_state = "stopped".to_string();
                            st.loaded_voices.clear();
                        }
                    }
                    return SynthesizeOutcome::Skipped;
                }
                Err(e) => {
                    let worker_dead = !w.is_alive();
                    if worker_dead {
                        w.shutdown();
                        *worker_guard = None;
                        self.set_active_stdin(None);
                        self.set_active_worker_pid(None);
                        if let Ok(mut st) = self.state.lock() {
                            st.consecutive_failures = st.consecutive_failures.saturating_add(1);
                            st.worker_state = "error".to_string();
                            st.last_error = Some(e.clone());
                        }
                        if !worker_restart_retried && !self.host_shutdown_flag.load(Ordering::Acquire) {
                            worker_restart_retried = true;
                            continue;
                        }
                    } else {
                        let (model_label, device_label) = if let Ok(mut st) = self.state.lock() {
                            st.last_error = Some(e.clone());
                            (
                                st.model.clone(),
                                st.selected_device
                                    .clone()
                                    .unwrap_or_else(|| "unknown".to_string()),
                            )
                        } else {
                            ("unknown".to_string(), "unknown".to_string())
                        };
                        if crate::speech_core::is_synth_out_of_range_error(&e)
                            && !self.host_shutdown_flag.load(Ordering::Acquire)
                        {
                            if self.activate_vulkan_f16_fallback_if_applicable(
                                &device_label,
                                &model_label,
                                &mut worker_guard,
                            ) {
                                continue;
                            }
                            if !out_of_range_retried {
                                eprintln!(
                                    "[speech_host] [out_of_range_retry] {}",
                                    crate::speech_core::format_out_of_range_meta_log(
                                        "wav",
                                        &effective_voice,
                                        effective_instructions.is_some(),
                                        None,
                                        true,
                                        &model_label,
                                        &device_label,
                                    )
                                );
                                out_of_range_retried = true;
                                effective_instructions = None;
                                effective_seed = Some(
                                    crate::speech_core::next_out_of_range_fallback_seed(
                                        effective_seed,
                                    ),
                                );
                                continue;
                            }
                            eprintln!(
                                "[speech_host] [out_of_range_failed] {}",
                                crate::speech_core::format_out_of_range_meta_log(
                                    "wav",
                                    &effective_voice,
                                    effective_instructions.is_some(),
                                    None,
                                    out_of_range_retried,
                                    &model_label,
                                    &device_label,
                                )
                            );
                        }
                    }
                    return SynthesizeOutcome::Error(e);
                }
            }
        }
    }

    /// 1 リクエストを PCM ストリーミング合成し、`SpeechStreamEvent` を逐次コールバックへ配信する。
    /// クライアント切断等でコールバックが `Err(_)` を返した場合は即座に worker へ `cancel` を送って終了する。
    pub fn synthesize_stream<F>(&self, req: SpeakRequest, mut on_event: F)
    where
        F: FnMut(SpeechStreamEvent) -> Result<(), String>,
    {
        let text = req.text.trim();
        if text.is_empty() {
            let _ = on_event(SpeechStreamEvent::Skipped);
            return;
        }
        // 声質設計セッション中は裏の独り言で MF へ切り戻さない
        if req.priority == TtsPriority::Monologue
            && self
                .state
                .lock()
                .map(|st| st.voice_design_active)
                .unwrap_or(false)
        {
            let _ = on_event(SpeechStreamEvent::Skipped);
            return;
        }
        let req_id = req
            .request_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("req-{}", Uuid::new_v4().simple()));
        let client_id = if req.client_id.trim().is_empty() {
            "default".to_string()
        } else {
            req.client_id.trim().to_string()
        };

        let (outcome, cancel_flag) =
            self.synth_queue
                .acquire_slot(&req_id, &client_id, req.priority, req.max_wait_sec);

        match outcome {
            SynthSlotAcquireOutcome::Acquired => {}
            SynthSlotAcquireOutcome::Expired | SynthSlotAcquireOutcome::Cancelled => {
                let _ = on_event(SpeechStreamEvent::Skipped);
                return;
            }
            SynthSlotAcquireOutcome::QueueFull => {
                let _ = on_event(SpeechStreamEvent::Error {
                    message: "synth_queue_full".to_string(),
                });
                return;
            }
        }

        struct SlotReleaseGuard<'a> {
            queue: &'a PrioritySynthQueue,
            req_id: String,
        }
        impl Drop for SlotReleaseGuard<'_> {
            fn drop(&mut self) {
                self.queue.release_slot(&self.req_id);
            }
        }
        let _release_guard = SlotReleaseGuard {
            queue: &self.synth_queue,
            req_id: req_id.clone(),
        };

        let requested_voice = req
            .voice
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("none");

        let mut effective_instructions = req.instructions.as_deref();
        let mut effective_seed = req.seed;
        let mut out_of_range_retried = false;
        let mut worker_restart_retried = false;
        let mut sent_meta = false;

        loop {
            if cancel_flag.load(Ordering::Acquire) {
                let _ = on_event(SpeechStreamEvent::Skipped);
                return;
            }

            let mut worker_guard = self.worker.lock().unwrap();
            if let Err(e) = self.ensure_primary_worker_ready(&mut worker_guard) {
                let _ = on_event(SpeechStreamEvent::Error { message: e });
                return;
            }

            let Some(ref mut w) = *worker_guard else {
                let _ = on_event(SpeechStreamEvent::Error {
                    message: "speech worker が初期化されていません".to_string(),
                });
                return;
            };

            let effective_voice =
                self.ensure_voice_loaded(w, requested_voice, req.voice_path.as_deref());

            let sample_rate = w.sample_rate;
            if !sent_meta {
                if on_event(SpeechStreamEvent::Meta {
                    sample_rate,
                    channels: 1,
                    bits_per_sample: 16,
                })
                .is_err()
                {
                    return;
                }
                sent_meta = true;
            }

            let mut coalescer = PcmChunkCoalescer::new(sample_rate);
            let mut emitted_any_chunk = false;
            let mut sink_failed = false;

            let stream_res = w.synthesize_pcm_stream(
                &req_id,
                text,
                &effective_voice,
                effective_instructions,
                req.voice_caption.as_deref(),
                None,
                effective_seed,
                &cancel_flag,
                Some(&self.host_shutdown_flag),
                |pcm, _| {
                    if let Some((seq, chunk)) = coalescer.push(pcm) {
                        emitted_any_chunk = true;
                        let ev = SpeechStreamEvent::Chunk {
                            seq,
                            pcm: BASE64_STANDARD.encode(&chunk),
                        };
                        if let Err(err) = on_event(ev) {
                            sink_failed = true;
                            return Err(err);
                        }
                    }
                    Ok(())
                },
            );

            match stream_res {
                Ok(Some(total_pcm_bytes)) => {
                    self.persist_vulkan_fp32_override_if_needed(None);
                    if !sink_failed {
                        if let Some((seq, rem)) = coalescer.flush() {
                            let _ = on_event(SpeechStreamEvent::Chunk {
                                seq,
                                pcm: BASE64_STANDARD.encode(&rem),
                            });
                        }
                        let _ = on_event(SpeechStreamEvent::End {
                            stop: "complete".to_string(),
                            total_pcm_bytes,
                        });
                    }
                    return;
                }
                Ok(None) => {
                    if !w.is_alive() {
                        w.shutdown();
                        *worker_guard = None;
                        self.set_active_stdin(None);
                        self.set_active_worker_pid(None);
                        if let Ok(mut st) = self.state.lock() {
                            st.worker_state = "stopped".to_string();
                            st.loaded_voices.clear();
                        }
                    }
                    if !sink_failed {
                        let _ = on_event(SpeechStreamEvent::Skipped);
                    }
                    return;
                }
                Err(e) => {
                    let worker_dead = !w.is_alive();
                    if worker_dead {
                        w.shutdown();
                        *worker_guard = None;
                        self.set_active_stdin(None);
                        self.set_active_worker_pid(None);
                        if let Ok(mut st) = self.state.lock() {
                            st.consecutive_failures = st.consecutive_failures.saturating_add(1);
                            st.worker_state = "error".to_string();
                            st.last_error = Some(e.clone());
                        }
                        if !worker_restart_retried
                            && !emitted_any_chunk
                            && !self.host_shutdown_flag.load(Ordering::Acquire)
                        {
                            worker_restart_retried = true;
                            continue;
                        }
                    } else {
                        let (model_label, device_label) = if let Ok(mut st) = self.state.lock() {
                            st.last_error = Some(e.clone());
                            (
                                st.model.clone(),
                                st.selected_device
                                    .clone()
                                    .unwrap_or_else(|| "unknown".to_string()),
                            )
                        } else {
                            ("unknown".to_string(), "unknown".to_string())
                        };
                        if !emitted_any_chunk
                            && crate::speech_core::is_synth_out_of_range_error(&e)
                            && !self.host_shutdown_flag.load(Ordering::Acquire)
                        {
                            if self.activate_vulkan_f16_fallback_if_applicable(
                                &device_label,
                                &model_label,
                                &mut worker_guard,
                            ) {
                                continue;
                            }
                            if !out_of_range_retried {
                                eprintln!(
                                    "[speech_host] [out_of_range_retry] {}",
                                    crate::speech_core::format_out_of_range_meta_log(
                                        "pcm_stream",
                                        &effective_voice,
                                        effective_instructions.is_some(),
                                        None,
                                        true,
                                        &model_label,
                                        &device_label,
                                    )
                                );
                                out_of_range_retried = true;
                                effective_instructions = None;
                                effective_seed = Some(
                                    crate::speech_core::next_out_of_range_fallback_seed(
                                        effective_seed,
                                    ),
                                );
                                continue;
                            }
                            eprintln!(
                                "[speech_host] [out_of_range_failed] {}",
                                crate::speech_core::format_out_of_range_meta_log(
                                    "pcm_stream",
                                    &effective_voice,
                                    effective_instructions.is_some(),
                                    None,
                                    out_of_range_retried,
                                    &model_label,
                                    &device_label,
                                )
                            );
                        }
                    }
                    if !sink_failed {
                        let _ = on_event(SpeechStreamEvent::Error { message: e });
                    }
                    return;
                }
            }
        }
    }

    /// 声質設計（`irodori-tts-v5:q8_0` へ一時切替して `voice_caption` 付き WAV を 1 テイク生成）。
    /// - VRAM 競合を防ぐため、既存 MF ワーカーをアンロードして 1 モデル分のみで動作する。
    /// - ユーザーが明示開始した生成を勝手に壊さないよう `Notice` 優先で直列化し、通常 `reply` は完了まで待機する。
    /// - ユーザーキャンセル（`/v1/cancel`）には即応する。
    /// - `cfg_scale_voice_caption = 5.0` を明示指定し、`instructions`（既定 5.0）に声質が負けないようにする。
    pub fn synthesize_voice_design_take(&self, req: VoiceDesignTakeRequest) -> VoiceDesignTakeOutcome {
        let text = req.text.trim();
        let voice_caption = req.voice_caption.trim();
        if text.is_empty() || voice_caption.is_empty() {
            return VoiceDesignTakeOutcome::Error(
                "素材文と作りたい声（声質）の両方を入力してください。".to_string(),
            );
        }
        let req_id = req
            .request_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("vd-{}", Uuid::new_v4().simple()));
        let client_id = if req.client_id.trim().is_empty() {
            "voice-creator".to_string()
        } else {
            req.client_id.trim().to_string()
        };

        let (outcome, cancel_flag) = self.synth_queue.acquire_slot(
            &req_id,
            &client_id,
            TtsPriority::Notice,
            req.max_wait_sec.or(Some(120.0)),
        );
        match outcome {
            SynthSlotAcquireOutcome::Acquired => {}
            SynthSlotAcquireOutcome::Expired | SynthSlotAcquireOutcome::Cancelled => {
                return VoiceDesignTakeOutcome::Skipped;
            }
            SynthSlotAcquireOutcome::QueueFull => {
                return VoiceDesignTakeOutcome::QueueFull;
            }
        }

        struct SlotReleaseGuard<'a> {
            queue: &'a PrioritySynthQueue,
            req_id: String,
        }
        impl Drop for SlotReleaseGuard<'_> {
            fn drop(&mut self) {
                self.queue.release_slot(&self.req_id);
            }
        }
        let _release_guard = SlotReleaseGuard {
            queue: &self.synth_queue,
            req_id: req_id.clone(),
        };

        if cancel_flag.load(Ordering::Acquire) {
            return VoiceDesignTakeOutcome::Skipped;
        }

        let started = Instant::now();
        let mut worker_guard = self.worker.lock().unwrap();
        if let Err(e) =
            self.ensure_worker_ready_for_model(&mut worker_guard, VOICE_DESIGN_SPEECH_MODEL, true)
        {
            return VoiceDesignTakeOutcome::Error(e);
        }

        let Some(ref mut w) = *worker_guard else {
            return VoiceDesignTakeOutcome::Error("speech worker が初期化されていません".to_string());
        };

        // 実ワーカーが MF モデルでないことを厳密検証（MF では voice_caption が無視されるため）
        if w.ready_model_name.to_ascii_uppercase().contains("-MF") {
            let bad_name = w.ready_model_name.clone();
            append_voice_design_trace(
                "host_model_guard_rejected",
                &format!("req_id={}, ready_model_name={}", req_id, bad_name),
            );
            return VoiceDesignTakeOutcome::Error(format!(
                "声質設計に非対応のモデル ({}) がロードされていたため生成を中断しました。再試行してください。",
                bad_name
            ));
        }

        let mut vd_cfg_scale = crate::speech_core::SAFE_CFG_SCALE_VOICE_CAPTION_MAX;
        let mut vd_instructions = req.instructions.as_deref();
        let mut vd_seed = req.seed;
        let mut vd_out_of_range_retried = false;

        loop {
            if worker_guard.is_none() {
                if let Err(e) = self.ensure_worker_ready_for_model(
                    &mut worker_guard,
                    VOICE_DESIGN_SPEECH_MODEL,
                    true,
                ) {
                    return VoiceDesignTakeOutcome::Error(e);
                }
            }
            let Some(ref mut w) = *worker_guard else {
                return VoiceDesignTakeOutcome::Error(
                    "声質設計ワーカーが初期化されていません".to_string(),
                );
            };
            let active_model_name = w.ready_model_name.clone();
            let active_model_id = w.loaded_model_id.clone();

            match w.synthesize_wav(
                &req_id,
                text,
                "none",
                vd_instructions,
                Some(voice_caption),
                Some(vd_cfg_scale),
                vd_seed,
                &cancel_flag,
                Some(&self.host_shutdown_flag),
            ) {
                Ok(Some(wav)) => {
                    self.persist_vulkan_fp32_override_if_needed(Some(VOICE_DESIGN_SPEECH_MODEL));
                    let dur = wav_duration_sec(&wav).unwrap_or(0.0);
                    let f0 = estimate_wav_median_f0_hz(&wav);
                    append_voice_design_trace(
                        "host_take_done",
                        &format!(
                            "req_id={}, model_id={}, model_name={}, seed={:?}, cfg_scale={:.2}, retried={}, voice_caption={:?}, instructions={:?}, wav_bytes={}, dur_sec={:.2}, f0_hz={:?}, elapsed_ms={}",
                            req_id,
                            active_model_id,
                            active_model_name,
                            vd_seed,
                            vd_cfg_scale,
                            vd_out_of_range_retried,
                            voice_caption,
                            vd_instructions,
                            wav.len(),
                            dur,
                            f0.map(|v| (v * 10.0).round() / 10.0),
                            started.elapsed().as_millis()
                        ),
                    );
                    return VoiceDesignTakeOutcome::AudioWav {
                        wav,
                        model_name: active_model_name,
                    };
                }
                Ok(None) => {
                    if !w.is_alive() {
                        w.shutdown();
                        *worker_guard = None;
                        self.set_active_stdin(None);
                        self.set_active_worker_pid(None);
                        if let Ok(mut st) = self.state.lock() {
                            st.worker_state = "stopped".to_string();
                            st.loaded_voices.clear();
                        }
                    }
                    return VoiceDesignTakeOutcome::Skipped;
                }
                Err(e) => {
                    let worker_alive = w.is_alive();
                    let device_label = if let Ok(mut st) = self.state.lock() {
                        st.last_error = Some(e.clone());
                        st.selected_device
                            .clone()
                            .unwrap_or_else(|| "unknown".to_string())
                    } else {
                        "unknown".to_string()
                    };
                    if worker_alive
                        && crate::speech_core::is_synth_out_of_range_error(&e)
                        && !self.host_shutdown_flag.load(Ordering::Acquire)
                    {
                        if self.activate_vulkan_f16_fallback_if_applicable(
                            &device_label,
                            &active_model_name,
                            &mut worker_guard,
                        ) {
                            continue;
                        }
                        if !vd_out_of_range_retried {
                            eprintln!(
                                "[speech_host] [out_of_range_retry] {}",
                                crate::speech_core::format_out_of_range_meta_log(
                                    "voice_design",
                                    "none",
                                    vd_instructions.is_some(),
                                    Some(vd_cfg_scale),
                                    true,
                                    &active_model_name,
                                    &device_label,
                                )
                            );
                            vd_out_of_range_retried = true;
                            vd_cfg_scale = crate::speech_core::FALLBACK_CFG_SCALE_VOICE_CAPTION;
                            vd_instructions = None;
                            vd_seed = Some(
                                crate::speech_core::next_out_of_range_fallback_seed(vd_seed),
                            );
                            continue;
                        }
                    }
                    append_voice_design_trace(
                        "host_take_error",
                        &format!("req_id={}, model_name={}, error={}", req_id, active_model_name, e),
                    );
                    if !worker_alive {
                        if let Some(mut dead_w) = worker_guard.take() {
                            dead_w.shutdown();
                        }
                        self.set_active_stdin(None);
                        self.set_active_worker_pid(None);
                        if let Ok(mut st) = self.state.lock() {
                            st.worker_state = "error".to_string();
                            st.last_error = Some(e.clone());
                        }
                    }
                    return VoiceDesignTakeOutcome::Error(e);
                }
            }
        }
    }

    /// 声質設計の一時切替を終了し、通常モデル（`primary_model` = MF）へ復帰できる状態に戻す。
    /// Voice Design ワーカーを停止して VRAM を即時解放し、次回の通常発話で MF が起動する。
    pub fn finish_voice_design(&self) -> SpeechHostStatus {
        let mut worker_guard = self.worker.lock().unwrap();
        let should_unload = {
            let mut st = self.state.lock().unwrap();
            let active = st.voice_design_active || st.model != st.primary_model;
            st.voice_design_active = false;
            st.model = st.primary_model.clone();
            active
        };
        if should_unload {
            if let Some(mut w) = worker_guard.take() {
                w.shutdown();
            }
            self.set_active_stdin(None);
            self.set_active_worker_pid(None);
            if let Ok(mut st) = self.state.lock() {
                st.worker_state = "stopped".to_string();
                st.loaded_voices.clear();
            }
        }
        drop(worker_guard);
        self.refresh_environment_locked_safe();
        self.status()
    }

    pub fn cancel(&self, req: CancelRequest) -> Vec<String> {
        self.synth_queue.cancel(&req)
    }

    pub fn status(&self) -> SpeechHostStatus {
        let (queue_depth, active_synth_client) = self.synth_queue.queue_depth_and_active();
        let active_lease = self.playback_turns.active_info();
        let playback_waiter_count = self.playback_turns.waiter_count();
        let st = self.state.lock().unwrap();
        let vram_required_mib = required_vram_mib_for_model(&st.model);
        SpeechHostStatus {
            ipc_protocol_version: IPC_PROTOCOL_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            worker_state: st.worker_state.clone(),
            speech_version: st.speech_version.clone(),
            model: st.model.clone(),
            selected_device: st.selected_device.clone(),
            available_devices: st.available_devices.clone(),
            queue_depth,
            active_synth_client,
            active_lease,
            playback_waiter_count,
            loaded_voices: st.loaded_voices.clone(),
            last_error: st.last_error.clone(),
            vram_free_mib: st.vram_free_mib,
            vram_total_mib: st.vram_total_mib,
            vram_required_mib,
            local_tts_bridge_running: st.local_tts_bridge_running,
            vram_warning: st.vram_warning.clone(),
            voice_design_active: st.voice_design_active,
        }
    }

    pub fn acquire_playback_turn(&self, req: PlaybackAcquireRequest) -> PlaybackLeaseGrant {
        self.playback_turns.acquire(&req)
    }

    pub fn renew_playback_turn(&self, req: PlaybackRenewRequest) -> PlaybackLeaseRenew {
        self.playback_turns.renew(&req)
    }

    pub fn release_playback_turn(&self, req: PlaybackReleaseRequest) -> bool {
        self.playback_turns.release(&req.lease_id)
    }

    pub fn watch_playback_turn(&self, lease_id: &str, timeout_sec: f64) -> PlaybackLeaseWatchResult {
        let clamped = if timeout_sec.is_finite() {
            timeout_sec.clamp(0.1, 25.0)
        } else {
            DEFAULT_PLAYBACK_WATCH_TIMEOUT_SEC
        };
        self.playback_turns
            .watch(lease_id, Duration::from_secs_f64(clamped))
    }

    pub fn add_voice(&self, req: AddVoiceRequest) -> Result<(), String> {
        let name = req.name.trim();
        let path = PathBuf::from(req.path.trim());
        if name.is_empty() || name.eq_ignore_ascii_case("none") {
            return Err("無効な音声名です".to_string());
        }
        if !path.is_file() {
            return Err(format!("音声ファイルが見つかりません: {}", path.display()));
        }

        let mut worker_guard = self.worker.lock().unwrap();
        if let Some(ref mut w) = *worker_guard {
            if w.is_alive() {
                w.add_voice(name, &path)?;
                if let Ok(mut st) = self.state.lock() {
                    if !st.loaded_voices.contains(&name.to_string()) {
                        st.loaded_voices.push(name.to_string());
                        st.loaded_voices.sort();
                    }
                }
            }
        }
        Ok(())
    }

    pub fn reconfigure(&self, req: ReconfigureRequest) -> Result<SpeechHostStatus, String> {
        let next_model = if let Some(ref m) = req.model {
            Some(validate_and_normalize_speech_model(Some(m))?)
        } else {
            None
        };
        let next_device = req.device.map(|s| s.trim().to_string());

        let mut worker_guard = self.worker.lock().unwrap();
        let need_restart = {
            let mut st = self.state.lock().unwrap();
            let mut changed = false;
            if let Some(m) = next_model {
                if st.primary_model != m || st.model != m {
                    st.primary_model = m.clone();
                    st.model = m;
                    st.voice_design_active = false;
                    changed = true;
                }
            }
            if let Some(d) = next_device {
                let normalized_dev = if d.is_empty() || d.eq_ignore_ascii_case("auto") {
                    None
                } else {
                    Some(d)
                };
                if st.preferred_device != normalized_dev {
                    st.preferred_device = normalized_dev;
                    changed = true;
                }
            }
            // 明示的な再構成時は失敗カウンタをリセットして復旧を許可する
            st.consecutive_failures = 0;
            st.last_error = None;
            changed
        };

        if need_restart {
            if let Some(mut w) = worker_guard.take() {
                w.shutdown();
            }
            self.set_active_stdin(None);
            self.set_active_worker_pid(None);
            if let Ok(mut st) = self.state.lock() {
                st.worker_state = "stopped".to_string();
                st.loaded_voices.clear();
            }
        }
        drop(worker_guard);

        self.refresh_environment_locked_safe();
        Ok(self.status())
    }

    pub fn has_active_work(&self) -> bool {
        let (depth, active_client) = self.synth_queue.queue_depth_and_active();
        if depth > 0 || active_client.is_some() {
            return true;
        }
        self.playback_turns.active_info().is_some()
    }

    pub fn shutdown_worker(&self) {
        self.signal_shutdown();

        // 合成中スレッドが host_shutdown_flag で抜けるのを最大 2.5 秒待機（デッドロック防止）
        let deadline = Instant::now() + Duration::from_millis(2500);
        let mut locked = false;
        while Instant::now() < deadline {
            if let Ok(mut wg) = self.worker.try_lock() {
                if let Some(mut w) = wg.take() {
                    w.shutdown();
                }
                locked = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !locked {
            // 万一ワーカーがカーネルレベルでロックし続けていても PID 指定で強制終了する
            if let Ok(g) = self.active_worker_pid.lock() {
                if let Some(pid) = *g {
                    #[cfg(target_os = "windows")]
                    {
                        let mut cmd = Command::new("taskkill");
                        cmd.args(["/PID", &pid.to_string(), "/F"])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null());
                        crate::speech_core::apply_no_window(&mut cmd);
                        let _ = cmd.status();
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let _ = pid;
                    }
                }
            }
        }
        self.set_active_stdin(None);
        self.set_active_worker_pid(None);
        if let Ok(mut st) = self.state.lock() {
            st.worker_state = "stopped".to_string();
        }
    }
}

// ==========================================
// ループバック HTTP/1.1 IPC サーバー（Bearer + プロトコルバージョン検証）
// ==========================================

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> Result<ParsedHttpRequest, String> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    let n = reader
        .read_line(&mut request_line)
        .map_err(|e| format!("HTTP request line read error: {}", e))?;
    if n == 0 {
        return Err("empty connection".to_string());
    }
    let parts: Vec<&str> = request_line.trim().split_whitespace().collect();
    if parts.len() < 2 {
        return Err("malformed request line".to_string());
    }
    let method = parts[0].to_ascii_uppercase();
    let (path_raw, query_raw) = match parts[1].split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (parts[1], None),
    };
    let path = path_raw.to_string();
    let mut query = HashMap::new();
    if let Some(q) = query_raw {
        for pair in q.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k_raw, v_raw) = pair.split_once('=').unwrap_or((pair, ""));
            let k = urlencoding::decode(k_raw)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| k_raw.to_string());
            let v = urlencoding::decode(v_raw)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| v_raw.to_string());
            if !k.is_empty() {
                query.insert(k, v);
            }
        }
    }

    let mut headers = HashMap::new();
    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("HTTP header read error: {}", e))?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }

    if content_length > MAX_HTTP_BODY_BYTES {
        return Err("request body too large".to_string());
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader
            .read_exact(&mut body)
            .map_err(|e| format!("HTTP body read error: {}", e))?;
    }

    Ok(ParsedHttpRequest {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn write_http_response(
    stream: &mut TcpStream,
    status_code: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) {
    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nX-Mascot-IPC-Version: {}\r\nConnection: close\r\n\r\n",
        status_code,
        reason,
        content_type,
        body.len(),
        IPC_PROTOCOL_VERSION
    );
    let _ = stream.write_all(header.as_bytes());
    if !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn write_json_response<T: Serialize>(stream: &mut TcpStream, status_code: u16, reason: &str, val: &T) {
    let bytes = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_http_response(stream, status_code, reason, "application/json; charset=utf-8", &bytes);
}

fn handle_http_connection(
    mut stream: TcpStream,
    token: &str,
    coordinator: &Arc<SpeechCoordinator>,
    shutdown_flag: &Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let req = match read_http_request(&mut stream) {
        Ok(r) => r,
        Err(_) => return,
    };

    // Bearer トークン認証
    let expected_auth = format!("Bearer {}", token);
    let provided_auth = req.headers.get("authorization").map(|s| s.as_str()).unwrap_or("");
    if !constant_time_eq(provided_auth, &expected_auth) {
        write_json_response(
            &mut stream,
            401,
            "Unauthorized",
            &serde_json::json!({ "error": "unauthorized" }),
        );
        return;
    }

    // IPC プロトコルバージョン互換チェック
    let client_ver_raw = req
        .headers
        .get("x-mascot-ipc-version")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(0);
    if let Err(msg) = check_ipc_protocol_compatibility(client_ver_raw) {
        write_json_response(
            &mut stream,
            426,
            "Upgrade Required",
            &serde_json::json!({
                "error": "protocol_mismatch",
                "host_protocol_version": IPC_PROTOCOL_VERSION,
                "client_protocol_version": client_ver_raw,
                "message": msg,
            }),
        );
        return;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/v1/status") => {
            let st = coordinator.status();
            write_json_response(&mut stream, 200, "OK", &st);
        }
        ("POST", "/v1/synthesize") => {
            let parsed: SpeakRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid request: {}", e) }),
                    );
                    return;
                }
            };
            match coordinator.synthesize(parsed) {
                SynthesizeOutcome::AudioWav(wav) => {
                    write_http_response(&mut stream, 200, "OK", "audio/wav", &wav);
                }
                SynthesizeOutcome::Skipped => {
                    write_http_response(&mut stream, 204, "No Content", "application/json", &[]);
                }
                SynthesizeOutcome::QueueFull => {
                    write_json_response(
                        &mut stream,
                        429,
                        "Too Many Requests",
                        &serde_json::json!({ "error": "synth_queue_full" }),
                    );
                }
                SynthesizeOutcome::Error(msg) => {
                    write_json_response(
                        &mut stream,
                        503,
                        "Service Unavailable",
                        &serde_json::json!({ "error": msg }),
                    );
                }
            }
        }
        ("POST", "/v1/synthesize/stream") => {
            let parsed: SpeakRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid request: {}", e) }),
                    );
                    return;
                }
            };
            let _ = stream.set_write_timeout(Some(Duration::from_secs(CLIENT_SYNTH_TIMEOUT_SEC)));
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson; charset=utf-8\r\nX-Mascot-IPC-Version: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
                IPC_PROTOCOL_VERSION
            );
            if stream.write_all(header.as_bytes()).is_err() || stream.flush().is_err() {
                return;
            }
            coordinator.synthesize_stream(parsed, |ev| {
                let mut line = serde_json::to_string(&ev)
                    .map_err(|e| format!("NDJSON serialize error: {}", e))?;
                line.push('\n');
                stream
                    .write_all(line.as_bytes())
                    .and_then(|_| stream.flush())
                    .map_err(|e| format!("stream write error: {}", e))
            });
        }
        ("POST", "/v1/voice-design/take") => {
            let parsed: VoiceDesignTakeRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid request: {}", e) }),
                    );
                    return;
                }
            };
            match coordinator.synthesize_voice_design_take(parsed) {
                VoiceDesignTakeOutcome::AudioWav { wav, model_name } => {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nX-Mascot-IPC-Version: {}\r\nX-Mascot-Speech-Model: {}\r\nConnection: close\r\n\r\n",
                        wav.len(),
                        IPC_PROTOCOL_VERSION,
                        model_name
                    );
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(&wav);
                    let _ = stream.flush();
                }
                VoiceDesignTakeOutcome::Skipped => {
                    write_http_response(&mut stream, 204, "No Content", "application/json", &[]);
                }
                VoiceDesignTakeOutcome::QueueFull => {
                    write_json_response(
                        &mut stream,
                        429,
                        "Too Many Requests",
                        &serde_json::json!({ "error": "synth_queue_full" }),
                    );
                }
                VoiceDesignTakeOutcome::Error(msg) => {
                    write_json_response(
                        &mut stream,
                        503,
                        "Service Unavailable",
                        &serde_json::json!({ "error": msg }),
                    );
                }
            }
        }
        ("POST", "/v1/voice-design/finish") => {
            let st = coordinator.finish_voice_design();
            write_json_response(&mut stream, 200, "OK", &st);
        }
        ("POST", "/v1/cancel") => {
            let parsed: CancelRequest = serde_json::from_slice(&req.body).unwrap_or_default();
            let cancelled_ids = coordinator.cancel(parsed);
            write_json_response(
                &mut stream,
                200,
                "OK",
                &serde_json::json!({ "cancelled_ids": cancelled_ids }),
            );
        }
        ("POST", "/v1/playback/acquire") => {
            let parsed: PlaybackAcquireRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid request: {}", e) }),
                    );
                    return;
                }
            };
            let grant = coordinator.acquire_playback_turn(parsed);
            write_json_response(&mut stream, 200, "OK", &grant);
        }
        ("POST", "/v1/playback/renew") => {
            let parsed: PlaybackRenewRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid request: {}", e) }),
                    );
                    return;
                }
            };
            let res = coordinator.renew_playback_turn(parsed);
            write_json_response(&mut stream, 200, "OK", &res);
        }
        ("POST", "/v1/playback/release") => {
            let parsed: PlaybackReleaseRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid request: {}", e) }),
                    );
                    return;
                }
            };
            let ok = coordinator.release_playback_turn(parsed);
            write_json_response(&mut stream, 200, "OK", &serde_json::json!({ "ok": ok }));
        }
        ("GET", "/v1/playback/watch") => {
            let lease_id = req
                .query
                .get("lease_id")
                .map(|s| s.trim())
                .unwrap_or("");
            if lease_id.is_empty() {
                write_json_response(
                    &mut stream,
                    400,
                    "Bad Request",
                    &serde_json::json!({ "error": "missing lease_id query parameter" }),
                );
                return;
            }
            let timeout_sec = req
                .query
                .get("timeout_sec")
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(DEFAULT_PLAYBACK_WATCH_TIMEOUT_SEC)
                .clamp(0.1, 25.0);
            let _ = stream.set_write_timeout(Some(Duration::from_secs_f64(timeout_sec + 5.0)));
            let res = coordinator.watch_playback_turn(lease_id, timeout_sec);
            write_json_response(&mut stream, 200, "OK", &res);
        }
        ("POST", "/v1/voices/add") => {
            let parsed: AddVoiceRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid request: {}", e) }),
                    );
                    return;
                }
            };
            match coordinator.add_voice(parsed) {
                Ok(()) => {
                    write_json_response(&mut stream, 200, "OK", &serde_json::json!({ "ok": true }));
                }
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": e }),
                    );
                }
            }
        }
        ("POST", "/v1/reconfigure") => {
            let parsed: ReconfigureRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid request: {}", e) }),
                    );
                    return;
                }
            };
            match coordinator.reconfigure(parsed) {
                Ok(st) => write_json_response(&mut stream, 200, "OK", &st),
                Err(e) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": e }),
                    );
                }
            }
        }
        ("POST", "/v1/shutdown") => {
            shutdown_flag.store(true, Ordering::Release);
            coordinator.signal_shutdown();
            write_json_response(&mut stream, 200, "OK", &serde_json::json!({ "ok": true }));
        }
        _ => {
            write_json_response(
                &mut stream,
                404,
                "Not Found",
                &serde_json::json!({ "error": "not_found" }),
            );
        }
    }
}

pub struct RunningHostServer {
    pub port: u16,
    pub token: String,
    pub shutdown_flag: Arc<AtomicBool>,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

impl RunningHostServer {
    pub fn shutdown(mut self) {
        self.shutdown_flag.store(true, Ordering::Release);
        if let Some(h) = self.join_handle.take() {
            let _ = h.join();
        }
    }
}

/// テストからも直接起動可能なループバック HTTP IPC サーバー本体。
pub fn start_host_http_server(
    coordinator: Arc<SpeechCoordinator>,
    token: String,
    shutdown_flag: Arc<AtomicBool>,
) -> Result<RunningHostServer, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("speech-host TCP bind 失敗: {}", e))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("speech-host local_addr 取得失敗: {}", e))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("speech-host nonblocking 設定失敗: {}", e))?;

    let token_clone = token.clone();
    let flag_clone = shutdown_flag.clone();
    let join_handle = std::thread::Builder::new()
        .name("speech-host-http".to_string())
        .spawn(move || {
            while !flag_clone.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        let _ = stream.set_nonblocking(false);
                        let tok = token_clone.clone();
                        let coord = coordinator.clone();
                        let sf = flag_clone.clone();
                        let _ = std::thread::Builder::new()
                            .name("speech-host-req".to_string())
                            .spawn(move || {
                                handle_http_connection(stream, &tok, &coord, &sf);
                            });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
            coordinator.shutdown_worker();
        })
        .map_err(|e| format!("speech-host サーバースレッド起動失敗: {}", e))?;

    Ok(RunningHostServer {
        port,
        token,
        shutdown_flag,
        join_handle: Some(join_handle),
    })
}

fn generate_host_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn write_host_info_atomic(path: &Path, info: &SpeechHostInfo) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("speech_host.json 親ディレクトリ作成失敗: {}", e))?;
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let json = serde_json::to_string_pretty(info)
        .map_err(|e| format!("speech_host.json シリアライズ失敗: {}", e))?;
    fs::write(&tmp, json).map_err(|e| format!("speech_host.json 一時書込失敗: {}", e))?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path).map_err(|e| format!("speech_host.json 配置失敗: {}", e))?;
    Ok(())
}

fn cleanup_host_info_if_mine(path: &Path) {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(info) = serde_json::from_str::<SpeechHostInfo>(&raw) {
            if info.pid == std::process::id() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn parse_cli_arg_value(prefix: &str) -> Option<String> {
    std::env::args().find_map(|arg| {
        arg.strip_prefix(prefix)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

/// `--speech-host` CLI モードのエントリポイント（`main.rs` から Tauri 初期化前に呼ばれる）。
pub fn run_speech_host_from_cli() {
    // 単一インスタンス排他（既に別 `--speech-host` が起動中なら即終了）
    let Some(_host_lock) = ipc_sync::try_acquire_speech_host_mutex() else {
        return;
    };

    let initial_model = parse_cli_arg_value("--model=");
    let initial_device = parse_cli_arg_value("--device=");

    let _ = fs::create_dir_all(shared_speech_data_root());
    let coordinator = SpeechCoordinator::new(initial_model.as_deref(), initial_device.as_deref());
    let token = generate_host_token();
    let shutdown_flag = Arc::new(AtomicBool::new(false));

    let server = match start_host_http_server(
        coordinator.clone(),
        token.clone(),
        shutdown_flag.clone(),
    ) {
        Ok(s) => s,
        Err(_) => return,
    };

    let st = coordinator.status();
    let info_path = speech_host_info_file_path();
    let info = SpeechHostInfo {
        pid: std::process::id(),
        port: server.port,
        token,
        ipc_protocol_version: IPC_PROTOCOL_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        model: st.model,
        device: st.selected_device,
    };
    if write_host_info_atomic(&info_path, &info).is_err() {
        server.shutdown();
        return;
    }

    // 両マスコット（Muse / Gemini）の生存監視：両方終了かつ処理中なしが 10 秒続けば自動終了
    let started_at = Instant::now();
    let mut both_absent_since: Option<Instant> = None;
    while !shutdown_flag.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(HOST_WATCHDOG_POLL_MS));
        if started_at.elapsed() < Duration::from_secs(HOST_STARTUP_GRACE_SEC) {
            continue;
        }
        let any_mascot_alive = ipc_sync::is_provider_instance_running("muse")
            || ipc_sync::is_provider_instance_running("gemini");
        if any_mascot_alive || coordinator.has_active_work() {
            both_absent_since = None;
        } else {
            let since = both_absent_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_secs(HOST_IDLE_SHUTDOWN_GRACE_SEC) {
                shutdown_flag.store(true, Ordering::Release);
                break;
            }
        }
    }

    server.shutdown();
    cleanup_host_info_if_mine(&info_path);
}

// ==========================================
// マスコット側ローカル IPC クライアント
// ==========================================

pub struct HttpClientResponse {
    pub status_code: u16,
    pub body: Vec<u8>,
    pub speech_model: Option<String>,
}

pub fn send_host_http_request(
    port: u16,
    token: &str,
    ipc_version: u32,
    method: &str,
    path: &str,
    json_body: Option<&[u8]>,
    read_timeout: Duration,
) -> Result<HttpClientResponse, String> {
    let addr: SocketAddr = format!("127.0.0.1:{}", port)
        .parse()
        .map_err(|e| format!("invalid host address: {}", e))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(CLIENT_CONNECT_TIMEOUT_MS))
        .map_err(|e| format!("共有音声ホストへの接続に失敗しました: {}", e))?;
    let _ = stream.set_read_timeout(Some(read_timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let body_bytes = json_body.unwrap_or(&[]);
    let req_header = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nX-Mascot-IPC-Version: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        method,
        path,
        port,
        token,
        ipc_version,
        body_bytes.len()
    );
    stream
        .write_all(req_header.as_bytes())
        .and_then(|_| {
            if !body_bytes.is_empty() {
                stream.write_all(body_bytes)
            } else {
                Ok(())
            }
        })
        .and_then(|_| stream.flush())
        .map_err(|e| format!("共有音声ホストへの送信に失敗しました: {}", e))?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("共有音声ホストからの応答読み込みに失敗しました: {}", e))?;

    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "共有音声ホストから不正な HTTP 応答を受信しました".to_string())?;
    let header_str = String::from_utf8_lossy(&raw[..sep]);
    let status_line = header_str.lines().next().unwrap_or("");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let mut speech_model: Option<String> = None;
    for hline in header_str.lines().skip(1) {
        if let Some((k, v)) = hline.split_once(':') {
            if k.trim().eq_ignore_ascii_case("X-Mascot-Speech-Model") {
                let mv = v.trim();
                if !mv.is_empty() {
                    speech_model = Some(mv.to_string());
                }
            }
        }
    }
    let body = raw[sep + 4..].to_vec();

    Ok(HttpClientResponse {
        status_code,
        body,
        speech_model,
    })
}

pub fn read_speech_host_info() -> Option<SpeechHostInfo> {
    let raw = fs::read_to_string(speech_host_info_file_path()).ok()?;
    serde_json::from_str::<SpeechHostInfo>(&raw).ok()
}

fn check_client_response_protocol(resp: &HttpClientResponse) -> Result<(), String> {
    if resp.status_code == 426 {
        let msg = serde_json::from_slice::<serde_json::Value>(&resp.body)
            .ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()))
            .unwrap_or_else(|| {
                "共有音声ホストとの IPC プロトコルバージョンが一致しません。Muse / Gemini 両マスコットを再起動してください。"
                    .to_string()
            });
        return Err(msg);
    }
    Ok(())
}

/// 既に起動中の共有音声ホストからステータスを取得する（未起動時は `Ok(None)`、プロトコル不一致時は `Err`）。
pub fn client_get_status_if_running() -> Result<Option<SpeechHostStatus>, String> {
    let Some(info) = read_speech_host_info() else {
        return Ok(None);
    };
    check_ipc_protocol_compatibility(info.ipc_protocol_version)?;
    let resp = match send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "GET",
        "/v1/status",
        None,
        Duration::from_secs(3),
    ) {
        Ok(r) => r,
        Err(_) => return Ok(None),
    };
    check_client_response_protocol(&resp)?;
    if resp.status_code != 200 {
        return Ok(None);
    }
    let st: SpeechHostStatus = serde_json::from_slice(&resp.body)
        .map_err(|e| format!("共有音声ホスト status JSON 解析失敗: {}", e))?;
    Ok(Some(st))
}

/// 共有音声ホストが未起動なら同一バイナリを `--speech-host` で起動し、接続可能になるまで待機する。
pub fn client_ensure_host_running(
    model: Option<&str>,
    device: Option<&str>,
) -> Result<SpeechHostInfo, String> {
    if let Some(info) = read_speech_host_info() {
        check_ipc_protocol_compatibility(info.ipc_protocol_version)?;
        if let Ok(resp) = send_host_http_request(
            info.port,
            &info.token,
            IPC_PROTOCOL_VERSION,
            "GET",
            "/v1/status",
            None,
            Duration::from_secs(2),
        ) {
            check_client_response_protocol(&resp)?;
            if resp.status_code == 200 {
                return Ok(info);
            }
        }
    }

    // 既に別プロセスが起動途中かもしれないので Mutex 確認後、未起動ならスポーン
    if !ipc_sync::is_speech_host_running() {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe 取得失敗: {}", e))?;
        let mut cmd = Command::new(exe);
        cmd.arg("--speech-host")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(m) = model.and_then(|v| validate_and_normalize_speech_model(Some(v)).ok()) {
            cmd.arg(format!("--model={}", m));
        }
        if let Some(d) = device.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            cmd.arg(format!("--device={}", d));
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x00000008;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
        }
        #[cfg(not(target_os = "windows"))]
        {
            crate::speech_core::apply_no_window(&mut cmd);
        }
        cmd.spawn()
            .map_err(|e| format!("共有音声ホスト（--speech-host）の起動に失敗しました: {}", e))?;
    }

    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        if let Some(info) = read_speech_host_info() {
            check_ipc_protocol_compatibility(info.ipc_protocol_version)?;
            if let Ok(resp) = send_host_http_request(
                info.port,
                &info.token,
                IPC_PROTOCOL_VERSION,
                "GET",
                "/v1/status",
                None,
                Duration::from_secs(2),
            ) {
                check_client_response_protocol(&resp)?;
                if resp.status_code == 200 {
                    return Ok(info);
                }
            }
        }
    }

    Err("共有音声ホスト（--speech-host）の応答待機がタイムアウトしました".to_string())
}

pub fn client_synthesize(
    req: &SpeakRequest,
    model: Option<&str>,
    device: Option<&str>,
) -> Result<Option<Vec<u8>>, String> {
    let info = client_ensure_host_running(model, device)?;
    let body = serde_json::to_vec(req).map_err(|e| format!("SpeakRequest JSON error: {}", e))?;
    let resp = send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/synthesize",
        Some(&body),
        Duration::from_secs(CLIENT_SYNTH_TIMEOUT_SEC),
    )?;
    check_client_response_protocol(&resp)?;
    match resp.status_code {
        200 => Ok(Some(resp.body)),
        204 => Ok(None),
        429 => Ok(None),
        _ => {
            let err_msg = serde_json::from_slice::<serde_json::Value>(&resp.body)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| format!("speech-host HTTP {}", resp.status_code));
            Err(err_msg)
        }
    }
}

pub fn send_host_http_ndjson_stream<F>(
    port: u16,
    token: &str,
    ipc_version: u32,
    path: &str,
    json_body: &[u8],
    read_timeout: Duration,
    mut on_event: F,
) -> Result<(), String>
where
    F: FnMut(SpeechStreamEvent) -> Result<(), String>,
{
    let addr: SocketAddr = format!("127.0.0.1:{}", port)
        .parse()
        .map_err(|e| format!("invalid host address: {}", e))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(CLIENT_CONNECT_TIMEOUT_MS))
        .map_err(|e| format!("共有音声ホストへの接続に失敗しました: {}", e))?;
    let _ = stream.set_read_timeout(Some(read_timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let req_header = format!(
        "POST {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nX-Mascot-IPC-Version: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        path,
        port,
        token,
        ipc_version,
        json_body.len()
    );
    stream
        .write_all(req_header.as_bytes())
        .and_then(|_| stream.write_all(json_body))
        .and_then(|_| stream.flush())
        .map_err(|e| format!("共有音声ホストへの送信に失敗しました: {}", e))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    let n = reader
        .read_line(&mut status_line)
        .map_err(|e| format!("共有音声ホスト応答ヘッダ読み込み失敗: {}", e))?;
    if n == 0 {
        return Err("共有音声ホストから空の応答を受信しました".to_string());
    }
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);

    loop {
        let mut hline = String::new();
        let hn = reader
            .read_line(&mut hline)
            .map_err(|e| format!("共有音声ホストヘッダ読み込み失敗: {}", e))?;
        if hn == 0 || hline.trim().is_empty() {
            break;
        }
    }

    if status_code == 426 {
        let mut err_body = Vec::new();
        let _ = reader.read_to_end(&mut err_body);
        let msg = serde_json::from_slice::<serde_json::Value>(&err_body)
            .ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()))
            .unwrap_or_else(|| {
                "共有音声ホストのバージョンが一致しません。アプリを再起動してください。".to_string()
            });
        return Err(msg);
    }
    if status_code != 200 {
        let mut err_body = Vec::new();
        let _ = reader.read_to_end(&mut err_body);
        let msg = serde_json::from_slice::<serde_json::Value>(&err_body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()))
            .unwrap_or_else(|| format!("共有音声ホストストリーミング合成エラー (HTTP {})", status_code));
        return Err(msg);
    }

    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("共有音声ホストストリーム読み込み失敗: {}", e))?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ev: SpeechStreamEvent = serde_json::from_str(trimmed)
            .map_err(|e| format!("NDJSON イベント解析失敗: {}", e))?;
        if on_event(ev).is_err() {
            break;
        }
    }
    Ok(())
}

pub fn client_synthesize_stream<F>(
    req: &SpeakRequest,
    model: Option<&str>,
    device: Option<&str>,
    on_event: F,
) -> Result<(), String>
where
    F: FnMut(SpeechStreamEvent) -> Result<(), String>,
{
    let info = client_ensure_host_running(model, device)?;
    let body = serde_json::to_vec(req).map_err(|e| format!("SpeakRequest JSON error: {}", e))?;
    send_host_http_ndjson_stream(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "/v1/synthesize/stream",
        &body,
        Duration::from_secs(CLIENT_SYNTH_TIMEOUT_SEC),
        on_event,
    )
}

pub fn client_cancel(req: &CancelRequest) -> Result<Vec<String>, String> {
    let Some(info) = read_speech_host_info() else {
        return Ok(Vec::new());
    };
    check_ipc_protocol_compatibility(info.ipc_protocol_version)?;
    let body = serde_json::to_vec(req).map_err(|e| format!("CancelRequest JSON error: {}", e))?;
    let resp = match send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/cancel",
        Some(&body),
        Duration::from_secs(3),
    ) {
        Ok(r) => r,
        Err(_) => return Ok(Vec::new()),
    };
    check_client_response_protocol(&resp)?;
    let ids = serde_json::from_slice::<serde_json::Value>(&resp.body)
        .ok()
        .and_then(|v| v.get("cancelled_ids").cloned())
        .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
        .unwrap_or_default();
    Ok(ids)
}

pub fn client_acquire_playback_turn(
    req: &PlaybackAcquireRequest,
    model: Option<&str>,
    device: Option<&str>,
) -> Result<PlaybackLeaseGrant, String> {
    let info = client_ensure_host_running(model, device)?;
    let body =
        serde_json::to_vec(req).map_err(|e| format!("PlaybackAcquireRequest JSON error: {}", e))?;
    let resp = send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/playback/acquire",
        Some(&body),
        Duration::from_secs(CLIENT_PLAYBACK_TIMEOUT_SEC),
    )?;
    check_client_response_protocol(&resp)?;
    if resp.status_code != 200 {
        return Err(format!("playback acquire failed: HTTP {}", resp.status_code));
    }
    serde_json::from_slice::<PlaybackLeaseGrant>(&resp.body)
        .map_err(|e| format!("PlaybackLeaseGrant parse error: {}", e))
}

pub fn client_renew_playback_turn(req: &PlaybackRenewRequest) -> Result<PlaybackLeaseRenew, String> {
    let Some(info) = read_speech_host_info() else {
        return Ok(PlaybackLeaseRenew {
            ok: false,
            preempted: false,
            expires_in_sec: None,
        });
    };
    check_ipc_protocol_compatibility(info.ipc_protocol_version)?;
    let body =
        serde_json::to_vec(req).map_err(|e| format!("PlaybackRenewRequest JSON error: {}", e))?;
    let resp = send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/playback/renew",
        Some(&body),
        Duration::from_secs(5),
    )?;
    check_client_response_protocol(&resp)?;
    serde_json::from_slice::<PlaybackLeaseRenew>(&resp.body)
        .map_err(|e| format!("PlaybackLeaseRenew parse error: {}", e))
}

pub fn client_release_playback_turn(lease_id: &str) -> Result<bool, String> {
    let Some(info) = read_speech_host_info() else {
        return Ok(false);
    };
    check_ipc_protocol_compatibility(info.ipc_protocol_version)?;
    let req = PlaybackReleaseRequest {
        lease_id: lease_id.to_string(),
    };
    let body = serde_json::to_vec(&req).map_err(|e| format!("release JSON error: {}", e))?;
    let resp = match send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/playback/release",
        Some(&body),
        Duration::from_secs(5),
    ) {
        Ok(r) => r,
        Err(_) => return Ok(false),
    };
    check_client_response_protocol(&resp)?;
    let ok = serde_json::from_slice::<serde_json::Value>(&resp.body)
        .ok()
        .and_then(|v| v.get("ok").and_then(|b| b.as_bool()))
        .unwrap_or(false);
    Ok(ok)
}

pub fn client_watch_playback_turn(
    lease_id: &str,
    timeout_sec: f64,
) -> Result<PlaybackLeaseWatchResult, String> {
    let Some(info) = read_speech_host_info() else {
        return Err("speech-host is not running".to_string());
    };
    check_ipc_protocol_compatibility(info.ipc_protocol_version)?;
    let clamped = if timeout_sec.is_finite() {
        timeout_sec.clamp(0.1, 25.0)
    } else {
        DEFAULT_PLAYBACK_WATCH_TIMEOUT_SEC
    };
    let path = format!(
        "/v1/playback/watch?lease_id={}&timeout_sec={}",
        urlencoding::encode(lease_id),
        clamped
    );
    let http_timeout = Duration::from_secs_f64(clamped + 5.0);
    let resp = send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "GET",
        &path,
        None,
        http_timeout,
    )?;
    check_client_response_protocol(&resp)?;
    if resp.status_code != 200 {
        return Err(format!("playback watch failed: HTTP {}", resp.status_code));
    }
    serde_json::from_slice::<PlaybackLeaseWatchResult>(&resp.body)
        .map_err(|e| format!("PlaybackLeaseWatchResult parse error: {}", e))
}

pub fn client_add_voice_if_running(name: &str, path: &Path) -> Result<(), String> {
    let Some(info) = read_speech_host_info() else {
        return Ok(());
    };
    if check_ipc_protocol_compatibility(info.ipc_protocol_version).is_err() {
        return Ok(());
    }
    let req = AddVoiceRequest {
        name: name.to_string(),
        path: path.to_string_lossy().to_string(),
    };
    let body = serde_json::to_vec(&req).map_err(|e| format!("add_voice JSON error: {}", e))?;
    let _ = send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/voices/add",
        Some(&body),
        Duration::from_secs(15),
    );
    Ok(())
}

pub fn client_synthesize_voice_design_take(
    req: &VoiceDesignTakeRequest,
    primary_model: Option<&str>,
    device: Option<&str>,
) -> Result<Option<(Vec<u8>, Option<String>)>, String> {
    let info = client_ensure_host_running(primary_model, device)?;
    let body =
        serde_json::to_vec(req).map_err(|e| format!("VoiceDesignTakeRequest JSON error: {}", e))?;
    let resp = send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/voice-design/take",
        Some(&body),
        Duration::from_secs(CLIENT_SYNTH_TIMEOUT_SEC),
    )?;
    check_client_response_protocol(&resp)?;
    match resp.status_code {
        200 => Ok(Some((resp.body, resp.speech_model))),
        204 => Ok(None),
        429 => Ok(None),
        _ => {
            let err_msg = serde_json::from_slice::<serde_json::Value>(&resp.body)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| format!("speech-host HTTP {}", resp.status_code));
            Err(err_msg)
        }
    }
}

pub fn client_finish_voice_design_if_running() -> Result<Option<SpeechHostStatus>, String> {
    let Some(info) = read_speech_host_info() else {
        return Ok(None);
    };
    if check_ipc_protocol_compatibility(info.ipc_protocol_version).is_err() {
        return Ok(None);
    }
    let resp = match send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/voice-design/finish",
        Some(b"{}"),
        Duration::from_secs(15),
    ) {
        Ok(r) => r,
        Err(_) => return Ok(None),
    };
    check_client_response_protocol(&resp)?;
    if resp.status_code != 200 {
        return Ok(None);
    }
    Ok(serde_json::from_slice::<SpeechHostStatus>(&resp.body).ok())
}

pub fn client_reconfigure_if_running(
    model: Option<String>,
    device: Option<String>,
) -> Result<Option<SpeechHostStatus>, String> {
    let Some(info) = read_speech_host_info() else {
        return Ok(None);
    };
    check_ipc_protocol_compatibility(info.ipc_protocol_version)?;
    let req = ReconfigureRequest { model, device };
    let body = serde_json::to_vec(&req).map_err(|e| format!("reconfigure JSON error: {}", e))?;
    let resp = match send_host_http_request(
        info.port,
        &info.token,
        IPC_PROTOCOL_VERSION,
        "POST",
        "/v1/reconfigure",
        Some(&body),
        Duration::from_secs(10),
    ) {
        Ok(r) => r,
        Err(_) => return Ok(None),
    };
    check_client_response_protocol(&resp)?;
    if resp.status_code != 200 {
        let msg = serde_json::from_slice::<serde_json::Value>(&resp.body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()))
            .unwrap_or_else(|| format!("reconfigure HTTP {}", resp.status_code));
        return Err(msg);
    }
    let st: SpeechHostStatus = serde_json::from_slice(&resp.body)
        .map_err(|e| format!("reconfigure parse error: {}", e))?;
    Ok(Some(st))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech_core::TtsPriority;

    #[test]
    fn host_ipc_server_enforces_bearer_auth_protocol_version_and_playback_roundtrip() {
        let coord = SpeechCoordinator::new(Some("irodori-tts-v5-mf:q8_0"), None);
        let token = "test-secret-token-123456".to_string();
        let flag = Arc::new(AtomicBool::new(false));
        let server = start_host_http_server(coord, token.clone(), flag).expect("start server");

        // 1. Bearer 不一致は 401
        let unauth = send_host_http_request(
            server.port,
            "wrong-token",
            IPC_PROTOCOL_VERSION,
            "GET",
            "/v1/status",
            None,
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(unauth.status_code, 401);

        // 2. プロトコルバージョン不一致は 426 protocol_mismatch
        let mismatch = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION + 1,
            "GET",
            "/v1/status",
            None,
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(mismatch.status_code, 426);
        let mismatch_json: serde_json::Value = serde_json::from_slice(&mismatch.body).unwrap();
        assert_eq!(mismatch_json["error"], "protocol_mismatch");

        // 3. 正常な status 取得
        let ok_status = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "GET",
            "/v1/status",
            None,
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(ok_status.status_code, 200);
        let st: SpeechHostStatus = serde_json::from_slice(&ok_status.body).unwrap();
        assert_eq!(st.ipc_protocol_version, IPC_PROTOCOL_VERSION);
        assert_eq!(st.model, "irodori-tts-v5-mf:q8_0");

        // 4. 再生ターン acquire → renew → release の往復
        let acq_body = serde_json::to_vec(&PlaybackAcquireRequest {
            client_id: "muse".to_string(),
            priority: TtsPriority::Reply,
            lease_sec: Some(10.0),
            max_wait_sec: Some(5.0),
        })
        .unwrap();
        let acq_resp = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "POST",
            "/v1/playback/acquire",
            Some(&acq_body),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(acq_resp.status_code, 200);
        let grant: PlaybackLeaseGrant = serde_json::from_slice(&acq_resp.body).unwrap();
        assert_eq!(grant.status, "acquired");
        let lease_id = grant.lease_id.expect("lease id");

        let ren_body = serde_json::to_vec(&PlaybackRenewRequest {
            lease_id: lease_id.clone(),
            extend_sec: Some(12.0),
        })
        .unwrap();
        let ren_resp = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "POST",
            "/v1/playback/renew",
            Some(&ren_body),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(ren_resp.status_code, 200);
        let ren: PlaybackLeaseRenew = serde_json::from_slice(&ren_resp.body).unwrap();
        assert!(ren.ok);
        assert!(!ren.preempted);

        let rel_body = serde_json::to_vec(&PlaybackReleaseRequest { lease_id }).unwrap();
        let rel_resp = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "POST",
            "/v1/playback/release",
            Some(&rel_body),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(rel_resp.status_code, 200);

        // 5. q4_k への reconfigure は 400 で拒否
        let bad_reconf = serde_json::to_vec(&ReconfigureRequest {
            model: Some("irodori-tts-v5-mf:q4_k".to_string()),
            device: None,
        })
        .unwrap();
        let reconf_resp = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "POST",
            "/v1/reconfigure",
            Some(&bad_reconf),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(reconf_resp.status_code, 400);

        server.shutdown();
    }

    #[test]
    fn host_ipc_playback_watch_wakes_immediately_on_barge_in_and_reports_waiter_count() {
        let coord = SpeechCoordinator::new(Some("irodori-tts-v5-mf:q8_0"), None);
        let token = "test-watch-token-987654".to_string();
        let flag = Arc::new(AtomicBool::new(false));
        let server = start_host_http_server(coord.clone(), token.clone(), flag).expect("start server");

        // 1. lease_id なしの /v1/playback/watch は 400
        let bad_watch = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "GET",
            "/v1/playback/watch?timeout_sec=1",
            None,
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(bad_watch.status_code, 400);

        // 2. Monologue がリース取得 → watch 中に Reply が来たら即座に preempted=true で起床
        let mono_body = serde_json::to_vec(&PlaybackAcquireRequest {
            client_id: "gemini".to_string(),
            priority: TtsPriority::Monologue,
            lease_sec: Some(10.0),
            max_wait_sec: Some(5.0),
        })
        .unwrap();
        let mono_resp = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "POST",
            "/v1/playback/acquire",
            Some(&mono_body),
            Duration::from_secs(2),
        )
        .unwrap();
        let mono_grant: PlaybackLeaseGrant = serde_json::from_slice(&mono_resp.body).unwrap();
        let mono_lease = mono_grant.lease_id.expect("mono lease");

        let port_w = server.port;
        let tok_w = token.clone();
        let watch_path = format!("/v1/playback/watch?lease_id={}&timeout_sec=5", mono_lease);
        let h_watch = std::thread::spawn(move || {
            let t0 = Instant::now();
            let resp = send_host_http_request(
                port_w,
                &tok_w,
                IPC_PROTOCOL_VERSION,
                "GET",
                &watch_path,
                None,
                Duration::from_secs(8),
            )
            .unwrap();
            (resp, t0.elapsed())
        });

        std::thread::sleep(Duration::from_millis(50));

        // Reply を別スレッドで投入
        let port_r = server.port;
        let tok_r = token.clone();
        let h_reply = std::thread::spawn(move || {
            let body = serde_json::to_vec(&PlaybackAcquireRequest {
                client_id: "muse".to_string(),
                priority: TtsPriority::Reply,
                lease_sec: Some(10.0),
                max_wait_sec: Some(5.0),
            })
            .unwrap();
            send_host_http_request(
                port_r,
                &tok_r,
                IPC_PROTOCOL_VERSION,
                "POST",
                "/v1/playback/acquire",
                Some(&body),
                Duration::from_secs(8),
            )
            .unwrap()
        });

        let (watch_resp, watch_elapsed) = h_watch.join().unwrap();
        assert_eq!(watch_resp.status_code, 200);
        let watch_res: PlaybackLeaseWatchResult = serde_json::from_slice(&watch_resp.body).unwrap();
        assert_eq!(watch_res.status, "preempted");
        assert!(watch_res.preempted);
        assert!(watch_elapsed < Duration::from_millis(400));

        // Monologue を解放して Reply に引き継ぎ
        let rel_body = serde_json::to_vec(&PlaybackReleaseRequest {
            lease_id: mono_lease,
        })
        .unwrap();
        let _ = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "POST",
            "/v1/playback/release",
            Some(&rel_body),
            Duration::from_secs(2),
        )
        .unwrap();

        let reply_resp = h_reply.join().unwrap();
        let reply_grant: PlaybackLeaseGrant = serde_json::from_slice(&reply_resp.body).unwrap();
        assert_eq!(reply_grant.status, "acquired");
        let reply_lease = reply_grant.lease_id.expect("reply lease");

        // 3. Reply 保持中に別 Reply が短タイムアウトで待機 → playback_waiter_count >= 1 を観測でき、
        //    タイムアウト時は skipped / fallback_play=false が返ること
        let port_r2 = server.port;
        let tok_r2 = token.clone();
        let h_waiter = std::thread::spawn(move || {
            let body = serde_json::to_vec(&PlaybackAcquireRequest {
                client_id: "gemini".to_string(),
                priority: TtsPriority::Reply,
                lease_sec: Some(10.0),
                max_wait_sec: Some(0.25),
            })
            .unwrap();
            send_host_http_request(
                port_r2,
                &tok_r2,
                IPC_PROTOCOL_VERSION,
                "POST",
                "/v1/playback/acquire",
                Some(&body),
                Duration::from_secs(5),
            )
            .unwrap()
        });

        std::thread::sleep(Duration::from_millis(60));
        let st_resp = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "GET",
            "/v1/status",
            None,
            Duration::from_secs(2),
        )
        .unwrap();
        let st: SpeechHostStatus = serde_json::from_slice(&st_resp.body).unwrap();
        assert_eq!(st.playback_waiter_count, 1);

        let waiter_resp = h_waiter.join().unwrap();
        assert_eq!(waiter_resp.status_code, 200);
        let waiter_grant: PlaybackLeaseGrant = serde_json::from_slice(&waiter_resp.body).unwrap();
        assert_eq!(waiter_grant.status, "skipped");
        assert!(!waiter_grant.fallback_play);

        // 4. watch 接続中に signal_shutdown() → 即座に status="shutdown" で返る
        let port_w2 = server.port;
        let tok_w2 = token.clone();
        let watch_path2 = format!("/v1/playback/watch?lease_id={}&timeout_sec=5", reply_lease);
        let h_watch2 = std::thread::spawn(move || {
            send_host_http_request(
                port_w2,
                &tok_w2,
                IPC_PROTOCOL_VERSION,
                "GET",
                &watch_path2,
                None,
                Duration::from_secs(8),
            )
            .unwrap()
        });
        std::thread::sleep(Duration::from_millis(50));
        coord.signal_shutdown();
        let w2_resp = h_watch2.join().unwrap();
        assert_eq!(w2_resp.status_code, 200);
        let w2: PlaybackLeaseWatchResult = serde_json::from_slice(&w2_resp.body).unwrap();
        assert_eq!(w2.status, "shutdown");

        server.shutdown();
    }

    #[test]
    fn host_ipc_synthesize_stream_enforces_auth_and_emits_ndjson() {
        let coord = SpeechCoordinator::new(Some("irodori-tts-v5-mf:q8_0"), None);
        let token = "test-stream-token-445566".to_string();
        let flag = Arc::new(AtomicBool::new(false));
        let server = start_host_http_server(coord, token.clone(), flag).expect("start server");

        let empty_req = serde_json::to_vec(&SpeakRequest {
            request_id: Some("stream-empty-1".to_string()),
            client_id: "muse".to_string(),
            caller_kind: crate::speech_core::CallerKind::InternalMascot,
            priority: TtsPriority::Reply,
            text: "   ".to_string(),
            voice: None,
            instructions: None,
            max_wait_sec: Some(5.0),
            seed: None,
            voice_path: None,
            voice_caption: None,
        })
        .unwrap();

        // 1. 不正トークンは 401
        let unauth = send_host_http_ndjson_stream(
            server.port,
            "wrong-token",
            IPC_PROTOCOL_VERSION,
            "/v1/synthesize/stream",
            &empty_req,
            Duration::from_secs(2),
            |_| Ok(()),
        );
        assert!(unauth.is_err());

        // 2. 正常トークン＋空白テキストは NDJSON で Skipped が 1 行返る
        let mut events = Vec::new();
        send_host_http_ndjson_stream(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "/v1/synthesize/stream",
            &empty_req,
            Duration::from_secs(2),
            |ev| {
                events.push(ev);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(events, vec![SpeechStreamEvent::Skipped]);

        server.shutdown();
    }

    #[test]
    fn host_ipc_voice_design_finish_restores_primary_model() {
        let coord = SpeechCoordinator::new(Some("irodori-tts-v5-mf:q8_0"), None);
        {
            let mut st = coord.state.lock().unwrap();
            st.model = VOICE_DESIGN_SPEECH_MODEL.to_string();
            st.voice_design_active = true;
        }
        let token = "test-vd-token-998877".to_string();
        let flag = Arc::new(AtomicBool::new(false));
        let server = start_host_http_server(coord.clone(), token.clone(), flag).expect("start server");

        // 空の voice_caption は 503 エラー（ワーカー未起動でも安全に弾かれる）
        let bad_req = serde_json::to_vec(&VoiceDesignTakeRequest {
            request_id: Some("vd-bad-1".to_string()),
            client_id: "muse-voice-creator".to_string(),
            text: "こんにちは".to_string(),
            voice_caption: "   ".to_string(),
            instructions: None,
            seed: Some(1),
            max_wait_sec: Some(5.0),
        })
        .unwrap();
        let bad_resp = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "POST",
            "/v1/voice-design/take",
            Some(&bad_req),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(bad_resp.status_code, 503);

        // /v1/voice-design/finish で確実に通常モデル（MF）へ復帰する
        let fin = send_host_http_request(
            server.port,
            &token,
            IPC_PROTOCOL_VERSION,
            "POST",
            "/v1/voice-design/finish",
            Some(b"{}"),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(fin.status_code, 200);
        let st: SpeechHostStatus = serde_json::from_slice(&fin.body).unwrap();
        assert!(!st.voice_design_active);
        assert_eq!(st.model, "irodori-tts-v5-mf:q8_0");

        // voice_design_active 中は Monologue がスキップされ MF へ切り戻されないこと
        {
            let mut g = coord.state.lock().unwrap();
            g.model = VOICE_DESIGN_SPEECH_MODEL.to_string();
            g.voice_design_active = true;
        }
        let mono_outcome = coord.synthesize(SpeakRequest {
            request_id: Some("mono-skip-1".to_string()),
            client_id: "muse".to_string(),
            caller_kind: crate::speech_core::CallerKind::InternalMascot,
            priority: TtsPriority::Monologue,
            text: "独り言テスト".to_string(),
            voice: None,
            instructions: None,
            max_wait_sec: Some(5.0),
            seed: None,
            voice_path: None,
            voice_caption: None,
        });
        assert!(matches!(mono_outcome, SynthesizeOutcome::Skipped));
        assert!(coord.status().voice_design_active);
        assert_eq!(coord.status().model, VOICE_DESIGN_SPEECH_MODEL);

        server.shutdown();
    }
}
