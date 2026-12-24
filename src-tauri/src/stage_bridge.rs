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
        "voice_hint": profile.voice_hint,
        "capabilities": profile.capabilities,
    })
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
}
