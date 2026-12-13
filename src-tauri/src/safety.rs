use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const MCP_MIN_INTERVAL_SECS: i64 = 10;
pub const MCP_MAX_PER_MINUTE: usize = 3;
pub const MCP_MAX_PER_HOUR: usize = 30;

pub const WAKE_MIN_INTERVAL_SECS: i64 = 3600;
pub const WAKE_MAX_PER_DAY: usize = 6;

pub const CHALLENGE_MCP_ERROR_PREFIX: &str = "[CHALLENGE_BLOCKED / DO_NOT_RETRY]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendChannel {
    /// 人間がマスコット UI から直接操作した送信（レート制限対象外）
    Manual,
    /// MCP サーバー経由の自動送信（リトライ含む）
    Mcp,
    /// ライブつぶやきウェイク等の自動送信（リトライ含む）
    AutoWake,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitRejection {
    pub retry_after_secs: i64,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedRateState {
    #[serde(default)]
    mcp_timestamps_epoch: Vec<i64>,
    #[serde(default)]
    wake_timestamps_epoch: Vec<i64>,
}

pub struct SendRateLimiter {
    state_path: Option<PathBuf>,
    state: PersistedRateState,
}

impl SendRateLimiter {
    pub fn new(state_path: Option<PathBuf>) -> Self {
        let mut loaded = PersistedRateState::default();
        let mut corrupted = false;
        if let Some(ref p) = state_path {
            if let Ok(raw) = fs::read_to_string(p) {
                match serde_json::from_str::<PersistedRateState>(&raw) {
                    Ok(parsed) => loaded = parsed,
                    Err(_) => {
                        corrupted = true;
                        let now = chrono::Utc::now().timestamp();
                        // 破損時は安全側へ倒す（直前に1件送信済み扱いにして最低10秒クールダウンを確保）
                        loaded.mcp_timestamps_epoch.push(now);
                    }
                }
            }
        }
        let me = Self {
            state_path,
            state: loaded,
        };
        if corrupted {
            me.persist();
        }
        me
    }

    /// 永続化パスを紐付ける。破損ファイルを検知して安全側リカバリした場合は `true` を返す。
    pub fn bind_path_if_unset(&mut self, path: PathBuf) -> bool {
        if self.state_path.is_some() {
            return false;
        }
        let mut corrupted = false;
        if let Ok(raw) = fs::read_to_string(&path) {
            match serde_json::from_str::<PersistedRateState>(&raw) {
                Ok(parsed) => {
                    // 既存のインメモリ履歴とマージ
                    self.state
                        .mcp_timestamps_epoch
                        .extend(parsed.mcp_timestamps_epoch);
                    self.state
                        .wake_timestamps_epoch
                        .extend(parsed.wake_timestamps_epoch);
                    self.state.mcp_timestamps_epoch.sort_unstable();
                    self.state.wake_timestamps_epoch.sort_unstable();
                }
                Err(_) => {
                    corrupted = true;
                    let now = chrono::Utc::now().timestamp();
                    self.state.mcp_timestamps_epoch.push(now);
                    self.state.mcp_timestamps_epoch.sort_unstable();
                }
            }
        }
        self.state_path = Some(path);
        if corrupted {
            self.persist();
        }
        corrupted
    }

    fn persist(&self) {
        let Some(ref path) = self.state_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.state) {
            // クラッシュ時の torn write を防ぐため一時ファイルへ書き込み後に原子リネーム
            let tmp_path = path.with_extension("json.tmp");
            if fs::write(&tmp_path, &json).is_ok() {
                if fs::rename(&tmp_path, path).is_err() {
                    let _ = fs::write(path, &json);
                    let _ = fs::remove_file(&tmp_path);
                }
            }
        }
    }

    /// 壁時計巻き戻し（NTP 補正・手動時刻変更）による未来タイムスタンプ異常値を現在時刻へクランプする。
    fn clamp_and_prune(timestamps: &mut Vec<i64>, now_epoch: i64, window_secs: i64) {
        for ts in timestamps.iter_mut() {
            if *ts > now_epoch {
                *ts = now_epoch;
            }
        }
        let cutoff = now_epoch.saturating_sub(window_secs);
        timestamps.retain(|&ts| ts > cutoff);
        timestamps.sort_unstable();
    }

    /// 暴走防止のための共通送信レート制限判定。
    /// 注意: ボット検知回避のための擬態（ランダム遅延等）は一切行わない。
    pub fn check_and_record_at(
        &mut self,
        channel: SendChannel,
        now_epoch: i64,
    ) -> Result<(), RateLimitRejection> {
        match channel {
            SendChannel::Manual => Ok(()),
            SendChannel::Mcp => {
                Self::clamp_and_prune(&mut self.state.mcp_timestamps_epoch, now_epoch, 3600);

                // 1. 最小送信間隔 (10秒)
                if let Some(&last_ts) = self.state.mcp_timestamps_epoch.last() {
                    let elapsed = now_epoch.saturating_sub(last_ts);
                    if elapsed < MCP_MIN_INTERVAL_SECS {
                        let wait = (MCP_MIN_INTERVAL_SECS - elapsed).max(1);
                        return Err(RateLimitRejection {
                            retry_after_secs: wait,
                            reason: format!(
                                "MCP 送信レート上限（最小間隔 {} 秒）により送信を抑止しました。{} 秒後に再試行してください。",
                                MCP_MIN_INTERVAL_SECS, wait
                            ),
                        });
                    }
                }

                // 2. 1分あたり上限 (最大3件)
                let min_cutoff = now_epoch.saturating_sub(60);
                let in_last_min: Vec<i64> = self
                    .state
                    .mcp_timestamps_epoch
                    .iter()
                    .copied()
                    .filter(|&ts| ts > min_cutoff)
                    .collect();
                if in_last_min.len() >= MCP_MAX_PER_MINUTE {
                    let oldest_in_min = in_last_min[0];
                    let wait = (60 - now_epoch.saturating_sub(oldest_in_min)).max(1);
                    return Err(RateLimitRejection {
                        retry_after_secs: wait,
                        reason: format!(
                            "MCP 送信レート上限（1分あたり最大 {} 件）に達したため送信を抑止しました。{} 秒後に再試行してください。",
                            MCP_MAX_PER_MINUTE, wait
                        ),
                    });
                }

                // 3. 1時間あたり上限 (最大30件)
                if self.state.mcp_timestamps_epoch.len() >= MCP_MAX_PER_HOUR {
                    let oldest_in_hour = self.state.mcp_timestamps_epoch[0];
                    let wait = (3600 - now_epoch.saturating_sub(oldest_in_hour)).max(1);
                    return Err(RateLimitRejection {
                        retry_after_secs: wait,
                        reason: format!(
                            "MCP 送信レート上限（1時間あたり最大 {} 件）に達したため送信を抑止しました。{} 秒後に再試行してください。",
                            MCP_MAX_PER_HOUR, wait
                        ),
                    });
                }

                self.state.mcp_timestamps_epoch.push(now_epoch);
                self.persist();
                Ok(())
            }
            SendChannel::AutoWake => {
                Self::clamp_and_prune(&mut self.state.wake_timestamps_epoch, now_epoch, 86400);

                if let Some(&last_ts) = self.state.wake_timestamps_epoch.last() {
                    let elapsed = now_epoch.saturating_sub(last_ts);
                    if elapsed < WAKE_MIN_INTERVAL_SECS {
                        let wait = (WAKE_MIN_INTERVAL_SECS - elapsed).max(1);
                        return Err(RateLimitRejection {
                            retry_after_secs: wait,
                            reason: format!(
                                "自動ウェイク送信の最小間隔（60分）未満のためスキップしました（残り {} 秒）。",
                                wait
                            ),
                        });
                    }
                }

                if self.state.wake_timestamps_epoch.len() >= WAKE_MAX_PER_DAY {
                    let oldest = self.state.wake_timestamps_epoch[0];
                    let wait = (86400 - now_epoch.saturating_sub(oldest)).max(1);
                    return Err(RateLimitRejection {
                        retry_after_secs: wait,
                        reason: format!(
                            "自動ウェイク送信の1日上限（最大 {} 回）に達したためスキップしました（残り {} 秒）。",
                            WAKE_MAX_PER_DAY, wait
                        ),
                    });
                }

                self.state.wake_timestamps_epoch.push(now_epoch);
                self.persist();
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChallengeState {
    pub blocked: bool,
    pub kind: String,
    pub reason: String,
    pub url: String,
    pub matched_selector: String,
    pub detected_at: Option<String>,
    /// 発火由来: "automation"（既定・自動再開絶対禁止）または "manual_login"（初回手動ログイン中 2FA のみ完了後自動解除可）
    #[serde(default)]
    pub origin: String,
}

impl Default for ChallengeState {
    fn default() -> Self {
        Self {
            blocked: false,
            kind: "none".to_string(),
            reason: String::new(),
            url: String::new(),
            matched_selector: String::new(),
            detected_at: None,
            origin: String::new(),
        }
    }
}

impl ChallengeState {
    pub fn format_mcp_error(&self) -> String {
        let kind_label = if self.kind.is_empty() || self.kind == "none" {
            "challenge"
        } else {
            self.kind.as_str()
        };
        let reason = if self.reason.is_empty() {
            "確認画面（CAPTCHA / 本人確認等）を検知しました"
        } else {
            self.reason.as_str()
        };
        format!(
            "{} {}（種別: {}）。自動送信および連携を停止しています。クライアントから自動的に再試行しないでください。利用者本人がセッション画面で手動対応後、マスコット側で「確認完了・連携を再開」を実行してください。",
            CHALLENGE_MCP_ERROR_PREFIX, reason, kind_label
        )
    }
}

pub struct ChallengeGate {
    state_path: Option<PathBuf>,
    state: ChallengeState,
}

impl ChallengeGate {
    pub fn new() -> Self {
        Self::with_path(None)
    }

    pub fn with_path(state_path: Option<PathBuf>) -> Self {
        let mut loaded = ChallengeState::default();
        if let Some(ref p) = state_path {
            if let Ok(raw) = fs::read_to_string(p) {
                if let Ok(parsed) = serde_json::from_str::<ChallengeState>(&raw) {
                    if parsed.blocked {
                        loaded = parsed;
                        if loaded.origin.is_empty() {
                            loaded.origin = "automation".to_string();
                        }
                    }
                }
            }
        }
        Self {
            state_path,
            state: loaded,
        }
    }

    pub fn bind_path_if_unset(&mut self, path: PathBuf) -> ChallengeState {
        if self.state_path.is_some() {
            return self.state.clone();
        }
        if !self.state.blocked {
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Ok(parsed) = serde_json::from_str::<ChallengeState>(&raw) {
                    if parsed.blocked {
                        let mut restored = parsed;
                        if restored.origin.is_empty() {
                            restored.origin = "automation".to_string();
                        }
                        self.state = restored;
                    }
                }
            }
        }
        self.state_path = Some(path);
        if self.state.blocked && self.state.origin != "manual_login" {
            self.persist();
        }
        self.state.clone()
    }

    fn persist(&self) {
        let Some(ref path) = self.state_path else {
            return;
        };
        if !self.state.blocked || self.state.origin == "manual_login" {
            let _ = fs::remove_file(path);
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.state) {
            let tmp_path = path.with_extension("json.tmp");
            if fs::write(&tmp_path, &json).is_ok() {
                if fs::rename(&tmp_path, path).is_err() {
                    let _ = fs::write(path, &json);
                    let _ = fs::remove_file(&tmp_path);
                }
            }
        }
    }

    pub fn is_blocked(&self) -> bool {
        self.state.blocked
    }

    pub fn status(&self) -> ChallengeState {
        self.state.clone()
    }

    /// チャレンジを検知した際に停止状態へ遷移させる（自動化由来の自動再開は絶対にしない）。
    /// 状態が Normal -> Blocked へ新規遷移した場合、または種別・理由が更新された場合 true を返す。
    #[allow(dead_code)]
    pub fn trip(
        &mut self,
        kind: &str,
        reason: &str,
        url: &str,
        matched_selector: &str,
    ) -> bool {
        self.trip_with_origin(kind, reason, url, matched_selector, "automation")
    }

    /// 発火由来（"automation" / "manual_login"）を明示して停止状態へ遷移させる。
    /// 既に "automation" 由来で停止中の場合、"manual_login" へ格下げはしない（Fail-Safe 維持）。
    pub fn trip_with_origin(
        &mut self,
        kind: &str,
        reason: &str,
        url: &str,
        matched_selector: &str,
        origin: &str,
    ) -> bool {
        let was_blocked = self.state.blocked;
        let effective_origin = if was_blocked && self.state.origin != "manual_login" {
            "automation"
        } else if origin == "manual_login" {
            "manual_login"
        } else {
            "automation"
        };
        let same_sig = was_blocked
            && self.state.kind == kind
            && self.state.reason == reason
            && self.state.url == url
            && self.state.origin == effective_origin;
        self.state = ChallengeState {
            blocked: true,
            kind: if kind.trim().is_empty() {
                "bot_check".to_string()
            } else {
                kind.trim().to_string()
            },
            reason: reason.trim().to_string(),
            url: url.trim().to_string(),
            matched_selector: matched_selector.trim().to_string(),
            detected_at: Some(Local::now().format("%Y-%m-%d %H:%M:%S").to_string()),
            origin: effective_origin.to_string(),
        };
        self.persist();
        !same_sig
    }

    /// 手動ログイン中の 2FA 通過に伴う解除のみを許可する（自動化由来の停止は絶対に解除しない）。
    pub fn clear_if_manual_login_origin(&mut self) -> bool {
        if !self.state.blocked || self.state.origin != "manual_login" {
            return false;
        }
        self.state = ChallengeState::default();
        self.persist();
        true
    }

    /// 利用者の明示的な再開操作かつ正常画面・ログイン維持確認後のみ解除する。
    pub fn clear(&mut self) -> bool {
        if !self.state.blocked {
            return false;
        }
        self.state = ChallengeState::default();
        self.persist();
        true
    }
}

static RATE_LIMITER: OnceLock<Mutex<SendRateLimiter>> = OnceLock::new();
static CHALLENGE_GATE: OnceLock<Mutex<ChallengeGate>> = OnceLock::new();

/// 永続化ファイルを初期化する。破損JSONを検知し安全側へ復旧した場合は true を返す。
pub fn init_rate_limiter_path(data_dir: &Path) -> bool {
    let path = data_dir.join("rate_limiter_state.json");
    if let Ok(mut guard) = RATE_LIMITER
        .get_or_init(|| Mutex::new(SendRateLimiter::new(None)))
        .lock()
    {
        return guard.bind_path_if_unset(path);
    }
    false
}

pub fn check_and_record_send(channel: SendChannel) -> Result<(), RateLimitRejection> {
    let now = chrono::Utc::now().timestamp();
    let mut guard = RATE_LIMITER
        .get_or_init(|| Mutex::new(SendRateLimiter::new(None)))
        .lock()
        .map_err(|_| RateLimitRejection {
            retry_after_secs: 1,
            reason: "送信レートリミッターのロック取得に失敗しました。".to_string(),
        })?;
    guard.check_and_record_at(channel, now)
}

/// ChallengeGate の永続化ファイル（`<data_dir>/challenge_gate_state.json`）を初期化・復元する。
/// プロセス再起動をまたいでも自動化由来の停止状態を維持する。
pub fn init_challenge_gate_path(data_dir: &Path) -> ChallengeState {
    let path = data_dir.join("challenge_gate_state.json");
    if let Ok(mut guard) = CHALLENGE_GATE
        .get_or_init(|| Mutex::new(ChallengeGate::new()))
        .lock()
    {
        return guard.bind_path_if_unset(path);
    }
    ChallengeState::default()
}

pub fn challenge_gate_status() -> ChallengeState {
    CHALLENGE_GATE
        .get_or_init(|| Mutex::new(ChallengeGate::new()))
        .lock()
        .map(|g| g.status())
        .unwrap_or_default()
}

pub fn is_challenge_blocked() -> bool {
    CHALLENGE_GATE
        .get_or_init(|| Mutex::new(ChallengeGate::new()))
        .lock()
        .map(|g| g.is_blocked())
        .unwrap_or(false)
}

#[allow(dead_code)]
pub fn trip_challenge_gate(kind: &str, reason: &str, url: &str, matched_selector: &str) -> (bool, ChallengeState) {
    trip_challenge_gate_with_origin(kind, reason, url, matched_selector, "automation")
}

pub fn trip_challenge_gate_with_origin(
    kind: &str,
    reason: &str,
    url: &str,
    matched_selector: &str,
    origin: &str,
) -> (bool, ChallengeState) {
    if let Ok(mut guard) = CHALLENGE_GATE
        .get_or_init(|| Mutex::new(ChallengeGate::new()))
        .lock()
    {
        let changed = guard.trip_with_origin(kind, reason, url, matched_selector, origin);
        return (changed, guard.status());
    }
    (false, ChallengeState::default())
}

pub fn clear_challenge_if_manual_login_origin() -> (bool, ChallengeState) {
    if let Ok(mut guard) = CHALLENGE_GATE
        .get_or_init(|| Mutex::new(ChallengeGate::new()))
        .lock()
    {
        let changed = guard.clear_if_manual_login_origin();
        return (changed, guard.status());
    }
    (false, ChallengeState::default())
}

pub fn clear_challenge_gate() -> (bool, ChallengeState) {
    if let Ok(mut guard) = CHALLENGE_GATE
        .get_or_init(|| Mutex::new(ChallengeGate::new()))
        .lock()
    {
        let changed = guard.clear();
        return (changed, guard.status());
    }
    (false, ChallengeState::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn test_rate_limiter_mcp_boundaries_and_manual_exemption() {
        let mut rl = SendRateLimiter::new(None);
        let t0 = 1_700_000_000i64;

        // 1件目 OK
        assert!(rl.check_and_record_at(SendChannel::Mcp, t0).is_ok());

        // 9秒後は最小間隔 10 秒違反で拒否
        let err_9s = rl.check_and_record_at(SendChannel::Mcp, t0 + 9).unwrap_err();
        assert_eq!(err_9s.retry_after_secs, 1);

        // 手動送信は直後でも一切制限されず、MCP 枠も消費しない
        for i in 0..10 {
            assert!(rl.check_and_record_at(SendChannel::Manual, t0 + i).is_ok());
        }

        // 10秒後は 2件目 OK、20秒後は 3件目 OK
        assert!(rl.check_and_record_at(SendChannel::Mcp, t0 + 10).is_ok());
        assert!(rl.check_and_record_at(SendChannel::Mcp, t0 + 20).is_ok());

        // 30秒後は最小間隔は満たすが 1分あたり最大3件上限で拒否
        let err_min = rl.check_and_record_at(SendChannel::Mcp, t0 + 30).unwrap_err();
        assert_eq!(err_min.retry_after_secs, 30);

        // 60秒後（t0 + 60）は t0 が 1分窓から抜けるため 4件目 OK
        assert!(rl.check_and_record_at(SendChannel::Mcp, t0 + 60).is_ok());

        // 1時間30件上限の検証（すでに 4件記録済み。あと26件を 20秒以上間隔で記録）
        let mut cursor = t0 + 120;
        for _ in 0..26 {
            assert!(rl.check_and_record_at(SendChannel::Mcp, cursor).is_ok());
            cursor += 25;
        }
        // 合計30件に到達 → 次の送信は1時間上限で拒否
        let err_hr = rl.check_and_record_at(SendChannel::Mcp, cursor + 120).unwrap_err();
        assert!(err_hr.retry_after_secs > 0);
        assert!(err_hr.reason.contains("1時間あたり最大 30 件"));

        // 手動送信は1時間上限到達中でも常に許可
        assert!(rl.check_and_record_at(SendChannel::Manual, cursor + 120).is_ok());
    }

    #[test]
    fn test_rate_limiter_persistence_and_clock_rollback_clamp() {
        let tmp_file = std::env::temp_dir().join(format!("muse_rl_{}.json", Uuid::new_v4()));
        let t0 = 1_700_000_000i64;

        {
            let mut rl1 = SendRateLimiter::new(Some(tmp_file.clone()));
            assert!(rl1.check_and_record_at(SendChannel::Mcp, t0).is_ok());
            assert!(rl1.check_and_record_at(SendChannel::Mcp, t0 + 12).is_ok());
            assert!(rl1.check_and_record_at(SendChannel::Mcp, t0 + 24).is_ok());
        }

        // プロセス再起動を模擬して別インスタンスで読み込み → 3件カウントが引き継がれること
        {
            let mut rl2 = SendRateLimiter::new(Some(tmp_file.clone()));
            assert!(rl2.check_and_record_at(SendChannel::Mcp, t0 + 36).is_err());

            // 時計が過去（t0 - 100）に巻き戻っても未来値がクランプされパニックせず上限維持
            assert!(rl2.check_and_record_at(SendChannel::Mcp, t0 - 100).is_err());
        }

        let _ = fs::remove_file(&tmp_file);
    }

    #[test]
    fn test_rate_limiter_autowake_guard() {
        let mut rl = SendRateLimiter::new(None);
        let t0 = 1_700_000_000i64;

        for i in 0..WAKE_MAX_PER_DAY {
            assert!(rl
                .check_and_record_at(SendChannel::AutoWake, t0 + (i as i64) * 3600)
                .is_ok());
        }
        // 60分未満は拒否
        assert!(rl
            .check_and_record_at(SendChannel::AutoWake, t0 + 5 * 3600 + 1800)
            .is_err());
        // 60分後でも1日6回上限で拒否
        let err_day = rl
            .check_and_record_at(SendChannel::AutoWake, t0 + 6 * 3600)
            .unwrap_err();
        assert!(err_day.reason.contains("1日上限"));
    }

    #[test]
    fn test_challenge_gate_state_machine_and_mcp_error_format() {
        let mut gate = ChallengeGate::new();
        assert!(!gate.is_blocked());

        // Normal -> Blocked
        assert!(gate.trip(
            "captcha",
            "reCAPTCHA iframe を検知しました",
            "https://muse.ai/challenge",
            "iframe[src*='recaptcha']"
        ));
        assert!(gate.is_blocked());

        // 同一シグナルの再検知は changed=false、ブロック維持
        assert!(!gate.trip(
            "captcha",
            "reCAPTCHA iframe を検知しました",
            "https://muse.ai/challenge",
            "iframe[src*='recaptcha']"
        ));
        assert!(gate.is_blocked());

        // MCP エラーに DO_NOT_RETRY プレフィックスが含まれること
        let mcp_err = gate.status().format_mcp_error();
        assert!(mcp_err.starts_with(CHALLENGE_MCP_ERROR_PREFIX));
        assert!(mcp_err.contains("再試行しないでください"));

        // 明示解除のみ Normal へ復帰
        assert!(gate.clear());
        assert!(!gate.is_blocked());
        assert!(!gate.clear());

        // 自動化由来の停止は clear_if_manual_login_origin で絶対に解除されない
        gate.trip_with_origin("captcha", "test", "https://google.com/sorry", "url:/sorry", "automation");
        assert!(!gate.clear_if_manual_login_origin());
        assert!(gate.is_blocked());
        // manual_login での再発火でも automation 由来から格下げされない
        gate.trip_with_origin("mfa", "2fa", "https://accounts.google.com/v3/signin/challenge/totp", "url:totp", "manual_login");
        assert!(!gate.clear_if_manual_login_origin());
        assert!(gate.clear());

        // 手動ログイン由来の 2FA のみ clear_if_manual_login_origin で解除できる
        gate.trip_with_origin("mfa", "2fa", "https://accounts.google.com/v3/signin/challenge/totp", "url:totp", "manual_login");
        assert!(gate.clear_if_manual_login_origin());
        assert!(!gate.is_blocked());
    }

    #[test]
    fn test_challenge_gate_persists_automation_block_across_restart() {
        let tmp_file = std::env::temp_dir().join(format!(
            "muse_challenge_gate_test_{}.json",
            Uuid::new_v4()
        ));
        let _ = fs::remove_file(&tmp_file);

        // 1. automation 由来の停止は永続化され、再起動相当の新インスタンスでも blocked を維持する
        {
            let mut g1 = ChallengeGate::with_path(Some(tmp_file.clone()));
            g1.trip_with_origin(
                "bot_check",
                "Google /sorry を検知しました",
                "https://www.google.com/sorry",
                "url:/sorry",
                "automation",
            );
            assert!(tmp_file.exists());
        }
        {
            let mut g2 = ChallengeGate::with_path(Some(tmp_file.clone()));
            assert!(g2.is_blocked());
            assert_eq!(g2.status().origin, "automation");
            assert!(!g2.clear_if_manual_login_origin());
            assert!(g2.clear());
            assert!(!tmp_file.exists());
        }

        // 2. manual_login 由来の一時 2FA は永続ファイルへ書かない
        {
            let mut g3 = ChallengeGate::with_path(Some(tmp_file.clone()));
            g3.trip_with_origin(
                "mfa",
                "2FA",
                "https://accounts.google.com/v3/signin/challenge/totp",
                "url:totp",
                "manual_login",
            );
            assert!(!tmp_file.exists());
        }
        let _ = fs::remove_file(&tmp_file);
    }

    #[test]
    fn test_rate_limiter_corrupt_json_failsafe_and_atomic_write() {
        let tmp_file = std::env::temp_dir().join(format!(
            "muse_rate_limiter_corrupt_{}.json",
            Uuid::new_v4()
        ));
        fs::write(&tmp_file, "{ broken json !!!").unwrap();

        let mut rl = SendRateLimiter::new(None);
        let recovered = rl.bind_path_if_unset(tmp_file.clone());
        assert!(recovered, "corrupt JSON should trigger fail-safe recovery");

        // 破損復旧直後は直前に1件送信済み扱いとなるため、即時送信は10秒クールダウンで拒否される
        let now = chrono::Utc::now().timestamp();
        assert!(rl.check_and_record_at(SendChannel::Mcp, now).is_err());
        // 15秒後なら許可され、原子更新で正常な JSON が書き込まれる（.tmp ゴミが残らない）
        assert!(rl.check_and_record_at(SendChannel::Mcp, now + 15).is_ok());
        assert!(!tmp_file.with_extension("json.tmp").exists());
        let raw = fs::read_to_string(&tmp_file).unwrap();
        assert!(serde_json::from_str::<PersistedRateState>(&raw).is_ok());

        let _ = fs::remove_file(&tmp_file);
    }
}
