use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const STT_RECORDING_MUTEX_NAME: &str = "Local\\DesktopMascot_STT_Recording";
pub const TTS_FALLBACK_MUTEX_NAME: &str = "Local\\DesktopMascot_TTS_Playback";
pub const MONOLOGUE_BUBBLE_MUTEX_NAME: &str = "Local\\DesktopMascot_Monologue_Bubble";

pub const STT_BLOCKED_MESSAGE: &str =
    "もう片方のマスコットが音声入力中です（終了後にもう一度お試しください）";

pub const DEFAULT_MONOLOGUE_COOLDOWN_MS: i64 = 45_000;
const MAX_MONOLOGUE_FUTURE_CLAMP_MS: i64 = 180_000;

pub fn instance_mutex_name(provider_key: &str) -> String {
    format!("Local\\DesktopMascot_Instance_{}", provider_key)
}

pub fn monologue_turn_file_path() -> PathBuf {
    std::env::temp_dir().join("desktop_mascot_monologue_turn.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MonologueTurnFile {
    provider: String,
    shown_at_epoch_ms: i64,
    expires_at_epoch_ms: i64,
}

/// 独り言吹き出しの共有クールダウン判定（純粋コア関数・テスト可能）。
/// - ファイル未存在: 許可して書き込む。
/// - JSON 破損／読取不可: 二重発話防止のため安全側（スキップ = false）へ倒しつつクールダウン後に自己復旧できるよう保護ファイルを再生成する。
/// - 他プロバイダが有効期限内（未来異常値は shown_at + 上限でクランプ、時計巻き戻し時は復旧）: スキップ（false）。
/// - 期限切れまたは同一プロバイダの更新: 許可して新ターンを書き込む。
pub fn evaluate_monologue_turn_file(
    path: &Path,
    provider_key: &str,
    now_ms: i64,
    display_ms: i64,
    cooldown_ms: i64,
) -> bool {
    let safe_display = display_ms.clamp(0, 120_000);
    let safe_cooldown = cooldown_ms.clamp(0, 120_000);

    if path.exists() {
        let Ok(raw) = fs::read_to_string(path) else {
            return false;
        };
        let Ok(parsed) = serde_json::from_str::<MonologueTurnFile>(&raw) else {
            // 破損時は安全側（今回の発話はスキップ = false）へ倒しつつ、
            // 永続ロックを防ぐためクールダウン付きの復旧レコードを書き戻す
            let recovery = MonologueTurnFile {
                provider: "__corrupt_recovery__".to_string(),
                shown_at_epoch_ms: now_ms,
                expires_at_epoch_ms: now_ms.saturating_add(safe_cooldown),
            };
            if let Ok(json) = serde_json::to_string(&recovery) {
                let _ = fs::write(path, json);
            }
            return false;
        };
        if parsed.provider != provider_key {
            // 壁時計が大幅に巻き戻された場合（shown_at が現在時刻より 5 秒以上未来）は永続停止を防ぎ再初期化を許可
            if parsed.shown_at_epoch_ms <= now_ms.saturating_add(5_000) {
                let max_exp_from_shown = parsed
                    .shown_at_epoch_ms
                    .saturating_add(MAX_MONOLOGUE_FUTURE_CLAMP_MS);
                let effective_exp = parsed.expires_at_epoch_ms.min(max_exp_from_shown);
                if now_ms < effective_exp {
                    return false;
                }
            }
        }
    }

    let next = MonologueTurnFile {
        provider: provider_key.to_string(),
        shown_at_epoch_ms: now_ms,
        expires_at_epoch_ms: now_ms.saturating_add(safe_display).saturating_add(safe_cooldown),
    };
    if let Ok(json) = serde_json::to_string(&next) {
        let _ = fs::write(path, json);
    }
    true
}

#[cfg(target_os = "windows")]
mod win_mutex {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, ReleaseMutex, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, FlashWindow, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    /// Win32 Named Mutex はスレッドアフィニティを持つ（取得したスレッド以外からの ReleaseMutex は
    /// ERROR_NOT_OWNER で失敗する）ため、長時間保持する Mutex は専用スレッド上で所有・解放を完結させる。
    pub struct OwnedMutexHandle {
        release_tx: Option<std::sync::mpsc::SyncSender<()>>,
        done_rx: Option<std::sync::mpsc::Receiver<()>>,
    }

    impl Drop for OwnedMutexHandle {
        fn drop(&mut self) {
            self.release_tx.take();
            if let Some(done) = self.done_rx.take() {
                let _ = done.recv_timeout(std::time::Duration::from_millis(500));
            }
        }
    }

    /// 同一スレッド内で即時に取得・解放する短期 Mutex ガード（スレッド移動不可）。
    pub struct ScopedMutexHandle {
        handle: HANDLE,
    }

    impl Drop for ScopedMutexHandle {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    let _ = ReleaseMutex(self.handle);
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    /// プロバイダ単一インスタンス用 Named Mutex を専用スレッド上で作成・取得する。
    /// 既に起動中なら既存ウィンドウを前面化（失敗時はタスクバー点滅）して None を返す。
    pub fn try_acquire_instance_mutex(
        mutex_name: &str,
        window_title: &str,
    ) -> Option<OwnedMutexHandle> {
        let wide_name = to_wide_null(mutex_name);
        let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<Result<bool, ()>>(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel::<()>(1);
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(1);

        let spawned = std::thread::Builder::new()
            .name("mascot-instance-mutex".to_string())
            .spawn(move || unsafe {
                let handle = CreateMutexW(std::ptr::null(), 1, wide_name.as_ptr());
                if handle.is_null() {
                    let _ = init_tx.send(Err(()));
                    return;
                }
                let err = GetLastError();
                if err == ERROR_ALREADY_EXISTS {
                    // 前プロセスが異常終了した残留 Mutex（WAIT_ABANDONED）か確認するため 0ms 待機を試行
                    let wait = WaitForSingleObject(handle, 0);
                    if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
                        let _ = CloseHandle(handle);
                        let _ = init_tx.send(Ok(false));
                        return;
                    }
                }
                let _ = init_tx.send(Ok(true));
                let _ = release_rx.recv();
                let _ = ReleaseMutex(handle);
                let _ = CloseHandle(handle);
                let _ = done_tx.send(());
            });

        if spawned.is_err() {
            return Some(OwnedMutexHandle {
                release_tx: None,
                done_rx: None,
            });
        }

        match init_rx.recv() {
            Ok(Ok(true)) => Some(OwnedMutexHandle {
                release_tx: Some(release_tx),
                done_rx: Some(done_rx),
            }),
            Ok(Ok(false)) => {
                bring_existing_window_to_front(window_title);
                None
            }
            _ => {
                // Mutex 生成自体に失敗した場合は起動を阻害しない
                Some(OwnedMutexHandle {
                    release_tx: None,
                    done_rx: None,
                })
            }
        }
    }

    pub fn bring_existing_window_to_front(window_title: &str) {
        let wide_title = to_wide_null(window_title);
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), wide_title.as_ptr());
            if hwnd.is_null() {
                return;
            }
            if IsIconic(hwnd) != 0 {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let fg_ok = SetForegroundWindow(hwnd);
            if fg_ok == 0 {
                // Windows のフォーカス制限で前面化できなかった場合はタスクバー点滅へフォールバック
                let _ = FlashWindow(hwnd, 1);
            }
        }
    }

    /// 長時間保持する汎用 Named Mutex を専用スレッド上で取得（別スレッドから安全に解放可能）。
    pub fn try_lock_named_mutex(mutex_name: &str, timeout_ms: u32) -> Option<OwnedMutexHandle> {
        let wide_name = to_wide_null(mutex_name);
        let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel::<()>(1);
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(1);

        let spawned = std::thread::Builder::new()
            .name("mascot-ipc-mutex".to_string())
            .spawn(move || unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, wide_name.as_ptr());
                if handle.is_null() {
                    let _ = init_tx.send(false);
                    return;
                }
                let wait = WaitForSingleObject(handle, timeout_ms);
                if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
                    let _ = init_tx.send(true);
                    let _ = release_rx.recv();
                    let _ = ReleaseMutex(handle);
                    let _ = CloseHandle(handle);
                    let _ = done_tx.send(());
                } else {
                    let _ = CloseHandle(handle);
                    let _ = init_tx.send(false);
                }
            });

        if spawned.is_err() {
            return None;
        }
        match init_rx.recv() {
            Ok(true) => Some(OwnedMutexHandle {
                release_tx: Some(release_tx),
                done_rx: Some(done_rx),
            }),
            _ => None,
        }
    }

    /// 同一スレッド内で即時解放する短期ロック（スレッド生成コストなし）。
    pub fn try_lock_scoped_named_mutex(mutex_name: &str, timeout_ms: u32) -> Option<ScopedMutexHandle> {
        let wide_name = to_wide_null(mutex_name);
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, wide_name.as_ptr());
            if handle.is_null() {
                return None;
            }
            let wait = WaitForSingleObject(handle, timeout_ms);
            if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
                Some(ScopedMutexHandle { handle })
            } else {
                let _ = CloseHandle(handle);
                None
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win_mutex {
    pub struct OwnedMutexHandle;
    pub struct ScopedMutexHandle;

    pub fn try_acquire_instance_mutex(
        _mutex_name: &str,
        _window_title: &str,
    ) -> Option<OwnedMutexHandle> {
        Some(OwnedMutexHandle)
    }

    pub fn try_lock_named_mutex(_mutex_name: &str, _timeout_ms: u32) -> Option<OwnedMutexHandle> {
        Some(OwnedMutexHandle)
    }

    pub fn try_lock_scoped_named_mutex(
        _mutex_name: &str,
        _timeout_ms: u32,
    ) -> Option<ScopedMutexHandle> {
        Some(ScopedMutexHandle)
    }
}

static INSTANCE_GUARD: OnceLock<Mutex<Option<win_mutex::OwnedMutexHandle>>> = OnceLock::new();
static STT_LOCK_GUARD: OnceLock<Mutex<Option<win_mutex::OwnedMutexHandle>>> = OnceLock::new();
static TTS_FALLBACK_GUARD: OnceLock<Mutex<Option<win_mutex::OwnedMutexHandle>>> = OnceLock::new();

/// プロバイダ単位の多重起動チェック。
/// 既に同一プロバイダが起動中であれば既存ウィンドウを前面化して false を返す。
pub fn ensure_single_instance_for_provider(provider_key: &str, window_title: &str) -> bool {
    let name = instance_mutex_name(provider_key);
    match win_mutex::try_acquire_instance_mutex(&name, window_title) {
        Some(handle) => {
            if let Ok(mut g) = INSTANCE_GUARD.get_or_init(|| Mutex::new(None)).lock() {
                *g = Some(handle);
            }
            true
        }
        None => false,
    }
}

/// STT 録音開始時のプロセス間排他取得（非ブロッキング 0ms）。
pub fn try_acquire_stt_recording_lock() -> Result<(), String> {
    let mut guard = STT_LOCK_GUARD
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|_| STT_BLOCKED_MESSAGE.to_string())?;
    if guard.is_some() {
        // 同一プロセス内での再入は許可
        return Ok(());
    }
    match win_mutex::try_lock_named_mutex(STT_RECORDING_MUTEX_NAME, 0) {
        Some(handle) => {
            *guard = Some(handle);
            Ok(())
        }
        None => Err(STT_BLOCKED_MESSAGE.to_string()),
    }
}

pub fn release_stt_recording_lock() {
    if let Ok(mut guard) = STT_LOCK_GUARD.get_or_init(|| Mutex::new(None)).lock() {
        *guard = None;
    }
}

/// 旧 LocalTTSBridge（404 フォールバック）向け TTS 再生ターン排他取得。
pub fn acquire_tts_fallback_lock(timeout_ms: u32) -> bool {
    let Ok(mut guard) = TTS_FALLBACK_GUARD.get_or_init(|| Mutex::new(None)).lock() else {
        return false;
    };
    if guard.is_some() {
        return true;
    }
    match win_mutex::try_lock_named_mutex(TTS_FALLBACK_MUTEX_NAME, timeout_ms) {
        Some(handle) => {
            *guard = Some(handle);
            true
        }
        None => false,
    }
}

pub fn release_tts_fallback_lock() {
    if let Ok(mut guard) = TTS_FALLBACK_GUARD.get_or_init(|| Mutex::new(None)).lock() {
        *guard = None;
    }
}

/// 独り言吹き出しの 45 秒共有クールダウン取得（Named Mutex 保護付き）。
pub fn try_claim_monologue_bubble_turn(
    provider_key: &str,
    display_ms: i64,
    cooldown_ms: Option<i64>,
) -> bool {
    let _mutex_guard = match win_mutex::try_lock_scoped_named_mutex(MONOLOGUE_BUBBLE_MUTEX_NAME, 250)
    {
        Some(h) => h,
        None => return false,
    };
    let now_ms = chrono::Utc::now().timestamp_millis();
    let cd = cooldown_ms.unwrap_or(DEFAULT_MONOLOGUE_COOLDOWN_MS);
    evaluate_monologue_turn_file(&monologue_turn_file_path(), provider_key, now_ms, display_ms, cd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn test_monologue_turn_file_lifecycle_corrupt_and_clock_clamp() {
        let path = std::env::temp_dir().join(format!("muse_monologue_test_{}.json", Uuid::new_v4()));
        let _ = fs::remove_file(&path);
        let t0 = 1_700_000_000_000i64;

        // 1. ファイル未存在 → 許可して記録
        assert!(evaluate_monologue_turn_file(&path, "muse", t0, 5_000, 45_000));
        assert!(path.exists());

        // 2. 他プロバイダが 30 秒後に発火しようとしても 50 秒期限内なのでスキップ
        assert!(!evaluate_monologue_turn_file(&path, "gemini", t0 + 30_000, 5_000, 45_000));

        // 3. 51 秒後（期限切れ）→ 他プロバイダ許可
        assert!(evaluate_monologue_turn_file(&path, "gemini", t0 + 51_000, 5_000, 45_000));

        // 4. ファイル破損時は安全側（スキップ = false）へ倒しつつクールダウン後に自己復旧する
        fs::write(&path, "{ broken json !!!").unwrap();
        assert!(!evaluate_monologue_turn_file(&path, "muse", t0 + 200_000, 5_000, 45_000));
        // クールダウン経過後は自己復旧して許可される
        assert!(evaluate_monologue_turn_file(&path, "muse", t0 + 246_000, 5_000, 45_000));

        // 5. 未来の異常な expires_at が書かれていても shown_at + 180秒上限でクランプされ永続ロックしないこと
        let bogus = MonologueTurnFile {
            provider: "gemini".to_string(),
            shown_at_epoch_ms: t0,
            expires_at_epoch_ms: t0 + 999_999_999_999,
        };
        fs::write(&path, serde_json::to_string(&bogus).unwrap()).unwrap();
        // shown_at + 100s (< 180s) はスキップ
        assert!(!evaluate_monologue_turn_file(&path, "muse", t0 + 100_000, 5_000, 45_000));
        // shown_at + 200s (> 180s 上限) は期限切れとして許可・正常化される
        assert!(evaluate_monologue_turn_file(&path, "muse", t0 + 200_000, 5_000, 45_000));

        // 6. 壁時計が大幅に巻き戻された場合（shown_at が大きく未来）も永続停止せず復旧すること
        let future_shown = MonologueTurnFile {
            provider: "gemini".to_string(),
            shown_at_epoch_ms: t0 + 500_000,
            expires_at_epoch_ms: t0 + 550_000,
        };
        fs::write(&path, serde_json::to_string(&future_shown).unwrap()).unwrap();
        assert!(evaluate_monologue_turn_file(&path, "muse", t0 + 250_000, 5_000, 45_000));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_named_mutex_cross_thread_acquire_and_release() {
        let name = format!("Local\\DesktopMascot_Test_{}", Uuid::new_v4());
        // スレッド A で取得し、メインスレッドで Drop（解放）しても別スレッドから再取得できること
        let name_clone = name.clone();
        let guard = std::thread::spawn(move || win_mutex::try_lock_named_mutex(&name_clone, 0))
            .join()
            .unwrap()
            .expect("initial lock should succeed");

        // 保持中は別スレッドから 0ms で取得できない
        let name_clone2 = name.clone();
        let contended = std::thread::spawn(move || win_mutex::try_lock_named_mutex(&name_clone2, 0))
            .join()
            .unwrap();
        assert!(contended.is_none());

        // 取得元とは別スレッド（メインスレッド）で解放
        drop(guard);

        // 解放後は別スレッドから即座に再取得できる（スレッドアフィニティ起因のデッドロックなし）
        let name_clone3 = name.clone();
        let reacquired =
            std::thread::spawn(move || win_mutex::try_lock_named_mutex(&name_clone3, 0))
                .join()
                .unwrap();
        assert!(reacquired.is_some());
    }

    #[test]
    fn test_instance_mutex_name_format() {
        assert_eq!(instance_mutex_name("muse"), "Local\\DesktopMascot_Instance_muse");
        assert_eq!(instance_mutex_name("gemini"), "Local\\DesktopMascot_Instance_gemini");
    }
}
