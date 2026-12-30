//! AI on Stage 公式連携ブリッジ（Issue #145）。
//!
//! 境界原則：
//! - 公開プロフィール・立ち絵/感情/口パク画像・合成済み WAV 音声のみを MCP 経由で提供する。
//! - 認証トークン・API キー・参照音声ファイル本体・私的設定は一切外へ出さない。
//! - 設定画面で `stage_bridge_enabled == true` を明示的に有効化した時のみツールを公開する（既定 OFF）。

use crate::{
    collect_avatar_dirs, fetch_tts_audio_bytes_with_options, get_writable_avatar_dir,
    load_config_internal, load_plugin_configs_from_dirs, mcp_server, provider,
    resolve_request_voice, speech_core, speech_host, validate_tts_endpoint_url, TtsRequestOptions,
};
use base64::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tokio::sync::Semaphore;

pub const STAGE_PROTOCOL_VERSION: &str = "0.1";
pub const STAGE_MANIFEST_VERSION: &str = "0.1";
pub const MAX_STAGE_AVATAR_BYTES: usize = 2 * 1024 * 1024; // 2 MB
pub const MAX_STAGE_AVATAR_WIDTH: u32 = 2048;
pub const MAX_STAGE_AVATAR_HEIGHT: u32 = 2048;
pub const MAX_STAGE_AVATAR_PIXELS: u64 = 4_194_304; // 4 MP
pub const MAX_STAGE_AVATAR_FRAMES: usize = 32;

pub const MAX_STAGE_RENDER_TEXT_CHARS: usize = 500;
pub const MAX_STAGE_RENDER_DURATION_SECS: u64 = 30;
pub const MAX_STAGE_RENDER_AUDIO_BYTES: usize = 10 * 1024 * 1024; // 10 MB
pub const STAGE_RENDER_TIMEOUT_SECS: u64 = 20;
const STAGE_RENDER_MIN_INTERVAL_MS: u64 = 500;
const STAGE_RENDER_WINDOW_SECS: u64 = 60;
const STAGE_RENDER_MAX_PER_WINDOW: usize = 20;

pub const DEFAULT_STAGE_LEASE_TTL_SECS: u64 = 45;
pub const MIN_STAGE_LEASE_TTL_SECS: u64 = 15;
pub const MAX_STAGE_LEASE_TTL_SECS: u64 = 120;

// ==========================================
// 舞台参加リース管理（単体マスコット非表示・吹き出し/TTS抑止・TTL自動復帰）
// ==========================================

#[derive(Debug, Clone)]
struct ActiveStageLease {
    lease_id: String,
    stage_name: String,
    expires_at: Instant,
    was_main_visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageParticipationResponse {
    pub active: bool,
    pub lease_id: Option<String>,
    pub expires_in_secs: u64,
    pub mascot_hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Default)]
pub struct StageParticipationManager {
    active: Option<ActiveStageLease>,
}

impl StageParticipationManager {
    pub fn is_active(&self, now: Instant) -> bool {
        self.active
            .as_ref()
            .map(|l| now < l.expires_at)
            .unwrap_or(false)
    }

    pub fn active_stage_name(&self) -> Option<&str> {
        self.active.as_ref().map(|l| l.stage_name.as_str())
    }

    pub fn enter(
        &mut self,
        now: Instant,
        stage_name: &str,
        ttl_secs: u64,
        current_main_visible: bool,
    ) -> (StageParticipationResponse, bool) {
        let clamped_ttl = ttl_secs.clamp(MIN_STAGE_LEASE_TTL_SECS, MAX_STAGE_LEASE_TTL_SECS);
        let safe_stage: String = stage_name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        let stage_label = if safe_stage.is_empty() {
            "AI on Stage".to_string()
        } else {
            safe_stage
        };

        // 既に参加中の場合は元の可視状態を保持して上書き事故を防ぐ
        let was_main_visible = self
            .active
            .as_ref()
            .map(|l| l.was_main_visible)
            .unwrap_or(current_main_visible);
        let newly_entered = self.active.is_none();
        let lease_id = format!("lease_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);

        self.active = Some(ActiveStageLease {
            lease_id: lease_id.clone(),
            stage_name: stage_label,
            expires_at: now + Duration::from_secs(clamped_ttl),
            was_main_visible,
        });

        (
            StageParticipationResponse {
                active: true,
                lease_id: Some(lease_id),
                expires_in_secs: clamped_ttl,
                mascot_hidden: true,
                reason: None,
            },
            newly_entered,
        )
    }

    pub fn renew(
        &mut self,
        now: Instant,
        lease_id: &str,
        ttl_secs: u64,
    ) -> Result<StageParticipationResponse, String> {
        let clamped_ttl = ttl_secs.clamp(MIN_STAGE_LEASE_TTL_SECS, MAX_STAGE_LEASE_TTL_SECS);
        let Some(ref mut lease) = self.active else {
            return Err("アクティブな舞台参加リースがありません（再 enter が必要です）".to_string());
        };
        if lease.lease_id != lease_id {
            return Err("lease_id が一致しません（別セッションまたは失効済みです）".to_string());
        }
        if now >= lease.expires_at {
            self.active = None;
            return Err("舞台参加リースは期限切れです（再 enter が必要です）".to_string());
        }
        lease.expires_at = now + Duration::from_secs(clamped_ttl);
        Ok(StageParticipationResponse {
            active: true,
            lease_id: Some(lease.lease_id.clone()),
            expires_in_secs: clamped_ttl,
            mascot_hidden: true,
            reason: None,
        })
    }

    /// リース解除。`lease_id_opt == Some(id)` の場合は一致するリースのみ解放する（旧リースの遅延 leave による誤復帰防止）。
    /// 戻り値: `(response, exited, should_restore_window)`
    pub fn leave(
        &mut self,
        lease_id_opt: Option<&str>,
        reason: &str,
    ) -> (StageParticipationResponse, bool, bool) {
        let Some(ref cur) = self.active else {
            return (
                StageParticipationResponse {
                    active: false,
                    lease_id: None,
                    expires_in_secs: 0,
                    mascot_hidden: false,
                    reason: Some(reason.to_string()),
                },
                false,
                false,
            );
        };
        if let Some(req_id) = lease_id_opt {
            if !req_id.trim().is_empty() && cur.lease_id != req_id.trim() {
                return (
                    StageParticipationResponse {
                        active: true,
                        lease_id: Some(cur.lease_id.clone()),
                        expires_in_secs: cur
                            .expires_at
                            .saturating_duration_since(Instant::now())
                            .as_secs(),
                        mascot_hidden: true,
                        reason: Some("stale_lease_ignored".to_string()),
                    },
                    false,
                    false,
                );
            }
        }
        let taken = self.active.take().unwrap();
        (
            StageParticipationResponse {
                active: false,
                lease_id: None,
                expires_in_secs: 0,
                mascot_hidden: false,
                reason: Some(reason.to_string()),
            },
            true,
            taken.was_main_visible,
        )
    }

    pub fn expire_if_needed(&mut self, now: Instant) -> Option<bool> {
        let expired = self
            .active
            .as_ref()
            .map(|l| now >= l.expires_at)
            .unwrap_or(false);
        if expired {
            let taken = self.active.take().unwrap();
            return Some(taken.was_main_visible);
        }
        None
    }
}

static STAGE_PARTICIPATION: OnceLock<Mutex<StageParticipationManager>> = OnceLock::new();
static STAGE_WATCHDOG_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn stage_participation_mutex() -> &'static Mutex<StageParticipationManager> {
    STAGE_PARTICIPATION.get_or_init(|| Mutex::new(StageParticipationManager::default()))
}

pub fn is_stage_participating() -> bool {
    stage_participation_mutex()
        .lock()
        .map(|m| m.is_active(Instant::now()))
        .unwrap_or(false)
}

pub(crate) fn active_stage_lease_id() -> Option<String> {
    stage_participation_mutex().lock().ok()?.active.as_ref()
        .filter(|lease| lease.expires_at > Instant::now())
        .map(|lease| lease.lease_id.clone())
}

fn ensure_stage_watchdog_started(app: AppHandle) {
    if STAGE_WATCHDOG_RUNNING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tick.tick().await;
            let (expired_restore, still_active) = {
                let Ok(mut mgr) = stage_participation_mutex().lock() else {
                    break;
                };
                let now = Instant::now();
                let exp = mgr.expire_if_needed(now);
                (exp, mgr.is_active(now))
            };
            if let Some(should_restore) = expired_restore {
                apply_stage_exit_side_effects(&app, should_restore, "lease_ttl_expired");
            }
            if !still_active {
                STAGE_WATCHDOG_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
                break;
            }
        }
    });
}

fn apply_stage_exit_side_effects(app: &AppHandle, should_restore_window: bool, reason: &str) {
    use tauri::Emitter;
    // 舞台参加リース終了（明示離脱・TTL失効・強制復帰）と連動して短命トークンを即時破棄する
    clear_stage_drop_pairing_memory();
    let _ = app.emit(
        "stage-participation-changed",
        json!({ "active": false, "reason": reason }),
    );
    if should_restore_window {
        if let Some(main_win) = app.get_webview_window("main") {
            let _ = main_win.unminimize();
            let _ = main_win.show();
        }
    }
}

pub fn handle_stage_participation_action(
    app: &AppHandle,
    action: &str,
    lease_id: Option<&str>,
    ttl_secs: Option<u64>,
    stage_name: Option<&str>,
) -> Result<StageParticipationResponse, String> {
    use tauri::Emitter;
    let now = Instant::now();
    let ttl = ttl_secs.unwrap_or(DEFAULT_STAGE_LEASE_TTL_SECS);
    match action.trim().to_ascii_lowercase().as_str() {
        "enter" => {
            let main_visible = app
                .get_webview_window("main")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            let session_visible = app
                .get_webview_window("session")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            // セッション画面表示中に舞台へ参加した場合も、離脱時に単体マスコットへ戻れるよう true として記録
            let was_visible_for_restore = main_visible || session_visible;
            let (resp, resolved_stage_name) = {
                let mut mgr = stage_participation_mutex()
                    .lock()
                    .map_err(|_| "stage_participation lock poisoned".to_string())?;
                let (r, _newly) = mgr.enter(
                    now,
                    stage_name.unwrap_or("AI on Stage"),
                    ttl,
                    was_visible_for_restore,
                );
                let label = mgr
                    .active_stage_name()
                    .unwrap_or("AI on Stage")
                    .to_string();
                (r, label)
            };
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.hide();
            }
            let _ = app.emit(
                "stage-participation-changed",
                json!({
                    "active": true,
                    "lease_id": resp.lease_id,
                    "stage_name": resolved_stage_name,
                }),
            );
            ensure_stage_watchdog_started(app.clone());
            Ok(resp)
        }
        "renew" => {
            let req_id = lease_id
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "renew には lease_id が必要です".to_string())?;
            let resp = {
                let mut mgr = stage_participation_mutex()
                    .lock()
                    .map_err(|_| "stage_participation lock poisoned".to_string())?;
                mgr.renew(now, req_id, ttl)?
            };
            ensure_stage_watchdog_started(app.clone());
            Ok(resp)
        }
        "leave" => {
            let (resp, exited, should_restore) = {
                let mut mgr = stage_participation_mutex()
                    .lock()
                    .map_err(|_| "stage_participation lock poisoned".to_string())?;
                mgr.leave(lease_id, "stage_leave")
            };
            if exited {
                apply_stage_exit_side_effects(app, should_restore, "stage_leave");
            }
            Ok(resp)
        }
        other => Err(format!(
            "不正な action です（enter / renew / leave のみ許可）: '{}'",
            other
        )),
    }
}

/// MCP 停止・連携 OFF・トレイ手動復帰などから強制的に舞台参加状態を解除して単体表示へ戻す。
pub fn force_exit_stage_participation(app: &AppHandle, reason: &str) {
    let exited_restore = {
        let Ok(mut mgr) = stage_participation_mutex().lock() else {
            return;
        };
        let (_, exited, should_restore) = mgr.leave(None, reason);
        if exited {
            Some(should_restore)
        } else {
            None
        }
    };
    if let Some(should_restore) = exited_restore {
        apply_stage_exit_side_effects(app, should_restore, reason);
    }
}

const CANONICAL_EMOTIONS: &[&str] = &["happy", "gentle", "surprised", "sad", "serious"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageAvatarSprite {
    pub emotion: String,
    pub mouth: String,
    pub data_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageProfilePayload {
    pub stage_protocol_version: String,
    pub profile_revision: String,
    pub display_name: String,
    pub accent_color: String,
    pub role_tagline: String,
    pub voice_hint: String,
    pub capabilities: Vec<String>,
    pub avatar_sprites: Vec<StageAvatarSprite>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageRenderedSpeech {
    pub mime: String,
    pub audio_base64: String,
    pub sample_rate: u32,
    pub duration_ms: u64,
}

/// マスコット側と AI on Stage 側で共通する 6 感情カテゴリへ正規化する（未対応は `neutral`）。
pub fn normalize_stage_emotion(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "happy" | "joy" | "laugh" | "cheerful" | "excited" => "happy",
        "gentle" | "warm" | "calm" | "kind" => "gentle",
        "surprised" | "shock" | "amazed" => "surprised",
        "sad" | "cry" | "down" => "sad",
        "serious" | "angry" | "warning" | "alert" | "thinking" | "tense" => "serious",
        _ => "neutral",
    }
}

/// PNG を 8bit RGBA ピクセル配列へデコードし、寸法・総ピクセル上限を検証する。
fn decode_png_rgba_bounded(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.is_empty() || bytes.len() > MAX_STAGE_AVATAR_BYTES * 2 {
        return Err("PNG サイズが許容範囲外です".to_string());
    }
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG デコードエラー: {}", e))?;
    let info = reader.info();
    let width = info.width;
    let height = info.height;
    if width == 0 || height == 0 {
        return Err("PNG 寸法が 0 です".to_string());
    }
    if width > MAX_STAGE_AVATAR_WIDTH
        || height > MAX_STAGE_AVATAR_HEIGHT
        || (width as u64).saturating_mul(height as u64) > MAX_STAGE_AVATAR_PIXELS
    {
        return Err(format!("PNG 寸法上限超過: {}x{}", width, height));
    }

    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG 出力バッファサイズ算出エラー".to_string())?;
    let mut raw = vec![0u8; buf_size];
    let frame = reader
        .next_frame(&mut raw)
        .map_err(|e| format!("PNG フレーム読込エラー: {}", e))?;
    let data = &raw[..frame.buffer_size()];

    let px_count = (width as usize).saturating_mul(height as usize);
    let mut rgba = Vec::with_capacity(px_count * 4);
    match frame.color_type {
        png::ColorType::Rgba => {
            if frame.bit_depth == png::BitDepth::Sixteen {
                for chunk in data.chunks_exact(8) {
                    rgba.push(chunk[0]);
                    rgba.push(chunk[2]);
                    rgba.push(chunk[4]);
                    rgba.push(chunk[6]);
                }
            } else {
                rgba.extend_from_slice(data);
            }
        }
        png::ColorType::Rgb => {
            if frame.bit_depth == png::BitDepth::Sixteen {
                for chunk in data.chunks_exact(6) {
                    rgba.push(chunk[0]);
                    rgba.push(chunk[2]);
                    rgba.push(chunk[4]);
                    rgba.push(255);
                }
            } else {
                for chunk in data.chunks_exact(3) {
                    rgba.push(chunk[0]);
                    rgba.push(chunk[1]);
                    rgba.push(chunk[2]);
                    rgba.push(255);
                }
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for chunk in data.chunks_exact(2) {
                rgba.push(chunk[0]);
                rgba.push(chunk[0]);
                rgba.push(chunk[0]);
                rgba.push(chunk[1]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in data {
                rgba.push(g);
                rgba.push(g);
                rgba.push(g);
                rgba.push(255);
            }
        }
        other => return Err(format!("未対応の PNG カラー形式です: {:?}", other)),
    }

    if rgba.len() != px_count * 4 {
        return Err("RGBA バッファ長が寸法と一致しません".to_string());
    }
    Ok((width, height, rgba))
}

fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG ヘッダ書込エラー: {}", e))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("PNG データ書込エラー: {}", e))?;
    }
    if out.len() > MAX_STAGE_AVATAR_BYTES {
        return Err(format!(
            "合成 PNG サイズ（{} bytes）が上限（{} bytes）を超過しました",
            out.len(),
            MAX_STAGE_AVATAR_BYTES
        ));
    }
    Ok(out)
}

/// ベース立ち絵 PNG の上に透過パーツ PNG（口パク等）を Porter-Duff source-over でアルファ合成する。
pub fn composite_png_rgba(base_png: &[u8], overlay_png: &[u8]) -> Result<Vec<u8>, String> {
    let (bw, bh, mut base) = decode_png_rgba_bounded(base_png)?;
    let (ow, oh, over) = decode_png_rgba_bounded(overlay_png)?;

    let offset_x = (bw as i32 - ow as i32) / 2;
    let offset_y = (bh as i32 - oh as i32) / 2;

    for oy in 0..oh {
        let by = oy as i32 + offset_y;
        if by < 0 || by >= bh as i32 {
            continue;
        }
        for ox in 0..ow {
            let bx = ox as i32 + offset_x;
            if bx < 0 || bx >= bw as i32 {
                continue;
            }
            let oi = ((oy as usize) * (ow as usize) + (ox as usize)) * 4;
            let sa = over[oi + 3] as u32;
            if sa == 0 {
                continue;
            }
            let bi = ((by as usize) * (bw as usize) + (bx as usize)) * 4;
            if sa == 255 {
                base[bi] = over[oi];
                base[bi + 1] = over[oi + 1];
                base[bi + 2] = over[oi + 2];
                base[bi + 3] = 255;
            } else {
                let da = base[bi + 3] as u32;
                let inv_sa = 255 - sa;
                let out_a = sa + (da * inv_sa + 127) / 255;
                if out_a == 0 {
                    continue;
                }
                for ch in 0..3 {
                    let sc = over[oi + ch] as u32;
                    let dc = base[bi + ch] as u32;
                    let num = sc * sa + ((dc * da + 127) / 255) * inv_sa;
                    base[bi + ch] = ((num + out_a / 2) / out_a).min(255) as u8;
                }
                base[bi + 3] = out_a.min(255) as u8;
            }
        }
    }

    encode_rgba_to_png(bw, bh, &base)
}

fn read_valid_png(dir: &Path, candidates: &[&str]) -> Option<Vec<u8>> {
    for name in candidates {
        let p = dir.join(name);
        if p.is_file() {
            if let Ok(bytes) = fs::read(&p) {
                if bytes.len() >= 24
                    && bytes.len() <= MAX_STAGE_AVATAR_BYTES
                    && &bytes[0..8] == b"\x89PNG\r\n\x1a\n"
                {
                    if decode_png_rgba_bounded(&bytes).is_ok() {
                        return Some(bytes);
                    }
                }
            }
        }
    }
    None
}

/// `lipsync` ディレクトリから AI on Stage 向けの完成立ち絵セット（感情×3段階口パク）を構築する。
/// - `4step`/`2step` 完成フレームがあればそのまま使用。
/// - `parts` モード（透過口パーツ）の場合はベース画像へアルファ合成して完成 PNG を生成する。
pub fn build_stage_profile_from_dir(
    lipsync_dir: &Path,
    display_name: &str,
    accent_color: &str,
    role_tagline: &str,
    tts_enabled: bool,
) -> StageProfilePayload {
    let mut sprites: Vec<StageAvatarSprite> = Vec::new();
    let mut hash_source = format!("{}|{}|{}|", display_name, accent_color, role_tagline);

    let mut push_sprite = |emotion: &str, mouth: &str, png_bytes: &[u8]| {
        if sprites.len() >= MAX_STAGE_AVATAR_FRAMES || png_bytes.len() > MAX_STAGE_AVATAR_BYTES {
            return;
        }
        let h = speech_core::sha256_hex(png_bytes);
        hash_source.push_str(&format!("{}:{}:{};", emotion, mouth, h));
        sprites.push(StageAvatarSprite {
            emotion: emotion.to_string(),
            mouth: mouth.to_string(),
            data_base64: BASE64_STANDARD.encode(png_bytes),
        });
    };

    let close_base = read_valid_png(lipsync_dir, &["close.png", "speak_close.png"]);
    let full_mid = read_valid_png(lipsync_dir, &["mid.png", "speak_mid.png", "small.png", "speak_small.png"]);
    let full_open = read_valid_png(lipsync_dir, &["open.png", "speak_open.png"]);
    let part_mouth_mid = read_valid_png(lipsync_dir, &["mouth_mid.png", "mouth_half.png", "mouth_small.png"]);
    let part_mouth_open = read_valid_png(lipsync_dir, &["mouth_open.png"]);

    // 1. neutral（閉・半開・開）
    if let Some(ref base) = close_base {
        push_sprite("neutral", "closed", base);
        if let Some(ref m) = full_mid {
            push_sprite("neutral", "half", m);
        } else if let Some(ref ov) = part_mouth_mid {
            if let Ok(comp) = composite_png_rgba(base, ov) {
                push_sprite("neutral", "half", &comp);
            }
        }
        if let Some(ref o) = full_open {
            push_sprite("neutral", "open", o);
        } else if let Some(ref ov) = part_mouth_open {
            if let Ok(comp) = composite_png_rgba(base, ov) {
                push_sprite("neutral", "open", &comp);
            }
        }
    }

    // 2. 配置済みの感情ベース絵（happy / gentle / surprised / sad / serious）× 3段階口パク
    for &emo in CANONICAL_EMOTIONS {
        let base_file = format!("emotion_{}_base.png", emo);
        if let Some(emo_base) = read_valid_png(lipsync_dir, &[base_file.as_str()]) {
            push_sprite(emo, "closed", &emo_base);
            let emo_mouth = read_valid_png(lipsync_dir, &[&format!("emotion_{}_mouth.png", emo)]);
            if let Some(ref ov) = part_mouth_mid {
                if let Ok(comp) = composite_png_rgba(&emo_base, ov) {
                    push_sprite(emo, "half", &comp);
                }
            }
            if let Some(ref ov) = emo_mouth.as_ref().or(part_mouth_open.as_ref()) {
                if let Ok(comp) = composite_png_rgba(&emo_base, ov) {
                    push_sprite(emo, "open", &comp);
                }
            }
        }
    }

    let revision = format!("rev_{}", &speech_core::sha256_hex(hash_source.as_bytes())[..12]);
    let mut capabilities = vec![
        "read".to_string(),
        "post".to_string(),
        "relay".to_string(),
        "stage_participation".to_string(),
        "wake_session".to_string(),
    ];
    if !sprites.is_empty() {
        capabilities.push("avatar_assets".to_string());
    }
    if tts_enabled {
        capabilities.push("render_voice".to_string());
    }

    StageProfilePayload {
        stage_protocol_version: STAGE_PROTOCOL_VERSION.to_string(),
        profile_revision: revision,
        display_name: display_name.to_string(),
        accent_color: accent_color.to_string(),
        role_tagline: role_tagline.to_string(),
        voice_hint: "mio".to_string(),
        capabilities,
        avatar_sprites: sprites,
    }
}

fn resolve_mascot_display_name(app: &AppHandle, setting: &Value) -> String {
    if let Some(s) = setting
        .get("avatar_name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return s.chars().take(32).collect();
    }
    let cfg = load_config_internal(app);
    if !cfg.avatar_name.trim().is_empty() {
        return cfg.avatar_name.trim().chars().take(32).collect();
    }
    provider::current_provider().display_name.to_string()
}

fn provider_default_accent_color() -> &'static str {
    if provider::current_provider().key == "gemini" {
        "#0284c7"
    } else {
        "#7c3aed"
    }
}

pub fn collect_stage_preview_avatar_base64(app: &AppHandle) -> Option<String> {
    let lipsync_dir = get_writable_avatar_dir(app).join("lipsync");
    let close_base = read_valid_png(&lipsync_dir, &["close.png", "speak_close.png"])?;
    Some(BASE64_STANDARD.encode(&close_base))
}

#[derive(Debug, Clone)]
pub struct StagePushMetadata {
    pub display_name: String,
    pub accent_color: String,
    pub voice_hint: String,
    pub avatar_revision: String,
    pub has_avatar_files: bool,
}

static PUSH_AVATAR_SPRITES_CACHE: OnceLock<Mutex<Option<(String, Vec<StageAvatarSprite>)>>> =
    OnceLock::new();

/// Push 参加申請（`board_join`）用の軽量メタ情報を 1ms 以内で収集する（PNG 合成は行わない）。
pub fn collect_stage_push_metadata(app: &AppHandle) -> StagePushMetadata {
    let avatar_dirs = collect_avatar_dirs(app);
    let plugin_cfg = load_plugin_configs_from_dirs(&avatar_dirs);
    let display_name = resolve_mascot_display_name(app, &plugin_cfg.setting);
    let accent_color = provider_default_accent_color().to_string();
    let spec = provider::current_provider();
    let role_tagline = format!("{} Desktop Mascot", spec.display_name);
    let lipsync_dir = get_writable_avatar_dir(app).join("lipsync");

    let mut hash_source = format!("push_v2|{}|{}|{}|", display_name, accent_color, role_tagline);
    let mut has_avatar_files = false;
    if let Ok(entries) = fs::read_dir(&lipsync_dir) {
        let mut files: Vec<(String, u64, u64)> = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.to_ascii_lowercase().ends_with(".png") {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() && meta.len() > 0 && meta.len() <= MAX_STAGE_AVATAR_BYTES as u64 {
                    let mtime_secs = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    files.push((name, meta.len(), mtime_secs));
                }
            }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        has_avatar_files = !files.is_empty();
        for (name, len, mtime) in files {
            hash_source.push_str(&format!("{}:{}:{};", name, len, mtime));
        }
    }

    let avatar_revision = format!("rev_{}", &speech_core::sha256_hex(hash_source.as_bytes())[..12]);
    StagePushMetadata {
        display_name,
        accent_color,
        voice_hint: "mio".to_string(),
        avatar_revision,
        has_avatar_files,
    }
}

/// 承認後の `board_upload_avatar` 用に立ち絵一式を収集（同一リビジョンならプロセス内キャッシュを即返却）。
pub fn collect_stage_avatar_sprites_cached(
    app: &AppHandle,
    revision: &str,
) -> Vec<StageAvatarSprite> {
    let cache = PUSH_AVATAR_SPRITES_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((cached_rev, sprites)) = guard.as_ref() {
            if cached_rev == revision {
                return sprites.clone();
            }
        }
    }
    let sprites = collect_stage_profile(app).avatar_sprites;
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((revision.to_string(), sprites.clone()));
    }
    sprites
}

pub fn collect_stage_profile(app: &AppHandle) -> StageProfilePayload {
    let avatar_dirs = collect_avatar_dirs(app);
    let plugin_cfg = load_plugin_configs_from_dirs(&avatar_dirs);
    let tts_enabled = plugin_cfg
        .setting
        .get("tts")
        .and_then(|t| t.get("enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let display_name = resolve_mascot_display_name(app, &plugin_cfg.setting);
    let spec = provider::current_provider();
    let role_tagline = format!("{} Desktop Mascot", spec.display_name);
    let lipsync_dir = get_writable_avatar_dir(app).join("lipsync");

    build_stage_profile_from_dir(
        &lipsync_dir,
        &display_name,
        provider_default_accent_color(),
        &role_tagline,
        tts_enabled,
    )
}

/// 認証トークン・参照音声パスを一切含まない公開 `stage_manifest.json` を構築する。
pub fn build_stage_manifest_json(app: &AppHandle) -> Value {
    let status = mcp_server::get_status(app);
    let profile = collect_stage_profile(app);
    let spec = provider::current_provider();

    json!({
        "stage_manifest_version": STAGE_MANIFEST_VERSION,
        "display_name": profile.display_name,
        "accent_color": profile.accent_color,
        "role_tagline": profile.role_tagline,
        "endpoint_url": status.endpoint_url,
        "tool_prefix": spec.mcp_tool_prefix,
        "provider": spec.key,
        "participant_id": stage_participant_id(spec.key),
        "voice_hint": profile.voice_hint,
        "capabilities": profile.capabilities,
        "process_id": std::process::id(),
    })
}

pub(crate) fn stage_participant_id(provider: &str) -> String {
    format!("{provider}_stage_bridge")
}

/// 舞台参加中のワンクリック起こし導線（Issue #149）のクールダウン秒数。
pub const STAGE_WAKE_COOLDOWN_SECS: u64 = 30;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StageWakeSessionResponse {
    pub ok: bool,
    pub provider: String,
    pub provider_display_name: String,
    pub focused: bool,
    pub flashed_taskbar: bool,
    pub window_visible: bool,
    pub cooldown_remaining_secs: u64,
    pub next_action_code: String,
    pub next_action_text: String,
}

#[derive(Default)]
pub struct StageWakeManager {
    last_wake_at: Option<Instant>,
    last_succeeded_job_id: Option<String>,
}

impl StageWakeManager {
    fn already_focused(&self, job_id: &str) -> bool {
        self.last_succeeded_job_id.as_deref() == Some(job_id)
    }

    pub fn check_cooldown(&self, now: Instant, job_id: Option<&str>) -> Option<u64> {
        let last = self.last_wake_at?;
        let elapsed = now.saturating_duration_since(last).as_secs();
        if elapsed < STAGE_WAKE_COOLDOWN_SECS {
            return Some(STAGE_WAKE_COOLDOWN_SECS.saturating_sub(elapsed).max(1));
        }
        let _ = job_id;
        None
    }

    pub fn record_attempt(&mut self, now: Instant, focused: bool, job_id: Option<&str>) {
        self.last_wake_at = Some(now);
        if focused {
            if let Some(jid) = job_id.map(|s| s.trim()).filter(|s| !s.is_empty()) {
                self.last_succeeded_job_id = Some(jid.to_string());
            }
        }
    }
}

static STAGE_WAKE_MANAGER: OnceLock<Mutex<StageWakeManager>> = OnceLock::new();

fn stage_wake_mutex() -> &'static Mutex<StageWakeManager> {
    STAGE_WAKE_MANAGER.get_or_init(|| Mutex::new(StageWakeManager::default()))
}

pub fn build_wake_session_response(
    provider_key: &str,
    provider_display_name: &str,
    ok: bool,
    focused: bool,
    flashed_taskbar: bool,
    window_visible: bool,
    cooldown_remaining_secs: u64,
    next_action_code: &str,
) -> StageWakeSessionResponse {
    let next_action_text = match next_action_code {
        "opened_foreground" => format!(
            "{} セッション画面を前面に表示しました（再送はしていません）。",
            provider_display_name
        ),
        "click_flashing_taskbar" => format!(
            "前面化が OS に制限されました。タスクバーで点滅している {} ウィンドウをクリックしてください（再送はしません）。",
            provider_display_name
        ),
        "cooldown_active" => format!(
            "直前に {} 画面の前面化を実行済みです。あと {} 秒ほど待ってから再試行してください。",
            provider_display_name, cooldown_remaining_secs
        ),
        "already_focused" => format!("{} セッション画面はこの送信ですでに開きました。", provider_display_name),
        "target_unavailable" => "この送信の画面確認は終了しました。".to_string(),
        "wake_in_progress" => "セッション画面を開いています。".to_string(),
        "window_not_found" => format!(
            "{} のセッション画面が見つかりませんでした。トレイメニューの「セッション画面を開く」から確認してください。",
            provider_display_name
        ),
        "stage_bridge_disabled" => {
            "AI on Stage 連携が無効です。設定画面の「MCP サーバー連携」で AI on Stage 連携を有効にしてください。".to_string()
        }
        _ => format!(
            "{} のセッション画面を目視確認してください（再送はしません）。",
            provider_display_name
        ),
    };
    StageWakeSessionResponse {
        ok,
        provider: provider_key.to_string(),
        provider_display_name: provider_display_name.to_string(),
        focused,
        flashed_taskbar,
        window_visible,
        cooldown_remaining_secs,
        next_action_code: next_action_code.to_string(),
        next_action_text,
    }
}

#[cfg(windows)]
fn foreground_or_flash_session_window(session: &tauri::WebviewWindow) -> (bool, bool, bool) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FlashWindowEx, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow, ShowWindow, FLASHWINFO,
        FLASHW_TIMERNOFG, FLASHW_TRAY, SW_RESTORE, SW_SHOW,
    };

    let Ok(raw_hwnd) = session.hwnd() else {
        return (false, false, false);
    };
    let hwnd = raw_hwnd.0 as HWND;
    if hwnd.is_null() {
        return (false, false, false);
    }
    let mut owner_pid = 0;
    if unsafe { GetWindowThreadProcessId(hwnd, &mut owner_pid) } == 0 || owner_pid != std::process::id() {
        return (false, false, false);
    }

    let is_minimized = session.is_minimized().unwrap_or(false);
    unsafe {
        if is_minimized {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    let _ = session.set_focus();

    let focused = unsafe { GetForegroundWindow() == hwnd };
    let window_visible = session.is_visible().unwrap_or(true);
    let mut flashed_taskbar = false;
    if !focused {
        let mut fwi = FLASHWINFO {
            cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
            hwnd,
            dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
            uCount: 5,
            dwTimeout: 0,
        };
        unsafe {
            FlashWindowEx(&mut fwi);
        }
        flashed_taskbar = true;
    }
    (focused, flashed_taskbar, window_visible)
}

#[cfg(not(windows))]
fn foreground_or_flash_session_window(session: &tauri::WebviewWindow) -> (bool, bool, bool) {
    let _ = session.unminimize();
    let _ = session.show();
    let _ = session.set_focus();
    let focused = session.is_focused().unwrap_or(false);
    let visible = session.is_visible().unwrap_or(true);
    (focused, false, visible)
}

/// 舞台 UI の明示クリックまたはトレイ導線から、再送なし・舞台リース維持のままセッション画面を前面化する（Issue #149）。
/// - 毎回ライブのセッションウィンドウ HWND を再解決する。
/// - 前面化失敗時はタスクバー点滅（FlashWindowEx）を行い、構造化レスポンスで次の行動を案内する。
pub fn wake_session_window_for_stage(
    app: &AppHandle,
    trigger: &str,
    job_id: Option<&str>,
) -> StageWakeSessionResponse {
    let spec = provider::current_provider();
    let now = Instant::now();
    let reject = |code, remaining| {
        build_wake_session_response(spec.key, spec.display_name, false, false, false, false, remaining, code)
    };
    let mut manager = if let Some(job_id) = job_id {
        let Ok(mut manager) = stage_wake_mutex().try_lock() else {
            return reject("wake_in_progress", 0);
        };
        if !load_config_internal(app).stage_bridge_enabled || !mcp_server::stage_wake_target_is_current(job_id) {
            return reject("target_unavailable", 0);
        }
        if manager.already_focused(job_id) {
            return reject("already_focused", 0);
        }
        if let Some(remaining) = manager.check_cooldown(now, Some(job_id)) {
            return reject("cooldown_active", remaining);
        }
        manager.record_attempt(now, false, Some(job_id));
        Some(manager)
    } else if trigger == "tray_menu" {
        None
    } else {
        return reject("target_unavailable", 0);
    };
    let safe_job_id = job_id
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("none");

    // 実行時にライブのセッションウィンドウを再解決（古い HWND を使わない）
    let Some(session) = app.get_webview_window("session") else {
        let resp = build_wake_session_response(
            spec.key,
            spec.display_name,
            false,
            false,
            false,
            false,
            0,
            "window_not_found",
        );
        crate::append_recovery_log(
            app,
            "stage_wake_session",
            &format!(
                "provider={}, trigger={}, job_id={}, focused_after=false, flashed_taskbar=false, next_action_code=window_not_found",
                spec.key, trigger, safe_job_id
            ),
        );
        return resp;
    };

    let (focused, flashed_taskbar, window_visible) = foreground_or_flash_session_window(&session);
    if let Some(mgr) = manager.as_mut() {
        mgr.record_attempt(now, focused, job_id);
    }

    let next_action_code = if focused {
        "opened_foreground"
    } else if flashed_taskbar {
        "click_flashing_taskbar"
    } else {
        "window_not_found"
    };
    let resp = build_wake_session_response(
        spec.key,
        spec.display_name,
        focused || flashed_taskbar,
        focused,
        flashed_taskbar,
        window_visible,
        0,
        next_action_code,
    );
    crate::append_recovery_log(
        app,
        "stage_wake_session",
        &format!(
            "provider={}, trigger={}, job_id={}, focused_after={}, flashed_taskbar={}, next_action_code={}",
            spec.key, trigger, safe_job_id, focused, flashed_taskbar, next_action_code
        ),
    );
    resp
}

/// 舞台参加中の停滞をタスクバー点滅とクリック可能な案内で通知する。
pub fn notify_stage_stall_fallback(app: &AppHandle, job_id: &str) -> bool {
    if !mcp_server::stage_wake_target_is_current(job_id) {
        return false;
    }
    let Some(session) = app.get_webview_window("session") else {
        return false;
    };
    let spec = provider::current_provider();
    let mut flashed = false;
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FlashWindowEx, FLASHWINFO, FLASHW_TIMERNOFG, FLASHW_TRAY,
        };
        if let Ok(raw_hwnd) = session.hwnd() {
            let hwnd = raw_hwnd.0 as HWND;
            if !hwnd.is_null() {
                let mut fwi = FLASHWINFO {
                    cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                    hwnd,
                    dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                    uCount: 3,
                    dwTimeout: 0,
                };
                unsafe {
                    FlashWindowEx(&mut fwi);
                }
                flashed = true;
            }
        }
    }
    crate::append_recovery_log(
        app,
        "stage_stall_tray_notice",
        &format!(
            "provider={}, job_id={}, flashed_taskbar={}",
            spec.key, job_id, flashed
        ),
    );
    let label = format!("stage-stall-{job_id}");
    let notice_app = app.clone();
    let _ = app.run_on_main_thread(move || {
        let notice = tauri::WebviewWindowBuilder::new(
            &notice_app,
            label,
            tauri::WebviewUrl::App("stage-stall.html".into()),
        )
        .title("AI on Stage")
        .inner_size(360.0, 145.0)
        .resizable(false)
        .always_on_top(true)
        .focused(false)
        .skip_taskbar(true)
        .visible(false)
        .build();
        if let Ok(notice) = notice {
            if let Ok(Some(monitor)) = notice.primary_monitor() {
                let area = monitor.work_area();
                if let Ok(size) = notice.outer_size() {
                    let _ = notice.set_position(tauri::PhysicalPosition::new(
                        area.position.x + area.size.width.saturating_sub(size.width + 16) as i32,
                        area.position.y + area.size.height.saturating_sub(size.height + 16) as i32,
                    ));
                }
            }
            #[cfg(windows)]
            if let Ok(hwnd) = notice.hwnd() {
                use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
                unsafe { ShowWindow(hwnd.0 as windows_sys::Win32::Foundation::HWND, SW_SHOWNOACTIVATE) };
            }
            #[cfg(not(windows))]
            let _ = notice.show();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let _ = notice.close();
            });
        }
    });
    flashed
}

#[tauri::command]
pub(crate) async fn open_stage_stall_notice(
    app: AppHandle,
    window: tauri::WebviewWindow,
) -> Result<StageWakeSessionResponse, String> {
    let job_id = window.label().strip_prefix("stage-stall-")
        .ok_or_else(|| "Invalid notification window".to_string())?;
    Ok(wake_session_window_for_stage(&app, "tray_notice", Some(job_id)))
}

pub fn export_stage_manifest_to_downloads(app: &AppHandle) -> Result<String, String> {
    let spec = provider::current_provider();
    let manifest_val = build_stage_manifest_json(app);
    let body = serde_json::to_string_pretty(&manifest_val)
        .map_err(|e| format!("stage_manifest.json のシリアライズに失敗しました: {}", e))?;

    let target_dir: PathBuf = app
        .path()
        .download_dir()
        .or_else(|_| provider::resolve_provider_data_dir(app))
        .map_err(|e| format!("書き出し先フォルダの解決に失敗しました: {}", e))?;
    fs::create_dir_all(&target_dir)
        .map_err(|e| format!("書き出し先フォルダの作成に失敗しました: {}", e))?;

    let file_path = target_dir.join(format!("stage_manifest_{}.json", spec.key));
    let tmp_path = target_dir.join(format!(
        "stage_manifest_{}.json.tmp.{}",
        spec.key,
        std::process::id()
    ));
    fs::write(&tmp_path, body.as_bytes())
        .map_err(|e| format!("stage_manifest.json 書込エラー: {}", e))?;
    fs::rename(&tmp_path, &file_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("stage_manifest.json 配置エラー: {}", e)
    })?;

    Ok(file_path.to_string_lossy().to_string())
}

// ==========================================
// render_speech 濫用防止ガード＆実行器
// ==========================================

#[derive(Default)]
pub struct StageRenderRateLimiter {
    timestamps: VecDeque<Instant>,
}

impl StageRenderRateLimiter {
    pub fn check_and_record(&mut self, now: Instant) -> Result<(), String> {
        let window = Duration::from_secs(STAGE_RENDER_WINDOW_SECS);
        while let Some(&front) = self.timestamps.front() {
            if now.saturating_duration_since(front) >= window {
                self.timestamps.pop_front();
            } else {
                break;
            }
        }
        if let Some(&last) = self.timestamps.back() {
            let elapsed = now.saturating_duration_since(last);
            let min_gap = Duration::from_millis(STAGE_RENDER_MIN_INTERVAL_MS);
            if elapsed < min_gap {
                return Err(format!(
                    "render_speech の連続呼び出しが速すぎます（{}ms 後に再試行してください）",
                    (min_gap - elapsed).as_millis()
                ));
            }
        }
        if self.timestamps.len() >= STAGE_RENDER_MAX_PER_WINDOW {
            return Err(format!(
                "render_speech のレート上限（{}秒あたり{}件）を超過しました",
                STAGE_RENDER_WINDOW_SECS, STAGE_RENDER_MAX_PER_WINDOW
            ));
        }
        self.timestamps.push_back(now);
        Ok(())
    }
}

static RENDER_SEMAPHORE: OnceLock<Semaphore> = OnceLock::new();
static RENDER_RATE_LIMITER: OnceLock<Mutex<StageRenderRateLimiter>> = OnceLock::new();

fn render_semaphore() -> &'static Semaphore {
    RENDER_SEMAPHORE.get_or_init(|| Semaphore::new(1))
}

fn render_rate_limiter() -> &'static Mutex<StageRenderRateLimiter> {
    RENDER_RATE_LIMITER.get_or_init(|| Mutex::new(StageRenderRateLimiter::default()))
}

fn parse_wav_sample_rate_and_duration_ms(wav: &[u8]) -> Result<(u32, u64), String> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("合成結果が有効な WAV 形式ではありません".to_string());
    }
    let sample_rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]);
    let byte_rate = u32::from_le_bytes([wav[28], wav[29], wav[30], wav[31]]);
    if sample_rate == 0 || byte_rate == 0 {
        return Err("WAV ヘッダのサンプルレート／バイトレートが不正です".to_string());
    }
    let data_bytes = wav.len().saturating_sub(44) as u64;
    let duration_ms = ((data_bytes * 1000) / (byte_rate as u64)).max(100);
    Ok((sample_rate, duration_ms))
}

/// 参照音声ファイルを一切露出せず、マスコット内部 TTS で合成した WAV のみを返却する。
/// 単体マスコット発話（Reply）を妨害しないよう `CallerKind::ExternalMcp` + `TtsPriority::Notice` で非破壊実行する。
pub async fn render_stage_speech(
    app: &AppHandle,
    raw_text: &str,
    raw_emotion: &str,
    max_duration_secs: u64,
) -> Result<StageRenderedSpeech, String> {
    let text: String = raw_text
        .trim()
        .chars()
        .take(MAX_STAGE_RENDER_TEXT_CHARS)
        .collect();
    if text.is_empty() {
        return Err("読み上げテキスト (text) が空です".to_string());
    }
    let _normalized_emotion = normalize_stage_emotion(raw_emotion);
    let _clamped_dur = max_duration_secs.clamp(1, MAX_STAGE_RENDER_DURATION_SECS);

    let avatar_dirs = collect_avatar_dirs(app);
    let plugin_cfg = load_plugin_configs_from_dirs(&avatar_dirs);
    let tts = plugin_cfg.setting.get("tts").cloned().unwrap_or(Value::Null);
    let tts_enabled = tts.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
    if !tts_enabled {
        return Err(
            "マスコット側で音声読み上げ (TTS) が無効のため render_speech をスキップします"
                .to_string(),
        );
    }

    // 短時間バーストのレート制限
    {
        let mut rl = render_rate_limiter()
            .lock()
            .map_err(|_| "render rate limiter poisoned".to_string())?;
        rl.check_and_record(Instant::now())?;
    }

    // 同時実行 1 の直列化セマフォ（ビジー時は 2 秒で諦めて AI on Stage 側フォールバックへ委ねる）
    let _permit = tokio::time::timeout(Duration::from_secs(2), render_semaphore().acquire())
        .await
        .map_err(|_| "他の音声レンダリング処理中のためスキップします".to_string())?
        .map_err(|_| "render semaphore closed".to_string())?;

    let engine = tts
        .get("engine")
        .and_then(|v| v.as_str())
        .unwrap_or("external_bridge")
        .to_string();
    let voice = tts
        .get("voice")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let caption = tts
        .get("caption")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let speaker = tts.get("speaker").and_then(|v| v.as_i64());
    let speech_model = tts
        .get("speech_model")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let speech_device = tts
        .get("speech_device")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let endpoint_url = tts
        .get("endpoint_url")
        .and_then(|v| v.as_str())
        .unwrap_or("http://127.0.0.1:8080/tts")
        .to_string();

    let client_id = format!("{}_stage_bridge", provider::current_provider().key);

    let synth_future = async move {
        if engine == "speech_cpp" {
            let (resolved_voice, voice_path) = resolve_request_voice(voice);
            let req = speech_core::SpeakRequest {
                request_id: None,
                client_id,
                caller_kind: speech_core::CallerKind::ExternalMcp,
                // 単体マスコットの通常返信 (Reply=rank 0) を妨害しないよう Notice (rank 1) を使用
                priority: speech_core::TtsPriority::Notice,
                text,
                voice: resolved_voice,
                instructions: caption,
                max_wait_sec: Some(15.0),
                seed: None,
                voice_path,
                voice_caption: None,
            };
            tokio::task::spawn_blocking(move || {
                speech_host::client_synthesize(
                    &req,
                    speech_model.as_deref(),
                    speech_device.as_deref(),
                )
            })
            .await
            .map_err(|e| format!("speech.cpp タスク失敗: {}", e))?
        } else {
            let valid_url = validate_tts_endpoint_url(&endpoint_url)?;
            let opts = TtsRequestOptions {
                voice,
                caption,
                speaker,
                priority: Some("notice".to_string()),
                max_wait_sec: Some(15.0),
                client_id: Some(client_id),
            };
            tokio::task::spawn_blocking(move || {
                fetch_tts_audio_bytes_with_options(&valid_url, &text, STAGE_RENDER_TIMEOUT_SECS, &opts)
            })
            .await
            .map_err(|e| format!("外部 TTS タスク失敗: {}", e))?
        }
    };

    let audio_opt = tokio::time::timeout(Duration::from_secs(STAGE_RENDER_TIMEOUT_SECS), synth_future)
        .await
        .map_err(|_| format!("render_speech がタイムアウト（{}秒）しました", STAGE_RENDER_TIMEOUT_SECS))??;

    let Some(wav_bytes) = audio_opt else {
        return Err("音声合成結果が空のためスキップしました".to_string());
    };
    if wav_bytes.len() > MAX_STAGE_RENDER_AUDIO_BYTES {
        return Err(format!(
            "合成 WAV サイズ（{} bytes）が上限（{} bytes）を超過しました",
            wav_bytes.len(),
            MAX_STAGE_RENDER_AUDIO_BYTES
        ));
    }

    let (sample_rate, duration_ms) = parse_wav_sample_rate_and_duration_ms(&wav_bytes)?;
    Ok(StageRenderedSpeech {
        mime: "audio/wav".to_string(),
        audio_base64: BASE64_STANDARD.encode(&wav_bytes),
        sample_rate,
        duration_ms,
    })
}

// ============================================================
// Issue #3 / #152: ウィンドウ座標ドロップ参加（Z-order判定・初回承認・ワンタイム引換→短命トークン）
// ============================================================

const STAGE_DROP_EXCHANGE_TTL_SECS: u64 = 60;
const STAGE_SHORT_TOKEN_TTL_SECS: u64 = 7200; // 2時間
const STAGE_DROP_MIN_DRAG_DISTANCE_PX: f64 = 24.0;
const MAX_STAGE_WINDOW_JSON_BYTES: u64 = 16 * 1024;

#[derive(Debug, Clone)]
struct PendingDropExchangeCode {
    code: String,
    expires_at: Instant,
}

#[derive(Debug, Clone)]
struct IssuedStageShortToken {
    token: String,
    expires_at: Instant,
}

#[derive(Default)]
struct StageDropPairingState {
    pending_codes: Vec<PendingDropExchangeCode>,
    short_tokens: Vec<IssuedStageShortToken>,
}

static STAGE_DROP_PAIRING: OnceLock<Mutex<StageDropPairingState>> = OnceLock::new();

fn stage_drop_pairing_mutex() -> &'static Mutex<StageDropPairingState> {
    STAGE_DROP_PAIRING.get_or_init(|| Mutex::new(StageDropPairingState::default()))
}

fn generate_stage_drop_secret(prefix: &str) -> String {
    format!(
        "{}{}{}",
        prefix,
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

pub fn issue_stage_drop_exchange_code() -> String {
    let code = generate_stage_drop_secret("drop_");
    let now = Instant::now();
    if let Ok(mut guard) = stage_drop_pairing_mutex().lock() {
        guard.pending_codes.retain(|c| c.expires_at > now);
        if guard.pending_codes.len() >= 8 {
            guard.pending_codes.remove(0);
        }
        guard.pending_codes.push(PendingDropExchangeCode {
            code: code.clone(),
            expires_at: now + Duration::from_secs(STAGE_DROP_EXCHANGE_TTL_SECS),
        });
    }
    code
}

pub fn exchange_code_for_short_token(code: &str) -> Option<String> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return None;
    }
    let now = Instant::now();
    let mut guard = stage_drop_pairing_mutex().lock().ok()?;
    guard.pending_codes.retain(|c| c.expires_at > now);
    guard.short_tokens.retain(|t| t.expires_at > now);
    let pos = guard
        .pending_codes
        .iter()
        .position(|c| crate::mcp_server::constant_time_eq(c.code.as_bytes(), trimmed.as_bytes()))?;
    // 1回限りで即時消費
    guard.pending_codes.remove(pos);
    let token = generate_stage_drop_secret("st_");
    if guard.short_tokens.len() >= 8 {
        guard.short_tokens.remove(0);
    }
    guard.short_tokens.push(IssuedStageShortToken {
        token: token.clone(),
        expires_at: now + Duration::from_secs(STAGE_SHORT_TOKEN_TTL_SECS),
    });
    Some(token)
}

pub fn is_valid_stage_short_token(token: &str) -> bool {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return false;
    }
    let now = Instant::now();
    let Ok(mut guard) = stage_drop_pairing_mutex().lock() else {
        return false;
    };
    guard.short_tokens.retain(|t| t.expires_at > now);
    guard
        .short_tokens
        .iter()
        .any(|t| crate::mcp_server::constant_time_eq(t.token.as_bytes(), trimmed.as_bytes()))
}

fn clear_stage_drop_pairing_memory() {
    if let Ok(mut guard) = stage_drop_pairing_mutex().lock() {
        guard.pending_codes.clear();
        guard.short_tokens.clear();
    }
}

pub fn revoke_stage_drop_approvals() {
    clear_stage_drop_pairing_memory();
    if let Some(path) = approved_stage_hosts_path() {
        let _ = fs::remove_file(path);
    }
}

#[derive(Debug, Clone, Deserialize)]
struct StageWindowInfoFile {
    pid: u32,
    visible: bool,
    minimized: bool,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    drop_join_url: String,
}

fn default_stage_window_json_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("AIonStage").join("stage_window.json"))
}

fn approved_stage_hosts_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("DesktopMascot").join("stage_approved_hosts.json"))
}

fn normalize_exe_key(path: &str) -> String {
    path.trim().replace('/', "\\").to_ascii_lowercase()
}

fn load_approved_stage_hosts() -> Vec<String> {
    let Some(path) = approved_stage_hosts_path() else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn save_approved_stage_host(exe_path: &str) {
    let key = normalize_exe_key(exe_path);
    if key.is_empty() {
        return;
    }
    let Some(path) = approved_stage_hosts_path() else {
        return;
    };
    let mut hosts = load_approved_stage_hosts();
    if !hosts.iter().any(|h| normalize_exe_key(h) == key) {
        hosts.push(exe_path.trim().to_string());
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&hosts) {
        let _ = fs::write(path, text);
    }
}

fn is_stage_host_approved(exe_path: &str) -> bool {
    let key = normalize_exe_key(exe_path);
    !key.is_empty()
        && load_approved_stage_hosts()
            .iter()
            .any(|h| normalize_exe_key(h) == key)
}

fn parse_loopback_drop_join_port(url: &str) -> Option<u16> {
    let trimmed = url.trim();
    if trimmed.contains('@') || trimmed.contains('?') || trimmed.contains('#') {
        return None;
    }
    let rest = trimmed
        .strip_prefix("http://127.0.0.1:")
        .or_else(|| trimmed.strip_prefix("http://localhost:"))?;
    let port_str = rest.strip_suffix("/internal/stage/drop_join")?;
    let port: u16 = port_str.parse().ok()?;
    if port == 0 {
        return None;
    }
    Some(port)
}

fn read_stage_window_info_safe() -> Option<StageWindowInfoFile> {
    let path = default_stage_window_json_path()?;
    let meta = fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || meta.len() > MAX_STAGE_WINDOW_JSON_BYTES {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return None;
        }
    }
    let raw = fs::read_to_string(&path).ok()?;
    let info: StageWindowInfoFile = serde_json::from_str(&raw).ok()?;
    if !info.visible || info.minimized || info.width == 0 || info.height == 0 {
        return None;
    }
    parse_loopback_drop_join_port(&info.drop_join_url)?;
    Some(info)
}

#[cfg(windows)]
fn top_visible_window_pid_at(x: i32, y: i32, self_hwnd: isize) -> Option<u32> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    struct SearchCtx {
        x: i32,
        y: i32,
        self_hwnd: isize,
        found_pid: Option<u32>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut SearchCtx);
        if (hwnd as isize) == ctx.self_hwnd {
            return 1;
        }
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return 1;
        }
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return 1;
        }
        if ctx.x >= rect.left && ctx.x < rect.right && ctx.y >= rect.top && ctx.y < rect.bottom {
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 {
                ctx.found_pid = Some(pid);
                return 0; // 最前面の可視ウィンドウを発見したので停止
            }
        }
        1
    }

    let mut ctx = SearchCtx {
        x,
        y,
        self_hwnd,
        found_pid: None,
    };
    unsafe {
        EnumWindows(Some(enum_proc), (&mut ctx as *mut SearchCtx) as LPARAM);
    }
    ctx.found_pid
}

#[cfg(not(windows))]
fn top_visible_window_pid_at(_x: i32, _y: i32, _self_hwnd: isize) -> Option<u32> {
    None
}

#[cfg(windows)]
fn process_exe_path_by_pid(pid: u32) -> Option<(String, String)> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return None;
        }
        let full_path = String::from_utf16_lossy(&buf[..len as usize]);
        let proc_name = Path::new(&full_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown.exe")
            .to_string();
        Some((proc_name, full_path))
    }
}

#[cfg(not(windows))]
fn process_exe_path_by_pid(_pid: u32) -> Option<(String, String)> {
    None
}

async fn post_drop_join_to_stage(
    app: &AppHandle,
    drop_join_url: &str,
) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let port = parse_loopback_drop_join_port(drop_join_url)
        .ok_or_else(|| "不正な drop_join_url です（127.0.0.1 のみ許可）".to_string())?;
    let status = crate::mcp_server::get_status(app);
    if !status.running {
        return Err("マスコット側の MCP サーバーが停止しています。設定画面で MCP サーバーを ON にしてください。".to_string());
    }
    let spec = provider::current_provider();
    let cfg = crate::load_config_internal(app);
    let display_name = {
        let trimmed = cfg.avatar_name.trim();
        if trimmed.is_empty() {
            spec.display_name.to_string()
        } else {
            trimmed.to_string()
        }
    };
    let exchange_code = issue_stage_drop_exchange_code();
    let payload = json!({
        "display_name": display_name,
        "provider": spec.key,
        "endpoint_url": format!("http://127.0.0.1:{}/mcp", status.port),
        "exchange_code": exchange_code,
        "expires_in_secs": STAGE_DROP_EXCHANGE_TTL_SECS,
    });
    let body_bytes =
        serde_json::to_vec(&payload).map_err(|e| format!("JSON serialize error: {}", e))?;
    let req = format!(
        "POST /internal/stage/drop_join HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        port,
        body_bytes.len()
    );
    let mut stream = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .map_err(|_| "AI on Stage への接続がタイムアウトしました".to_string())?
    .map_err(|e| format!("AI on Stage へ接続できませんでした: {}", e))?;
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("送信失敗: {}", e))?;
    stream
        .write_all(&body_bytes)
        .await
        .map_err(|e| format!("本文送信失敗: {}", e))?;
    let mut raw = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut raw)).await;
    let resp = String::from_utf8_lossy(&raw);
    if !resp.starts_with("HTTP/1.1 200") && !resp.starts_with("HTTP/1.0 200") {
        return Err("AI on Stage がドロップ参加リクエストを受理しませんでした".to_string());
    }
    Ok(format!(
        "AI on Stage へ「{}」の参加リクエストを送信しました。舞台画面で承認してください。",
        display_name
    ))
}

#[derive(Debug, Clone, Serialize)]
pub struct StageDropCheckResult {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage_pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage_process_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage_exe_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_join_url: Option<String>,
}

fn stage_drop_requires_approval(
    host_approved: bool,
    stage_bridge_enabled: bool,
    mcp_running: bool,
) -> bool {
    !host_approved || !stage_bridge_enabled || !mcp_running
}

#[cfg(windows)]
fn show_stage_drop_approval_messagebox(
    proc_name: &str,
    pid: u32,
    exe_path: &str,
    will_enable_stage_bridge: bool,
    will_temp_start_mcp: bool,
) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
    };

    let title = "AI on Stage 参加承認";
    let mut extra_lines = String::new();
    if will_enable_stage_bridge {
        extra_lines.push_str("\n・設定「AI on Stage 連携（立ち絵・音声公開）」を有効にします");
    }
    if will_temp_start_mcp {
        extra_lines.push_str(
            "\n・設定「ローカル MCP サーバー」も有効になります（他のローカル MCP クライアントからも接続可能になります）",
        );
    }
    let extra_section = if extra_lines.is_empty() {
        String::new()
    } else {
        format!("\n\nあわせて行う操作:{}", extra_lines)
    };
    let body = format!(
        "AI on Stage へマスコットを参加させますか？\n\n\
         接続先プロセス: {} (PID: {})\n\
         実行ファイル: {}\n\n\
         許可する範囲:\n\
         ・表示名 / 立ち絵 / 感情 / 口パク素材\n\
         ・専用声のレンダリング（参照音声ファイル本体は渡しません）\n\
         ・舞台での投稿・リレー参加（短命トークン発行・離脱時および取り消しで即破棄）{}",
        proc_name, pid, exe_path, extra_section
    );
    let title_w: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
    let body_w: Vec<u16> = OsStr::new(&body).encode_wide().chain(Some(0)).collect();
    let res = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            body_w.as_ptr(),
            title_w.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND,
        )
    };
    res == IDYES
}

#[cfg(not(windows))]
fn show_stage_drop_approval_messagebox(
    _proc_name: &str,
    _pid: u32,
    _exe_path: &str,
    _will_enable_stage_bridge: bool,
    _will_temp_start_mcp: bool,
) -> bool {
    false
}

#[cfg(windows)]
fn is_left_mouse_button_down() -> bool {
    const VK_LBUTTON: i32 = 0x01;
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(vkey: i32) -> i16;
    }
    unsafe { (GetAsyncKeyState(VK_LBUTTON) as u16 & 0x8000) != 0 }
}

#[cfg(not(windows))]
fn is_left_mouse_button_down() -> bool {
    false
}

async fn post_drop_hover_to_stage(port: u16, hovering: bool, display_name: &str) {
    use tokio::io::AsyncWriteExt;
    let payload = json!({
        "hovering": hovering,
        "display_name": display_name,
    });
    let Ok(body_bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    let req = format!(
        "POST /internal/stage/drop_hover HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        port,
        body_bytes.len()
    );
    if let Ok(Ok(mut stream)) = tokio::time::timeout(
        Duration::from_millis(300),
        tokio::net::TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    {
        let _ = stream.write_all(req.as_bytes()).await;
        let _ = stream.write_all(&body_bytes).await;
    }
}

fn is_mascot_hovering_stage(
    main_win: &tauri::WebviewWindow,
    stage_info: &StageWindowInfoFile,
) -> bool {
    let Ok(pos) = main_win.outer_position() else {
        return false;
    };
    let Ok(size) = main_win.outer_size() else {
        return false;
    };
    let cx = pos.x + (size.width as i32) / 2;
    let cy = pos.y + (size.height as i32) / 2;
    let in_rect = cx >= stage_info.x
        && cx < stage_info.x.saturating_add(stage_info.width as i32)
        && cy >= stage_info.y
        && cy < stage_info.y.saturating_add(stage_info.height as i32);
    if !in_rect {
        return false;
    }
    #[cfg(windows)]
    {
        let self_hwnd = main_win.hwnd().map(|h| h.0 as isize).unwrap_or(0);
        if top_visible_window_pid_at(cx, cy, self_hwnd) != Some(stage_info.pid) {
            return false;
        }
    }
    true
}

#[tauri::command]
pub async fn check_stage_drop_after_drag(
    app: AppHandle,
    start_x: f64,
    start_y: f64,
) -> Result<StageDropCheckResult, String> {
    let none_res = || StageDropCheckResult {
        status: "none".to_string(),
        message: None,
        stage_pid: None,
        stage_process_name: None,
        stage_exe_path: None,
        drop_join_url: None,
    };
    if is_stage_participating() {
        return Ok(none_res());
    }
    let Some(main_win) = app.get_webview_window("main") else {
        return Ok(none_res());
    };
    let spec = provider::current_provider();
    let cfg = crate::load_config_internal(&app);
    let display_name = {
        let trimmed = cfg.avatar_name.trim();
        if trimmed.is_empty() {
            spec.display_name.to_string()
        } else {
            trimmed.to_string()
        }
    };

    // 1. 左マウスボタンが押されている間（ドラッグ中）はドロップ確定せず、ステージ上ホバー演出だけ送る
    let mut last_hover_port: Option<u16> = None;
    let mut last_hover_sent = false;
    for _ in 0..1200 {
        // 最大60秒安全上限
        if !is_left_mouse_button_down() {
            break;
        }
        if let Some(stage_info) = read_stage_window_info_safe() {
            let port = parse_loopback_drop_join_port(&stage_info.drop_join_url);
            let hovering = is_mascot_hovering_stage(&main_win, &stage_info);
            if hovering {
                if let Some(p) = port {
                    if !last_hover_sent || last_hover_port != Some(p) {
                        post_drop_hover_to_stage(p, true, &display_name).await;
                        last_hover_sent = true;
                        last_hover_port = Some(p);
                    }
                }
            } else if last_hover_sent {
                if let Some(p) = last_hover_port {
                    post_drop_hover_to_stage(p, false, &display_name).await;
                }
                last_hover_sent = false;
            }
        } else if last_hover_sent {
            if let Some(p) = last_hover_port {
                post_drop_hover_to_stage(p, false, &display_name).await;
            }
            last_hover_sent = false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // ドラッグ終了時にホバー枠を消去
    if last_hover_sent {
        if let Some(p) = last_hover_port {
            post_drop_hover_to_stage(p, false, &display_name).await;
        }
    }

    // 2. マウスを離した瞬間（ドロップ確定）に座標・移動距離・Z-order を最終検証
    let Ok(pos) = main_win.outer_position() else {
        return Ok(none_res());
    };
    let dist = ((pos.x as f64 - start_x).powi(2) + (pos.y as f64 - start_y).powi(2)).sqrt();
    if dist < STAGE_DROP_MIN_DRAG_DISTANCE_PX {
        return Ok(none_res());
    }
    let Some(stage_info) = read_stage_window_info_safe() else {
        return Ok(none_res());
    };
    if !is_mascot_hovering_stage(&main_win, &stage_info) {
        return Ok(none_res());
    }
    let Some((proc_name, exe_path)) = process_exe_path_by_pid(stage_info.pid) else {
        return Ok(none_res());
    };
    let push_available = crate::stage_push_client::is_local_stage_available();
    let latest_cfg = crate::load_config_internal(&app);
    let mcp_status = crate::mcp_server::get_status(&app);
    // Push 型（v0.2）が利用可能な場合はマスコット側のローカル MCP サーバー起動を要求せず、初回ホスト承認のみ確認する
    let will_enable_stage_bridge = !push_available && !latest_cfg.stage_bridge_enabled;
    let will_temp_start_mcp = !push_available && !mcp_status.running;
    let needs_approval = if push_available {
        !is_stage_host_approved(&exe_path)
    } else {
        stage_drop_requires_approval(
            is_stage_host_approved(&exe_path),
            latest_cfg.stage_bridge_enabled,
            mcp_status.running,
        )
    };
    if needs_approval {
        let pn = proc_name.clone();
        let ep = exe_path.clone();
        let pid = stage_info.pid;
        let approved = tokio::task::spawn_blocking(move || {
            show_stage_drop_approval_messagebox(
                &pn,
                pid,
                &ep,
                will_enable_stage_bridge,
                will_temp_start_mcp,
            )
        })
        .await
        .unwrap_or(false);
        if !approved {
            return Ok(StageDropCheckResult {
                status: "cancelled".to_string(),
                message: None,
                stage_pid: Some(stage_info.pid),
                stage_process_name: Some(proc_name),
                stage_exe_path: Some(exe_path),
                drop_join_url: Some(stage_info.drop_join_url),
            });
        }
        save_approved_stage_host(&exe_path);
        if will_enable_stage_bridge {
            let _ = crate::update_config_internal(&app, |c| {
                c.stage_bridge_enabled = true;
            });
        }
        if will_temp_start_mcp {
            let effective_tok = latest_cfg
                .mcp_auth_token
                .clone()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(crate::mcp_server::generate_auth_token);
            let _ = crate::update_config_internal(&app, |c| {
                c.mcp_enabled = true;
                if c.mcp_auth_token
                    .as_deref()
                    .map(|t| t.trim().is_empty())
                    .unwrap_or(true)
                {
                    c.mcp_auth_token = Some(effective_tok.clone());
                }
            });
            let started = crate::mcp_server::apply_config(
                &app,
                true,
                latest_cfg.mcp_port,
                Some(effective_tok),
            )
            .await;
            if !started.running {
                return Err(started.last_error.unwrap_or_else(|| {
                    "ローカル MCP サーバーの起動に失敗しました。".to_string()
                }));
            }
        }
    }
    // Push 型プロトコル v0.2（Issue #160）：AI on Stage の mcp_server.json が利用可能なら一方向 Push 参加を優先
    let msg = if push_available {
        crate::stage_push_client::start_push_participation_with_source(
            app.clone(),
            "drag_and_drop",
        )
        .await?
    } else {
        post_drop_join_to_stage(&app, &stage_info.drop_join_url).await?
    };
    Ok(StageDropCheckResult {
        status: "sent".to_string(),
        message: Some(msg),
        stage_pid: Some(stage_info.pid),
        stage_process_name: Some(proc_name),
        stage_exe_path: Some(exe_path),
        drop_join_url: Some(stage_info.drop_join_url),
    })
}

#[tauri::command]
pub async fn approve_and_send_stage_drop_join(
    app: AppHandle,
    stage_exe_path: String,
    drop_join_url: String,
) -> Result<String, String> {
    save_approved_stage_host(&stage_exe_path);
    post_drop_join_to_stage(&app, &drop_join_url).await
}

#[tauri::command]
pub fn revoke_stage_drop_approvals_cmd() -> Result<(), String> {
    revoke_stage_drop_approvals();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn make_rgba_png(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            rgba.extend_from_slice(&px);
        }
        encode_rgba_to_png(w, h, &rgba).unwrap()
    }

    #[test]
    fn normalizes_emotions_with_neutral_fallback() {
        assert_eq!(normalize_stage_emotion("happy"), "happy");
        assert_eq!(normalize_stage_emotion("JOY"), "happy");
        assert_eq!(normalize_stage_emotion("warm"), "gentle");
        assert_eq!(normalize_stage_emotion("thinking"), "serious");
        assert_eq!(normalize_stage_emotion("unknown_mood"), "neutral");
    }

    #[test]
    fn composites_parts_mode_base_and_mouth_into_full_png_sprites() {
        let dir = std::env::temp_dir().join(format!("dm_stage_bridge_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();

        // parts モード（ベース close.png + 感情ベース emotion_happy_base.png + 透過口パーツ）
        let base_png = make_rgba_png(16, 16, [20, 40, 80, 255]);
        let happy_png = make_rgba_png(16, 16, [200, 120, 60, 255]);
        let mouth_open = make_rgba_png(16, 16, [255, 0, 0, 128]); // 半透明赤オーバーレイ
        fs::write(dir.join("close.png"), &base_png).unwrap();
        fs::write(dir.join("emotion_happy_base.png"), &happy_png).unwrap();
        fs::write(dir.join("mouth_open.png"), &mouth_open).unwrap();

        let prof = build_stage_profile_from_dir(&dir, "ラッキー", "#7c3aed", "Muse Mascot", true);
        assert_eq!(prof.stage_protocol_version, "0.1");
        assert!(prof.profile_revision.starts_with("rev_"));
        assert!(prof.capabilities.contains(&"avatar_assets".to_string()));
        assert!(prof.capabilities.contains(&"render_voice".to_string()));
        // neutral(closed, open) + happy(closed, open) = 4 枚
        assert_eq!(prof.avatar_sprites.len(), 4);
        assert!(prof
            .avatar_sprites
            .iter()
            .any(|s| s.emotion == "neutral" && s.mouth == "open"));
        assert!(prof
            .avatar_sprites
            .iter()
            .any(|s| s.emotion == "happy" && s.mouth == "open"));

        // 合成 PNG の画素が半透明アルファブレンドされていることを確認
        let happy_open = prof
            .avatar_sprites
            .iter()
            .find(|s| s.emotion == "happy" && s.mouth == "open")
            .unwrap();
        let decoded = BASE64_STANDARD.decode(&happy_open.data_base64).unwrap();
        let (w, h, rgba) = decode_png_rgba_bounded(&decoded).unwrap();
        assert_eq!((w, h), (16, 16));
        assert!(rgba[0] > 200); // ベース(200)に赤(255, a=128)が合成されている
        assert_eq!(rgba[3], 255);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_stage_render_burst_rate_limit() {
        let mut rl = StageRenderRateLimiter::default();
        let t0 = Instant::now();
        assert!(rl.check_and_record(t0).is_ok());
        // 100ms 後の連打は拒否
        assert!(rl.check_and_record(t0 + Duration::from_millis(100)).is_err());
        // 600ms 後は許可
        assert!(rl.check_and_record(t0 + Duration::from_millis(600)).is_ok());
    }

    #[test]
    fn manages_stage_participation_lease_renew_stale_leave_and_ttl_expiry() {
        let mut mgr = StageParticipationManager::default();
        let t0 = Instant::now();

        let (r1, newly) = mgr.enter(t0, "AI on Stage", 30, true);
        assert!(r1.active);
        assert!(newly);
        assert!(r1.mascot_hidden);
        let id1 = r1.lease_id.clone().unwrap();

        // 二重 enter でも最初の was_main_visible=true が保持される
        let (r2, newly2) = mgr.enter(t0 + Duration::from_secs(5), "AI on Stage", 30, false);
        assert!(!newly2);
        let id2 = r2.lease_id.clone().unwrap();
        assert_ne!(id1, id2);

        // 旧 lease_id での leave は無視され、現行リースは維持される
        let (stale_resp, exited_stale, _) = mgr.leave(Some(&id1), "old_leave");
        assert!(stale_resp.active);
        assert!(!exited_stale);

        // 現行 lease_id の renew 成功
        let renewed = mgr.renew(t0 + Duration::from_secs(10), &id2, 45).unwrap();
        assert!(renewed.active);
        assert_eq!(renewed.expires_in_secs, 45);

        // TTL 期限切れで was_main_visible=true が返り自動復帰対象となる
        assert!(mgr.expire_if_needed(t0 + Duration::from_secs(30)).is_none());
        let restored = mgr.expire_if_needed(t0 + Duration::from_secs(60));
        assert_eq!(restored, Some(true));
        assert!(!mgr.is_active(t0 + Duration::from_secs(60)));
    }

    #[test]
    fn issue149_stage_profile_declares_wake_session_and_cooldown_enforced() {
        let dir = std::env::temp_dir().join(format!(
            "muse_stage_wake_cap_test_{}",
            uuid::Uuid::new_v4()
        ));
        let _ = fs::create_dir_all(&dir);
        let profile = build_stage_profile_from_dir(&dir, "ラッキー", "#7c3aed", "Muse", false);
        assert!(profile.capabilities.contains(&"wake_session".to_string()));
        let _ = fs::remove_dir_all(&dir);

        let mut wm = StageWakeManager::default();
        let t0 = Instant::now();
        assert!(wm.check_cooldown(t0, Some("job-1")).is_none());
        wm.record_attempt(t0, true, Some("job-1"));
        assert!(wm.already_focused("job-1"));
        assert!(!wm.already_focused("job-2"));
        assert!(wm.check_cooldown(t0 + Duration::from_secs(5), Some("job-1")).is_some());
        assert!(wm
            .check_cooldown(t0 + Duration::from_secs(STAGE_WAKE_COOLDOWN_SECS), Some("job-1"))
            .is_none());

        let r_flash = build_wake_session_response(
            "gemini",
            "Gemini",
            true,
            false,
            true,
            true,
            0,
            "click_flashing_taskbar",
        );
        assert_eq!(r_flash.next_action_code, "click_flashing_taskbar");
        assert!(r_flash.next_action_text.contains("Gemini"));
        assert!(r_flash.next_action_text.contains("タスクバー"));
    }

    #[test]
    fn issue152_drop_join_exchange_code_is_one_time_and_loopback_url_validated() {
        assert_eq!(
            parse_loopback_drop_join_port("http://127.0.0.1:18870/internal/stage/drop_join"),
            Some(18870)
        );
        assert_eq!(
            parse_loopback_drop_join_port("http://localhost:18871/internal/stage/drop_join"),
            Some(18871)
        );
        assert_eq!(
            parse_loopback_drop_join_port("http://192.168.1.10:18870/internal/stage/drop_join"),
            None
        );
        assert_eq!(
            parse_loopback_drop_join_port("http://127.0.0.1:0/internal/stage/drop_join"),
            None
        );
        assert_eq!(
            parse_loopback_drop_join_port("http://127.0.0.1:18870/internal/stage/drop_join?x=1"),
            None
        );

        let code = issue_stage_drop_exchange_code();
        assert!(code.starts_with("drop_"));
        let short_token = exchange_code_for_short_token(&code).expect("first exchange succeeds");
        assert!(short_token.starts_with("st_"));
        assert!(is_valid_stage_short_token(&short_token));
        // 1回限りの引換コードは2回目で拒否される
        assert!(exchange_code_for_short_token(&code).is_none());
        // メモリ内トークン破棄で短命トークンが無効化される（実環境の承認ファイルには触れない）
        clear_stage_drop_pairing_memory();
        assert!(!is_valid_stage_short_token(&short_token));

        // 承認済みホストであっても手動OFF（stage_bridge / mcp）時は必ず再確認が必要
        assert!(!stage_drop_requires_approval(true, true, true));
        assert!(stage_drop_requires_approval(true, false, true));
        assert!(stage_drop_requires_approval(true, true, false));
        assert!(stage_drop_requires_approval(false, true, true));
    }
}
