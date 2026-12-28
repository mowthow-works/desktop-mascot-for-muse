//! `speech_core` — Desktop Mascot 内蔵 speech.cpp 音声調停コア（Issue #117 Phase 1）
//!
//! トランスポート非依存のサービス層として設計されており、マスコット内部の直接ローカル IPC
//! （`speech_host`）からだけでなく、将来の外部向け MCP ファサード（オプトイン＋レート制限付き）
//! からも同一 API 契約（`synthesize` / `cancel` / `status` / 再生ターン Lease / `add_voice`）を
//! 呼び出せる構造を維持する。

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering as CmpOrdering;
use std::collections::{BinaryHeap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const IPC_PROTOCOL_VERSION: u32 = 2;
pub const SPEECH_CPP_PINNED_VERSION: &str = "0.17.0";
pub const SPEECH_CPP_WIN_ZIP_NAME: &str = "speech-0.17.0-windows-x64-vulkan.zip";
pub const SPEECH_CPP_WIN_ZIP_SHA256: &str =
    "eafa1bbf43f8d5476fc0c3c11a2d5d1eae0ffb845ca691fc76d449e6df050dda";
pub const SPEECH_CPP_WIN_ZIP_URL: &str =
    "https://github.com/nyosegawa/speech.cpp/releases/download/v0.17.0/speech-0.17.0-windows-x64-vulkan.zip";

pub const DEFAULT_SPEECH_MODEL: &str = "irodori-tts-v5-mf:q8_0";
pub const SPEECH_MODEL_Q8_0: &str = "irodori-tts-v5-mf:q8_0";
pub const SPEECH_MODEL_F16: &str = "irodori-tts-v5-mf:f16";
/// 参照音声の声質設計（Voice Design / `voice_caption`）専用モデル（通常版 v5・40 ステップ・1.66 GB）。
pub const VOICE_DESIGN_SPEECH_MODEL: &str = "irodori-tts-v5:q8_0";
pub const ALLOWED_SPEECH_MODELS: &[&str] = &[SPEECH_MODEL_Q8_0, SPEECH_MODEL_F16];

pub const DEFAULT_MONOLOGUE_MAX_WAIT_SEC: f64 = 30.0;
pub const MAX_MONOLOGUE_WAIT_CAP_SEC: f64 = 60.0;
pub const DEFAULT_PRIORITY_MAX_WAIT_SEC: f64 = 60.0;
pub const MAX_PRIORITY_WAIT_CAP_SEC: f64 = 300.0;
pub const DEFAULT_SYNTH_QUEUE_MAX_SIZE: usize = 32;
pub const DEFAULT_PLAYBACK_LEASE_SEC: f64 = 15.0;
pub const MIN_PLAYBACK_LEASE_SEC: f64 = 1.0;
pub const MAX_PLAYBACK_LEASE_SEC: f64 = 30.0;
pub const DEFAULT_PREEMPT_GRACE_SEC: f64 = 1.0;
pub const DEFAULT_PLAYBACK_WATCH_TIMEOUT_SEC: f64 = 10.0;
pub const MIN_PLAYBACK_WATCH_TIMEOUT_SEC: f64 = 0.05;
pub const MAX_PLAYBACK_WATCH_TIMEOUT_SEC: f64 = 25.0;

pub const WORKER_BACKOFF_DELAYS_MS: &[u64] = &[1000, 3000, 10000];
pub const WORKER_MAX_CONSECUTIVE_FAILURES: u32 = 3;
pub const WORKER_READY_TIMEOUT_SEC: u64 = 90;
pub const WORKER_ADD_VOICE_TIMEOUT_SEC: u64 = 30;
pub const WORKER_SYNTH_IDLE_TIMEOUT_SEC: u64 = 45;
pub const WORKER_CANCEL_GRACE_MS: u64 = 3000;
/// PCM ストリーミング配信の集約粒度（初回チャンクは低 TTFA 優先で 50ms、2 チャンク目以降はイベント負荷を抑える 100ms）
pub const PCM_STREAM_FIRST_CHUNK_MS: u64 = 50;
pub const PCM_STREAM_TARGET_CHUNK_MS: u64 = 100;
pub const VRAM_REQUIRED_MIB_Q8_0: u64 = 2200;
pub const VRAM_REQUIRED_MIB_F16: u64 = 3800;
/// 共有ワーカー（speech.exe）がすでに VRAM へモデルをロード済み（worker_state == "ready"）のときの
/// 残余ヘッドルーム逼迫判定閾値（MiB）。
/// GTX 1650 (4096 MiB) 実機では q8_0 ロード後の通常空き VRAM は約 1732 MiB あり、
/// 300 MiB 未満は他 GPU アプリによる顕著な圧迫・Shared RAM スピル直前の危険域とみなす。
pub const VRAM_LOADED_HEADROOM_MIN_MIB: u64 = 300;
/// ロード済みモデルの概算 VRAM 占有量（MiB）。上位モデル切替時の追加必要分算出に使用。
pub const VRAM_LOADED_FOOTPRINT_MIB_Q8_0: u64 = 1900;
pub const VRAM_LOADED_FOOTPRINT_MIB_F16: u64 = 3500;

// ==========================================
// モデル検証（Q4_K 禁止・許可モデル固定）
// ==========================================

pub fn validate_and_normalize_speech_model(raw: Option<&str>) -> Result<String, String> {
    let trimmed = raw.unwrap_or("").trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_SPEECH_MODEL.to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("q4_k") || lower.contains("q4k") {
        return Err(
            "q4_k 量子化は長文末尾の反復劣化（CER 15.6%）が確認されているため使用できません。q8_0 または f16 を選択してください。"
                .to_string(),
        );
    }
    match lower.as_str() {
        "irodori-tts-v5-mf" | "irodori-tts-v5-mf:q8_0" | "q8_0" => {
            Ok(SPEECH_MODEL_Q8_0.to_string())
        }
        "irodori-tts-v5-mf:f16" | "f16" => Ok(SPEECH_MODEL_F16.to_string()),
        _ => Err(format!(
            "未対応の speech.cpp モデル指定です: '{}'（対応: {} / {}）",
            trimmed, SPEECH_MODEL_Q8_0, SPEECH_MODEL_F16
        )),
    }
}

/// `speech.cpp` へ渡すモデル名（既定 `irodori-tts-v5-mf:q8_0` / `irodori-tts-v5:q8_0` はカタログ名へ正規化）
pub fn speech_cli_model_arg(normalized_model: &str) -> &str {
    if normalized_model == SPEECH_MODEL_Q8_0 {
        "irodori-tts-v5-mf"
    } else if normalized_model == VOICE_DESIGN_SPEECH_MODEL {
        "irodori-tts-v5"
    } else {
        normalized_model
    }
}

// ==========================================
// 純粋 Rust SHA-256（FIPS 180-4、外部クレート不要）
// ==========================================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub struct Sha256Hasher {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256Hasher {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            out.push_str(&format!("{:08x}", word));
        }
        out
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256Hasher::new();
    h.update(bytes);
    h.finalize_hex()
}

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path)
        .map_err(|e| format!("SHA-256 検証対象ファイルを開けません ({}): {}", path.display(), e))?;
    let mut hasher = Sha256Hasher::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("ファイル読み込みに失敗しました: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

// ==========================================
// GPU デバイス列挙・ディスクリート GPU 自動選出
// ==========================================

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SpeechDevice {
    pub name: String,
    pub description: String,
    /// "gpu" (discrete) | "igpu" (integrated) | "cpu"
    pub kind: String,
    #[serde(default)]
    pub memory_total: u64,
    #[serde(default)]
    pub memory_free: u64,
}

#[derive(Deserialize)]
struct SpeechDevicesPayload {
    #[serde(default)]
    devices: Vec<SpeechDevice>,
}

pub fn parse_speech_devices_json(raw: &str) -> Result<Vec<SpeechDevice>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let parsed: SpeechDevicesPayload = serde_json::from_str(trimmed)
        .map_err(|e| format!("speech devices JSON の解析に失敗しました: {}", e))?;
    Ok(parsed.devices)
}

/// ディスクリート GPU（`kind == "gpu"`）を最優先に、空き VRAM が最大のデバイスを選出する。
/// 明示指定（`preferred` が `"auto"` 以外かつ一致デバイス存在）がある場合はそちらを優先する。
pub fn select_best_speech_device(
    devices: &[SpeechDevice],
    preferred: Option<&str>,
) -> Option<SpeechDevice> {
    if devices.is_empty() {
        return None;
    }
    if let Some(pref) = preferred.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if !pref.eq_ignore_ascii_case("auto") {
            if let Some(found) = devices
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(pref))
            {
                return Some(found.clone());
            }
        }
    }

    let kind_rank = |k: &str| -> u8 {
        match k.to_ascii_lowercase().as_str() {
            "gpu" => 0,
            "igpu" => 1,
            _ => 2,
        }
    };

    devices
        .iter()
        .min_by(|a, b| {
            kind_rank(&a.kind)
                .cmp(&kind_rank(&b.kind))
                .then_with(|| b.memory_free.cmp(&a.memory_free))
                .then_with(|| b.memory_total.cmp(&a.memory_total))
        })
        .cloned()
}

pub fn is_vulkan_loader_available() -> bool {
    #[cfg(target_os = "windows")]
    {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        let sys32 = PathBuf::from(&sys_root).join("System32").join("vulkan-1.dll");
        if sys32.is_file() {
            return true;
        }
        let syswow = PathBuf::from(&sys_root).join("SysWOW64").join("vulkan-1.dll");
        syswow.is_file()
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

pub fn enumerate_speech_devices(speech_exe: &Path) -> Result<Vec<SpeechDevice>, String> {
    let mut cmd = Command::new(speech_exe);
    cmd.args(["devices", "--json"])
        .env("SPEECH_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let output = cmd
        .output()
        .map_err(|e| format!("speech devices の実行に失敗しました: {}", e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("speech devices が異常終了しました (code={:?})", output.status.code())
        } else {
            format!("speech devices エラー: {}", stderr)
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_speech_devices_json(&stdout)
}

pub fn parse_fetched_models_table(raw: &str) -> Vec<String> {
    let mut fetched = Vec::new();
    for line in raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 5 {
            // 例: irodori-tts-v5-mf  q8_0  1.65  GB  yes  synthesis  ja
            let name = parts[0];
            let has_yes = parts.iter().any(|p| p.eq_ignore_ascii_case("yes"));
            if !has_yes {
                continue;
            }
            if name.starts_with("irodori-tts-v5-mf") {
                if let Ok(norm) = validate_and_normalize_speech_model(Some(name)) {
                    if !fetched.contains(&norm) {
                        fetched.push(norm);
                    }
                }
            } else if name.eq_ignore_ascii_case("irodori-tts-v5")
                || name.eq_ignore_ascii_case(VOICE_DESIGN_SPEECH_MODEL)
            {
                let vd = VOICE_DESIGN_SPEECH_MODEL.to_string();
                if !fetched.contains(&vd) {
                    fetched.push(vd);
                }
            }
        }
    }
    fetched
}

pub fn query_fetched_speech_models(speech_exe: &Path) -> Vec<String> {
    let mut cmd = Command::new(speech_exe);
    cmd.arg("models")
        .env("SPEECH_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    match cmd.output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            parse_fetched_models_table(&stdout)
        }
        _ => Vec::new(),
    }
}

pub fn query_speech_binary_version(speech_exe: &Path) -> Option<String> {
    let mut cmd = Command::new(speech_exe);
    cmd.arg("--version")
        .env("SPEECH_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

// ==========================================
// 共有サービス API 型（将来 MCP ファサード接点）
// ==========================================

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CallerKind {
    InternalMascot,
    ExternalMcp,
}

impl Default for CallerKind {
    fn default() -> Self {
        CallerKind::InternalMascot
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TtsPriority {
    Reply,
    Notice,
    Monologue,
}

impl Default for TtsPriority {
    fn default() -> Self {
        TtsPriority::Reply
    }
}

impl TtsPriority {
    pub fn rank(self) -> u8 {
        match self {
            TtsPriority::Reply => 0,
            TtsPriority::Notice => 1,
            TtsPriority::Monologue => 2,
        }
    }

    pub fn from_str_lossy(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("monologue") => TtsPriority::Monologue,
            Some("notice") => TtsPriority::Notice,
            _ => TtsPriority::Reply,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TtsPriority::Reply => "reply",
            TtsPriority::Notice => "notice",
            TtsPriority::Monologue => "monologue",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SpeakRequest {
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub caller_kind: CallerKind,
    #[serde(default)]
    pub priority: TtsPriority,
    pub text: String,
    #[serde(default)]
    pub voice: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub max_wait_sec: Option<f64>,
    /// 乱数 seed（参照音声作成のテイク生成用。同一 seed・同一入力で同一音声が再現される）。
    #[serde(default)]
    pub seed: Option<u64>,
    /// 参照音声ファイル（`.voice.gguf` / `.wav`）の絶対パス。ホスト側で未ロード時に `voice` 名で遅延登録する。
    #[serde(default)]
    pub voice_path: Option<String>,
    /// 声質設計テキスト（`irodori-tts-v5` 通常版の `voice_caption`。`voice="none"` のみ有効）。
    #[serde(default)]
    pub voice_caption: Option<String>,
}

/// 声質設計（Voice Design：`irodori-tts-v5:q8_0` 一時切替）専用のリクエスト。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct VoiceDesignTakeRequest {
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub client_id: String,
    pub text: String,
    pub voice_caption: String,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub max_wait_sec: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SpeechStreamEvent {
    Meta {
        sample_rate: u32,
        channels: u16,
        bits_per_sample: u16,
    },
    Chunk {
        seq: u64,
        pcm: String,
    },
    End {
        stop: String,
        #[serde(default)]
        total_pcm_bytes: usize,
    },
    Skipped,
    Error {
        message: String,
    },
}

/// 細かい PCM チャンクを適切な粒度（初回 50ms / 後続 100ms）へ束ね、厳密単調増加な `seq` を付与する集約器。
pub struct PcmChunkCoalescer {
    sample_rate: u32,
    next_seq: u64,
    buf: Vec<u8>,
}

impl PcmChunkCoalescer {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000),
            next_seq: 0,
            buf: Vec::new(),
        }
    }

    fn target_bytes(&self) -> usize {
        let ms = if self.next_seq == 0 {
            PCM_STREAM_FIRST_CHUNK_MS
        } else {
            PCM_STREAM_TARGET_CHUNK_MS
        };
        let raw = ((self.sample_rate as u64).saturating_mul(2).saturating_mul(ms) / 1000) as usize;
        // 16-bit PCM モノラル（2 バイト/サンプル）境界へ揃える
        raw.max(2) & !1
    }

    pub fn push(&mut self, pcm: &[u8]) -> Option<(u64, Vec<u8>)> {
        if pcm.is_empty() {
            return None;
        }
        self.buf.extend_from_slice(pcm);
        let threshold = self.target_bytes();
        if self.buf.len() >= threshold {
            // 16-bit PCM 境界を崩さないよう偶数バイト分だけ切り出す
            let emit_len = self.buf.len() & !1;
            if emit_len == 0 {
                return None;
            }
            let out: Vec<u8> = self.buf.drain(..emit_len).collect();
            let seq = self.next_seq;
            self.next_seq = self.next_seq.saturating_add(1);
            return Some((seq, out));
        }
        None
    }

    pub fn flush(&mut self) -> Option<(u64, Vec<u8>)> {
        let emit_len = self.buf.len() & !1;
        if emit_len == 0 {
            self.buf.clear();
            return None;
        }
        let out: Vec<u8> = self.buf.drain(..emit_len).collect();
        self.buf.clear();
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        Some((seq, out))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CancelRequest {
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ActiveLeaseInfo {
    pub lease_id: String,
    pub client_id: String,
    pub priority: String,
    pub preempted: bool,
    pub expires_in_sec: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SpeechHostStatus {
    pub ipc_protocol_version: u32,
    pub app_version: String,
    pub worker_state: String, // "ready" | "starting" | "stopped" | "error"
    pub speech_version: Option<String>,
    pub model: String,
    pub selected_device: Option<String>,
    pub available_devices: Vec<SpeechDevice>,
    pub queue_depth: usize,
    pub active_synth_client: Option<String>,
    pub active_lease: Option<ActiveLeaseInfo>,
    #[serde(default)]
    pub playback_waiter_count: usize,
    pub loaded_voices: Vec<String>,
    pub last_error: Option<String>,
    #[serde(default)]
    pub vram_free_mib: Option<u64>,
    #[serde(default)]
    pub vram_total_mib: Option<u64>,
    #[serde(default)]
    pub vram_required_mib: u64,
    #[serde(default)]
    pub local_tts_bridge_running: bool,
    #[serde(default)]
    pub vram_warning: Option<String>,
    #[serde(default)]
    pub voice_design_active: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PlaybackAcquireRequest {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub priority: TtsPriority,
    #[serde(default)]
    pub lease_sec: Option<f64>,
    #[serde(default)]
    pub max_wait_sec: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PlaybackRenewRequest {
    pub lease_id: String,
    #[serde(default)]
    pub extend_sec: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PlaybackReleaseRequest {
    pub lease_id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AddVoiceRequest {
    pub name: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ReconfigureRequest {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
}

pub fn check_ipc_protocol_compatibility(client_version: u32) -> Result<(), String> {
    if client_version == IPC_PROTOCOL_VERSION {
        Ok(())
    } else {
        Err(format!(
            "共有音声ホストとの IPC プロトコルバージョンが一致しません（ホスト: v{}, クライアント: v{}）。Muse / Gemini 両マスコットを終了してから再起動してください。",
            IPC_PROTOCOL_VERSION, client_version
        ))
    }
}

// ==========================================
// 優先度付き直列合成キュー（reply > notice > monologue + cancel 割込み）
// ==========================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SynthSlotAcquireOutcome {
    Acquired,
    Expired,
    QueueFull,
    Cancelled,
}

struct QueueWaiter {
    rank: u8,
    seq: u64,
    request_id: String,
    client_id: String,
    cancelled: Arc<AtomicBool>,
}

impl PartialEq for QueueWaiter {
    fn eq(&self, other: &Self) -> bool {
        self.rank == other.rank && self.seq == other.seq
    }
}
impl Eq for QueueWaiter {}
impl PartialOrd for QueueWaiter {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}
impl Ord for QueueWaiter {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        // BinaryHeap は最大ヒープなので、rank 小・seq 小が先頭になるよう反転
        other
            .rank
            .cmp(&self.rank)
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

struct ActiveSynthSlot {
    request_id: String,
    client_id: String,
    priority: TtsPriority,
    cancel_flag: Arc<AtomicBool>,
}

struct SynthQueueInner {
    active: Option<ActiveSynthSlot>,
    seq: u64,
    waiters: BinaryHeap<QueueWaiter>,
    max_queue_size: usize,
}

pub struct PrioritySynthQueue {
    inner: Mutex<SynthQueueInner>,
    cond: Condvar,
    on_active_cancel: Mutex<Option<Arc<dyn Fn(&str) + Send + Sync>>>,
}

impl PrioritySynthQueue {
    pub fn new(max_queue_size: usize) -> Self {
        Self {
            inner: Mutex::new(SynthQueueInner {
                active: None,
                seq: 0,
                waiters: BinaryHeap::new(),
                max_queue_size: max_queue_size.max(1),
            }),
            cond: Condvar::new(),
            on_active_cancel: Mutex::new(None),
        }
    }

    pub fn set_active_cancel_hook(&self, hook: Arc<dyn Fn(&str) + Send + Sync>) {
        if let Ok(mut g) = self.on_active_cancel.lock() {
            *g = Some(hook);
        }
    }

    fn fire_cancel_hook(&self, req_id: &str) {
        let hook_opt = self.on_active_cancel.lock().ok().and_then(|g| g.clone());
        if let Some(hook) = hook_opt {
            hook(req_id);
        }
    }

    fn clamp_wait(priority: TtsPriority, requested: Option<f64>) -> Duration {
        let cap = if priority == TtsPriority::Monologue {
            MAX_MONOLOGUE_WAIT_CAP_SEC
        } else {
            MAX_PRIORITY_WAIT_CAP_SEC
        };
        let default_sec = if priority == TtsPriority::Monologue {
            DEFAULT_MONOLOGUE_MAX_WAIT_SEC
        } else {
            DEFAULT_PRIORITY_MAX_WAIT_SEC
        };
        let sec = requested
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(default_sec)
            .min(cap);
        Duration::from_secs_f64(sec)
    }

    fn prune_cancelled(waiters: &mut BinaryHeap<QueueWaiter>) {
        while let Some(top) = waiters.peek() {
            if top.cancelled.load(Ordering::Acquire) {
                waiters.pop();
            } else {
                break;
            }
        }
    }

    fn live_waiters(waiters: &BinaryHeap<QueueWaiter>) -> usize {
        waiters
            .iter()
            .filter(|w| !w.cancelled.load(Ordering::Acquire))
            .count()
    }

    pub fn acquire_slot(
        &self,
        request_id: &str,
        client_id: &str,
        priority: TtsPriority,
        max_wait_sec: Option<f64>,
    ) -> (SynthSlotAcquireOutcome, Arc<AtomicBool>) {
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let deadline = Instant::now() + Self::clamp_wait(priority, max_wait_sec);

        let mut cancel_active_req_id: Option<String> = None;
        let mut g = self.inner.lock().unwrap();
        Self::prune_cancelled(&mut g.waiters);

        // Reply 到着時に Monologue が合成中であれば即座にキャンセル割込みを発火
        if priority == TtsPriority::Reply {
            if let Some(ref active) = g.active {
                if active.priority == TtsPriority::Monologue
                    && !active.cancel_flag.swap(true, Ordering::AcqRel)
                {
                    cancel_active_req_id = Some(active.request_id.clone());
                }
            }
        }

        if g.active.is_none() && g.waiters.is_empty() {
            g.active = Some(ActiveSynthSlot {
                request_id: request_id.to_string(),
                client_id: client_id.to_string(),
                priority,
                cancel_flag: cancel_flag.clone(),
            });
            drop(g);
            if let Some(cid) = cancel_active_req_id {
                self.fire_cancel_hook(&cid);
            }
            return (SynthSlotAcquireOutcome::Acquired, cancel_flag);
        }

        if Self::live_waiters(&g.waiters) >= g.max_queue_size {
            drop(g);
            if let Some(cid) = cancel_active_req_id {
                self.fire_cancel_hook(&cid);
            }
            return (SynthSlotAcquireOutcome::QueueFull, cancel_flag);
        }

        g.seq = g.seq.saturating_add(1);
        let my_seq = g.seq;
        g.waiters.push(QueueWaiter {
            rank: priority.rank(),
            seq: my_seq,
            request_id: request_id.to_string(),
            client_id: client_id.to_string(),
            cancelled: cancel_flag.clone(),
        });

        if let Some(cid) = cancel_active_req_id {
            drop(g);
            self.fire_cancel_hook(&cid);
            g = self.inner.lock().unwrap();
        }

        loop {
            Self::prune_cancelled(&mut g.waiters);
            if cancel_flag.load(Ordering::Acquire) {
                self.cond.notify_all();
                return (SynthSlotAcquireOutcome::Cancelled, cancel_flag);
            }
            if g.active.is_none() {
                if let Some(top) = g.waiters.peek() {
                    if top.seq == my_seq {
                        g.waiters.pop();
                        g.active = Some(ActiveSynthSlot {
                            request_id: request_id.to_string(),
                            client_id: client_id.to_string(),
                            priority,
                            cancel_flag: cancel_flag.clone(),
                        });
                        return (SynthSlotAcquireOutcome::Acquired, cancel_flag);
                    }
                }
            }

            let now = Instant::now();
            if now >= deadline {
                cancel_flag.store(true, Ordering::Release);
                Self::prune_cancelled(&mut g.waiters);
                self.cond.notify_all();
                return (SynthSlotAcquireOutcome::Expired, cancel_flag);
            }
            let remaining = deadline - now;
            let (guard, _) = self.cond.wait_timeout(g, remaining).unwrap();
            g = guard;
        }
    }

    pub fn release_slot(&self, request_id: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(ref active) = g.active {
            if active.request_id == request_id {
                g.active = None;
            }
        }
        Self::prune_cancelled(&mut g.waiters);
        self.cond.notify_all();
    }

    pub fn cancel(&self, req: &CancelRequest) -> Vec<String> {
        let mut cancelled_ids = Vec::new();
        let mut active_to_interrupt: Option<String> = None;

        {
            let mut g = self.inner.lock().unwrap();
            for w in g.waiters.iter() {
                let match_req = req
                    .request_id
                    .as_deref()
                    .map(|id| w.request_id == id)
                    .unwrap_or(false);
                let match_client = req
                    .client_id
                    .as_deref()
                    .map(|cid| w.client_id == cid)
                    .unwrap_or(false);
                if match_req || match_client {
                    if !w.cancelled.swap(true, Ordering::AcqRel) {
                        cancelled_ids.push(w.request_id.clone());
                    }
                }
            }
            if let Some(ref active) = g.active {
                let match_req = req
                    .request_id
                    .as_deref()
                    .map(|id| active.request_id == id)
                    .unwrap_or(false);
                let match_client = req
                    .client_id
                    .as_deref()
                    .map(|cid| active.client_id == cid)
                    .unwrap_or(false);
                if match_req || match_client {
                    active.cancel_flag.store(true, Ordering::Release);
                    active_to_interrupt = Some(active.request_id.clone());
                    cancelled_ids.push(active.request_id.clone());
                }
            }
            Self::prune_cancelled(&mut g.waiters);
            self.cond.notify_all();
        }

        if let Some(id) = active_to_interrupt {
            self.fire_cancel_hook(&id);
        }
        cancelled_ids
    }

    pub fn cancel_all(&self) -> Vec<String> {
        let mut cancelled_ids = Vec::new();
        let mut active_to_interrupt: Option<String> = None;

        {
            let mut g = self.inner.lock().unwrap();
            for w in g.waiters.iter() {
                if !w.cancelled.swap(true, Ordering::AcqRel) {
                    cancelled_ids.push(w.request_id.clone());
                }
            }
            if let Some(ref active) = g.active {
                active.cancel_flag.store(true, Ordering::Release);
                active_to_interrupt = Some(active.request_id.clone());
                cancelled_ids.push(active.request_id.clone());
            }
            Self::prune_cancelled(&mut g.waiters);
            self.cond.notify_all();
        }

        if let Some(id) = active_to_interrupt {
            self.fire_cancel_hook(&id);
        }
        cancelled_ids
    }

    pub fn queue_depth_and_active(&self) -> (usize, Option<String>) {
        let g = self.inner.lock().unwrap();
        let depth = Self::live_waiters(&g.waiters);
        let active_client = g.active.as_ref().map(|a| a.client_id.clone());
        (depth, active_client)
    }
}

// ==========================================
// 再生ターン Lease 調停（TTL 自動回収・reply→monologue バージイン）
// ==========================================

#[derive(Clone, Debug)]
struct ActivePlaybackLease {
    lease_id: String,
    client_id: String,
    priority: TtsPriority,
    expires_at: Instant,
    preempted: bool,
    preempt_deadline: Option<Instant>,
}

struct LeaseWaiter {
    rank: u8,
    seq: u64,
    cancelled: Arc<AtomicBool>,
}

impl PartialEq for LeaseWaiter {
    fn eq(&self, other: &Self) -> bool {
        self.rank == other.rank && self.seq == other.seq
    }
}
impl Eq for LeaseWaiter {}
impl PartialOrd for LeaseWaiter {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}
impl Ord for LeaseWaiter {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        other
            .rank
            .cmp(&self.rank)
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

struct PlaybackTurnInner {
    active: Option<ActivePlaybackLease>,
    seq: u64,
    waiters: BinaryHeap<LeaseWaiter>,
    preempt_grace: Duration,
    shutdown: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlaybackLeaseGrant {
    pub status: String, // "acquired" | "skipped" | "fallback_play"
    pub lease_id: Option<String>,
    pub expires_in_sec: Option<f64>,
    pub preempted: bool,
    pub fallback_play: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlaybackLeaseRenew {
    pub ok: bool,
    pub preempted: bool,
    pub expires_in_sec: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlaybackLeaseWatchResult {
    pub status: String, // "active" | "preempted" | "expired" | "shutdown"
    pub preempted: bool,
    pub expires_in_sec: Option<f64>,
}

pub struct PlaybackTurnManager {
    inner: Mutex<PlaybackTurnInner>,
    cond: Condvar,
}

impl PlaybackTurnManager {
    pub fn new(preempt_grace_sec: f64) -> Self {
        Self {
            inner: Mutex::new(PlaybackTurnInner {
                active: None,
                seq: 0,
                waiters: BinaryHeap::new(),
                preempt_grace: Duration::from_secs_f64(preempt_grace_sec.max(0.05)),
                shutdown: false,
            }),
            cond: Condvar::new(),
        }
    }

    fn clamp_lease(raw: Option<f64>) -> Duration {
        let sec = raw
            .filter(|v| v.is_finite())
            .unwrap_or(DEFAULT_PLAYBACK_LEASE_SEC)
            .clamp(MIN_PLAYBACK_LEASE_SEC, MAX_PLAYBACK_LEASE_SEC);
        Duration::from_secs_f64(sec)
    }

    fn clamp_wait(priority: TtsPriority, raw: Option<f64>) -> Duration {
        let cap = if priority == TtsPriority::Monologue {
            MAX_MONOLOGUE_WAIT_CAP_SEC
        } else {
            MAX_PRIORITY_WAIT_CAP_SEC
        };
        let default_sec = if priority == TtsPriority::Monologue {
            DEFAULT_MONOLOGUE_MAX_WAIT_SEC
        } else {
            DEFAULT_PRIORITY_MAX_WAIT_SEC
        };
        let sec = raw
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(default_sec)
            .min(cap);
        Duration::from_secs_f64(sec)
    }

    fn prune_expired(inner: &mut PlaybackTurnInner, now: Instant) {
        if let Some(ref active) = inner.active {
            if now >= active.expires_at {
                inner.active = None;
                return;
            }
            if active.preempted {
                if let Some(pdl) = active.preempt_deadline {
                    if now >= pdl {
                        inner.active = None;
                    }
                }
            }
        }
    }

    fn prune_cancelled(waiters: &mut BinaryHeap<LeaseWaiter>) {
        while let Some(top) = waiters.peek() {
            if top.cancelled.load(Ordering::Acquire) {
                waiters.pop();
            } else {
                break;
            }
        }
    }

    fn maybe_barge_in(inner: &mut PlaybackTurnInner, req_prio: TtsPriority, now: Instant) -> bool {
        if req_prio != TtsPriority::Reply {
            return false;
        }
        let grace = inner.preempt_grace;
        if let Some(ref mut active) = inner.active {
            if active.priority == TtsPriority::Monologue && !active.preempted {
                active.preempted = true;
                active.preempt_deadline = Some(active.expires_at.min(now + grace));
                return true;
            }
        }
        false
    }

    fn grant_locked(
        inner: &mut PlaybackTurnInner,
        client_id: &str,
        priority: TtsPriority,
        lease: Duration,
        now: Instant,
    ) -> PlaybackLeaseGrant {
        let lease_id = Uuid::new_v4().simple().to_string();
        inner.active = Some(ActivePlaybackLease {
            lease_id: lease_id.clone(),
            client_id: client_id.to_string(),
            priority,
            expires_at: now + lease,
            preempted: false,
            preempt_deadline: None,
        });
        PlaybackLeaseGrant {
            status: "acquired".to_string(),
            lease_id: Some(lease_id),
            expires_in_sec: Some(lease.as_secs_f64()),
            preempted: false,
            fallback_play: false,
        }
    }

    pub fn acquire(&self, req: &PlaybackAcquireRequest) -> PlaybackLeaseGrant {
        let clean_client = if req.client_id.trim().is_empty() {
            "default"
        } else {
            req.client_id.trim()
        };
        let lease = Self::clamp_lease(req.lease_sec);
        let wait_limit = Self::clamp_wait(req.priority, req.max_wait_sec);
        let deadline = Instant::now() + wait_limit;

        let mut g = self.inner.lock().unwrap();
        if g.shutdown {
            return PlaybackLeaseGrant {
                status: "skipped".to_string(),
                lease_id: None,
                expires_in_sec: None,
                preempted: false,
                fallback_play: false,
            };
        }
        let now = Instant::now();
        Self::prune_expired(&mut g, now);
        Self::prune_cancelled(&mut g.waiters);

        if g.active.is_none() && g.waiters.is_empty() {
            return Self::grant_locked(&mut g, clean_client, req.priority, lease, now);
        }

        let _ = Self::maybe_barge_in(&mut g, req.priority, now);
        self.cond.notify_all();

        g.seq = g.seq.saturating_add(1);
        let my_seq = g.seq;
        let cancelled = Arc::new(AtomicBool::new(false));
        g.waiters.push(LeaseWaiter {
            rank: req.priority.rank(),
            seq: my_seq,
            cancelled: cancelled.clone(),
        });

        loop {
            let now = Instant::now();
            Self::prune_expired(&mut g, now);
            Self::prune_cancelled(&mut g.waiters);

            if g.shutdown {
                cancelled.store(true, Ordering::Release);
                Self::prune_cancelled(&mut g.waiters);
                self.cond.notify_all();
                return PlaybackLeaseGrant {
                    status: "skipped".to_string(),
                    lease_id: None,
                    expires_in_sec: None,
                    preempted: false,
                    fallback_play: false,
                };
            }

            if g.active.is_none() {
                if let Some(top) = g.waiters.peek() {
                    if top.seq == my_seq {
                        g.waiters.pop();
                        return Self::grant_locked(&mut g, clean_client, req.priority, lease, now);
                    }
                }
            }

            if Self::maybe_barge_in(&mut g, req.priority, now) {
                self.cond.notify_all();
            }

            if now >= deadline {
                cancelled.store(true, Ordering::Release);
                Self::prune_cancelled(&mut g.waiters);
                self.cond.notify_all();
                // Issue #119: 相手が有効リースを保持したまま待機上限へ達した場合は
                // 無ロック被せ再生（fallback_play: true）を返さず安全にスキップする。
                return PlaybackLeaseGrant {
                    status: "skipped".to_string(),
                    lease_id: None,
                    expires_in_sec: None,
                    preempted: false,
                    fallback_play: false,
                };
            }

            let mut next_wake = deadline - now;
            if let Some(ref active) = g.active {
                let target = active
                    .preempt_deadline
                    .filter(|_| active.preempted)
                    .unwrap_or(active.expires_at);
                let until = target.saturating_duration_since(now).max(Duration::from_millis(5));
                if until < next_wake {
                    next_wake = until;
                }
            }
            let (guard, _) = self.cond.wait_timeout(g, next_wake).unwrap();
            g = guard;
        }
    }

    pub fn watch(&self, lease_id: &str, timeout: Duration) -> PlaybackLeaseWatchResult {
        let clamped_sec = timeout
            .as_secs_f64()
            .clamp(MIN_PLAYBACK_WATCH_TIMEOUT_SEC, MAX_PLAYBACK_WATCH_TIMEOUT_SEC);
        let deadline = Instant::now() + Duration::from_secs_f64(clamped_sec);

        let mut g = self.inner.lock().unwrap();
        loop {
            let now = Instant::now();
            Self::prune_expired(&mut g, now);

            if g.shutdown {
                return PlaybackLeaseWatchResult {
                    status: "shutdown".to_string(),
                    preempted: false,
                    expires_in_sec: None,
                };
            }

            match g.active {
                Some(ref active) if active.lease_id == lease_id => {
                    if active.preempted {
                        let rem = active
                            .preempt_deadline
                            .unwrap_or(active.expires_at)
                            .saturating_duration_since(now)
                            .as_secs_f64();
                        return PlaybackLeaseWatchResult {
                            status: "preempted".to_string(),
                            preempted: true,
                            expires_in_sec: Some(rem),
                        };
                    }
                    if now >= deadline {
                        let rem = active.expires_at.saturating_duration_since(now).as_secs_f64();
                        return PlaybackLeaseWatchResult {
                            status: "active".to_string(),
                            preempted: false,
                            expires_in_sec: Some(rem),
                        };
                    }
                    let mut next_wake = deadline - now;
                    let until_exp = active
                        .expires_at
                        .saturating_duration_since(now)
                        .max(Duration::from_millis(5));
                    if until_exp < next_wake {
                        next_wake = until_exp;
                    }
                    let (guard, _) = self.cond.wait_timeout(g, next_wake).unwrap();
                    g = guard;
                }
                _ => {
                    return PlaybackLeaseWatchResult {
                        status: "expired".to_string(),
                        preempted: false,
                        expires_in_sec: None,
                    };
                }
            }
        }
    }

    pub fn notify_shutdown(&self) {
        let mut g = self.inner.lock().unwrap();
        g.shutdown = true;
        self.cond.notify_all();
    }

    pub fn waiter_count(&self) -> usize {
        let g = self.inner.lock().unwrap();
        g.waiters
            .iter()
            .filter(|w| !w.cancelled.load(Ordering::Acquire))
            .count()
    }

    pub fn renew(&self, req: &PlaybackRenewRequest) -> PlaybackLeaseRenew {
        let mut g = self.inner.lock().unwrap();
        let now = Instant::now();
        Self::prune_expired(&mut g, now);
        let Some(ref mut active) = g.active else {
            return PlaybackLeaseRenew {
                ok: false,
                preempted: false,
                expires_in_sec: None,
            };
        };
        if active.lease_id != req.lease_id {
            return PlaybackLeaseRenew {
                ok: false,
                preempted: false,
                expires_in_sec: None,
            };
        }
        if active.preempted {
            return PlaybackLeaseRenew {
                ok: true,
                preempted: true,
                expires_in_sec: Some(
                    active
                        .preempt_deadline
                        .unwrap_or(active.expires_at)
                        .saturating_duration_since(now)
                        .as_secs_f64(),
                ),
            };
        }
        let extend = Self::clamp_lease(req.extend_sec);
        active.expires_at = now + extend;
        PlaybackLeaseRenew {
            ok: true,
            preempted: false,
            expires_in_sec: Some(extend.as_secs_f64()),
        }
    }

    pub fn release(&self, lease_id: &str) -> bool {
        let mut g = self.inner.lock().unwrap();
        let released = if let Some(ref active) = g.active {
            if active.lease_id == lease_id {
                g.active = None;
                true
            } else {
                false
            }
        } else {
            false
        };
        if released {
            self.cond.notify_all();
        }
        released
    }

    pub fn active_info(&self) -> Option<ActiveLeaseInfo> {
        let mut g = self.inner.lock().unwrap();
        let now = Instant::now();
        Self::prune_expired(&mut g, now);
        g.active.as_ref().map(|a| ActiveLeaseInfo {
            lease_id: a.lease_id.clone(),
            client_id: a.client_id.clone(),
            priority: a.priority.as_str().to_string(),
            preempted: a.preempted,
            expires_in_sec: a.expires_at.saturating_duration_since(now).as_secs_f64(),
        })
    }
}

// ==========================================
// PCM 16-bit mono → WAV エンコーダ
// ==========================================

pub fn encode_pcm16_mono_to_wav(pcm_le_bytes: &[u8], sample_rate: u32) -> Vec<u8> {
    let data_len = pcm_le_bytes.len() as u32;
    let riff_size = 36u32.saturating_add(data_len);
    let byte_rate = sample_rate.saturating_mul(2);
    let mut wav = Vec::with_capacity(44 + pcm_le_bytes.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes()); // Block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(pcm_le_bytes);
    wav
}

// ==========================================
// Windows Job Object（親終了時に speech worker 孤児プロセスを確実に自動終了）
// ==========================================

#[cfg(target_os = "windows")]
mod win_job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub struct WinJobObject {
        handle: HANDLE,
    }

    unsafe impl Send for WinJobObject {}
    unsafe impl Sync for WinJobObject {}

    impl WinJobObject {
        pub fn new() -> Option<Self> {
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const std::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(Self { handle })
            }
        }

        pub fn assign_child(&self, child: &Child) {
            unsafe {
                let proc_handle = child.as_raw_handle() as HANDLE;
                let _ = AssignProcessToJobObject(self.handle, proc_handle);
            }
        }
    }

    impl Drop for WinJobObject {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win_job {
    use std::process::Child;
    pub struct WinJobObject;
    impl WinJobObject {
        pub fn new() -> Option<Self> {
            Some(Self)
        }
        pub fn assign_child(&self, _child: &Child) {}
    }
}

pub fn apply_no_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

// ==========================================
// GPU 空き VRAM 監視 ＆ LocalTTSBridge 併用検知（P0-2）
// ==========================================

pub fn required_vram_mib_for_model(model: &str) -> u64 {
    let lower = model.trim().to_ascii_lowercase();
    if lower.contains("f16") {
        VRAM_REQUIRED_MIB_F16
    } else {
        VRAM_REQUIRED_MIB_Q8_0
    }
}

/// `nvidia-smi --query-gpu=memory.free,memory.total --format=csv,noheader,nounits` の出力を解析する。
/// 複数 GPU の場合は `memory.total` が最大の GPU（ディスクリート GPU 想定）の `(free_mib, total_mib)` を返す。
pub fn parse_nvidia_smi_vram_csv(raw: &str) -> Option<(u64, u64)> {
    let mut best: Option<(u64, u64)> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split(',').map(|s| s.trim());
        let free_mib = parts.next()?.parse::<u64>().ok()?;
        let total_mib = parts.next()?.parse::<u64>().ok()?;
        if total_mib == 0 {
            continue;
        }
        match best {
            Some((_, best_total)) if best_total >= total_mib => {}
            _ => best = Some((free_mib, total_mib)),
        }
    }
    best
}

/// 選択 GPU のリアルタイム空き VRAM / 総 VRAM（MiB）を取得する。
/// NVIDIA GPU では `nvidia-smi` の実測値を優先し、非 NVIDIA GPU または取得不能時は `speech devices` 報告値へフォールバックする。
pub fn query_live_gpu_vram_mib(selected_device: Option<&SpeechDevice>) -> (Option<u64>, Option<u64>) {
    let is_cpu = selected_device
        .map(|d| d.kind.eq_ignore_ascii_case("cpu"))
        .unwrap_or(false);
    if is_cpu {
        return (None, None);
    }

    let prefer_nvidia_smi = selected_device
        .map(|d| d.description.to_ascii_lowercase().contains("nvidia") || d.kind.eq_ignore_ascii_case("gpu"))
        .unwrap_or(true);

    if prefer_nvidia_smi {
        let mut cmd = Command::new("nvidia-smi");
        cmd.args([
            "--query-gpu=memory.free,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        apply_no_window(&mut cmd);
        if let Ok(output) = cmd.output() {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                if let Some((free_mib, total_mib)) = parse_nvidia_smi_vram_csv(&text) {
                    return (Some(free_mib), Some(total_mib));
                }
            }
        }
    }

    if let Some(dev) = selected_device {
        let free = if dev.memory_free > 0 {
            Some(dev.memory_free / (1024 * 1024))
        } else {
            None
        };
        let total = if dev.memory_total > 0 {
            Some(dev.memory_total / (1024 * 1024))
        } else {
            None
        };
        return (free, total);
    }

    (None, None)
}

/// 既定ポート（127.0.0.1:8080）で LocalTTSBridge が稼働中かを低負荷・短タイムアウトで検知する。
/// ユーザーが稼働中のブリッジを自動終了させることはせず、VRAM 競合案内の判定にのみ使用する。
pub fn is_local_tts_bridge_running() -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], 8080).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(120)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let req = b"GET /health HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nConnection: close\r\n\r\n";
    if stream.write_all(req).is_err() {
        return false;
    }
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf).unwrap_or(0);
    if n == 0 {
        return false;
    }
    let resp = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
    resp.contains("200 ok")
        && (resp.contains("localttsbridge") || resp.contains("irodori") || resp.contains("voicevox"))
}

/// ロード済みモデルの概算 VRAM 占有量（MiB）を返す。
pub fn loaded_vram_footprint_mib_for_model(model: &str) -> u64 {
    if model.eq_ignore_ascii_case(SPEECH_MODEL_F16) {
        VRAM_LOADED_FOOTPRINT_MIB_F16
    } else {
        VRAM_LOADED_FOOTPRINT_MIB_Q8_0
    }
}

/// GPU 空き VRAM・LocalTTSBridge 同時起動状況・共有ワーカーのモデルロード状態から警告文を評価する。
///
/// - `loaded_model == None`（ワーカー未ロード時）：起動前基準（q8_0: 2200 / f16: 3800 MiB）で判定
/// - `loaded_model == Some(active)` かつ同一モデル：自プロセス占有分に対する誤警告を抑止し、
///   残余ヘッドルーム逼迫（`VRAM_LOADED_HEADROOM_MIN_MIB` 未満）およびブリッジ競合のみ警告
/// - `loaded_model == Some(active)` かつ別モデル選択中：上位モデル切替時の追加必要分を評価
pub fn evaluate_speech_vram_warning(
    model: &str,
    vram_free_mib: Option<u64>,
    vram_total_mib: Option<u64>,
    local_tts_bridge_running: bool,
    loaded_model: Option<&str>,
) -> Option<String> {
    let required_mib = required_vram_mib_for_model(model);
    let low_vram_gpu = vram_total_mib.map(|t| t <= 6144).unwrap_or(true);

    if let Some(active_model) = loaded_model.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(free_mib) = vram_free_mib {
            // 上位モデルへ切替選択中（例: q8_0 稼働中に f16 を選択）は追加必要分を評価
            if !active_model.eq_ignore_ascii_case(model) {
                let additional_required =
                    required_mib.saturating_sub(loaded_vram_footprint_mib_for_model(active_model));
                if additional_required > 0 && free_mib < additional_required {
                    return Some(format!(
                        "{} へ切り替えると GPU の空き VRAM が不足する可能性があります（現在空き {} MiB / 切替時の追加必要目安 {} MiB 以上）。現在のモデル（{}）のまま使用するか、他の GPU アプリを終了してください。",
                        model, free_mib, additional_required, active_model
                    ));
                }
            }
            // ロード済み状態での残余ヘッドルーム逼迫チェック
            if free_mib < VRAM_LOADED_HEADROOM_MIN_MIB {
                if local_tts_bridge_running {
                    return Some(format!(
                        "共有ホスト稼働中ですが、残り空き VRAM が逼迫しています（空き {} MiB / 推奨残余 {} MiB 以上）。LocalTTSBridge が同時起動しているため VRAM が競合し、音声合成が大幅に低速化する可能性があります。",
                        free_mib, VRAM_LOADED_HEADROOM_MIN_MIB
                    ));
                }
                return Some(format!(
                    "共有ホスト稼働中ですが、残り空き VRAM が逼迫しています（空き {} MiB / 推奨残余 {} MiB 以上）。他の GPU アプリ（ゲーム・動画編集・ローカル AI 等）と競合し、音声合成が遅くなる可能性があります。",
                    free_mib, VRAM_LOADED_HEADROOM_MIN_MIB
                ));
            }
        }
        if local_tts_bridge_running && low_vram_gpu {
            return Some(
                "LocalTTSBridge が同時起動中です。VRAM 6GB 以下の GPU では内蔵 speech.cpp と VRAM が競合して音声合成が大幅に遅くなる恐れがあるため、併用しない場合は LocalTTSBridge を終了することをおすすめします。"
                    .to_string(),
            );
        }
        return None;
    }

    if let Some(free_mib) = vram_free_mib {
        if free_mib < required_mib {
            if local_tts_bridge_running {
                return Some(format!(
                    "GPU の空き VRAM が不足しています（空き {} MiB / 推奨 {} MiB 以上）。LocalTTSBridge が同時起動しているため VRAM が競合し、音声合成が大幅に低速化する可能性があります。内蔵 speech.cpp を使う場合は LocalTTSBridge を終了することをおすすめします。",
                    free_mib, required_mib
                ));
            }
            return Some(format!(
                "GPU の空き VRAM が不足しています（空き {} MiB / 推奨 {} MiB 以上）。他の GPU アプリ（ゲーム・動画編集・ローカル AI 等）が VRAM を使用しているため、システムメモリへ溢れて音声合成が遅くなる可能性があります。",
                free_mib, required_mib
            ));
        }
    }
    if local_tts_bridge_running && low_vram_gpu {
        return Some(
            "LocalTTSBridge が同時起動中です。VRAM 6GB 以下の GPU では内蔵 speech.cpp と VRAM が競合して音声合成が大幅に遅くなる恐れがあるため、併用しない場合は LocalTTSBridge を終了することをおすすめします。"
                .to_string(),
        );
    }
    None
}

// ==========================================
// speech worker JSON Lines サブプロセス管理
// ==========================================

#[derive(Debug, PartialEq, Eq)]
pub enum WorkerSynthLineAction {
    Ignore,
    Progress,
    Chunk(Vec<u8>),
    End { stop: String },
    Cancelled,
    Error { code: String, message: String },
}

/// `speech worker` プロトコル 4 の 1 行 JSON を解釈する（`type == "cancelled"` を含む）。
pub fn parse_worker_synth_line(line: &str, req_id: &str) -> Result<WorkerSynthLineAction, String> {
    let val: serde_json::Value =
        serde_json::from_str(line.trim()).map_err(|e| format!("synthesize 応答 JSON 不正: {}", e))?;

    let msg_id = val.get("id").and_then(|v| v.as_str()).unwrap_or("");
    if msg_id != req_id {
        return Ok(WorkerSynthLineAction::Ignore);
    }
    match val.get("type").and_then(|v| v.as_str()).unwrap_or("") {
        "chunk" => {
            if let Some(b64) = val.get("pcm").and_then(|v| v.as_str()) {
                if let Ok(decoded) = BASE64_STANDARD.decode(b64) {
                    return Ok(WorkerSynthLineAction::Chunk(decoded));
                }
            }
            Ok(WorkerSynthLineAction::Ignore)
        }
        "progress" => Ok(WorkerSynthLineAction::Progress),
        "cancelled" => Ok(WorkerSynthLineAction::Cancelled),
        "end" => {
            let stop = val
                .get("stop")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            Ok(WorkerSynthLineAction::End { stop })
        }
        "error" => {
            let code = val
                .pointer("/error/code")
                .and_then(|v| v.as_str())
                .unwrap_or("error")
                .to_string();
            let message = val
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("synthesis error")
                .to_string();
            Ok(WorkerSynthLineAction::Error { code, message })
        }
        _ => Ok(WorkerSynthLineAction::Ignore),
    }
}

pub struct SpeechWorkerProcess {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    stdout_rx: Receiver<Result<Option<String>, String>>,
    _job: Option<win_job::WinJobObject>,
    pub sample_rate: u32,
    pub speech_version: Option<String>,
    /// 起動時に要求した正規化モデル ID（例: `irodori-tts-v5:q8_0` / `irodori-tts-v5-mf:q8_0`）
    pub loaded_model_id: String,
    /// `speech worker` の `ready` メッセージが返した実モデル名（例: `Irodori-TTS-v5-Small`）
    pub ready_model_name: String,
    pub loaded_voices: HashMap<String, PathBuf>,
}

/// Issue #154: `cfg_scale_voice_caption` の安全クランプ範囲および `out_of_range` 再試行時の低スケール値。
pub const SAFE_CFG_SCALE_VOICE_CAPTION_MIN: f32 = 1.0;
pub const SAFE_CFG_SCALE_VOICE_CAPTION_MAX: f32 = 5.0;
pub const FALLBACK_CFG_SCALE_VOICE_CAPTION: f32 = 3.0;

/// Issue #154: `cfg_scale_voice_caption` を有限かつ安全範囲（1.0..=5.0）に丸める。
pub fn clamp_cfg_scale_voice_caption(scale: Option<f32>) -> Option<f32> {
    scale
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.clamp(SAFE_CFG_SCALE_VOICE_CAPTION_MIN, SAFE_CFG_SCALE_VOICE_CAPTION_MAX))
}

/// Issue #154: speech worker の float32 発散（`out_of_range` / `not finite`）エラーか判定する。
pub fn is_synth_out_of_range_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("out_of_range") || lower.contains("not finite")
}

/// Issue #154: `out_of_range` 再試行時に別の拡散ノイズ系列を使うための安全なフォールバックシードを返す。
pub fn next_out_of_range_fallback_seed(seed: Option<u64>) -> u64 {
    let base = seed.unwrap_or(104729);
    let shifted = base.wrapping_add(7919) % MAX_SYNTH_SEED;
    if shifted == 0 {
        1
    } else {
        shifted
    }
}

/// Issue #154: Vulkan デバイス名か判定する（`GGML_VK_DISABLE_F16=1` フォールバック対象）。
pub fn is_vulkan_device_name(device: &str) -> bool {
    device.trim().to_ascii_lowercase().starts_with("vulkan")
}

/// Issue #155: `speech.exe --version` 出力（例: `"speech.cpp 0.16.0, C API 4.6"`）または
/// worker の `ready` JSON（例: `"0.16.0"`）から一貫したバージョン文字列（`"0.16.0"`）を抽出する。
pub fn normalize_speech_version_token(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    for token in trimmed.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let cand = token.trim_start_matches('v');
        let parts: Vec<&str> = cand.split('.').collect();
        if parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|ch| ch.is_ascii_digit())) {
            return cand.to_string();
        }
    }
    trimmed.to_string()
}

/// Issue #155: `(device, model, speech_version)` 単位の Vulkan FP32 永続記憶エントリ。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct VulkanFp32OverrideEntry {
    pub device: String,
    pub model: String,
    pub speech_version: String,
}

/// Issue #155: 共有音声ホストの Vulkan FP32 永続記憶ファイル構造。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct VulkanFp32OverrideStore {
    #[serde(default = "default_vulkan_fp32_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub entries: Vec<VulkanFp32OverrideEntry>,
}

fn default_vulkan_fp32_schema_version() -> u32 {
    1
}

/// Issue #155: Vulkan FP32 永続記憶ファイルのパス（`speech_host.json` と同じ共有ディレクトリ）。
pub fn vulkan_fp32_overrides_path() -> PathBuf {
    shared_speech_data_root().join("vulkan_fp32_overrides.json")
}

pub fn load_vulkan_fp32_overrides_from(path: &Path) -> VulkanFp32OverrideStore {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return VulkanFp32OverrideStore {
            schema_version: 1,
            entries: Vec::new(),
        };
    };
    serde_json::from_str::<VulkanFp32OverrideStore>(&raw).unwrap_or(VulkanFp32OverrideStore {
        schema_version: 1,
        entries: Vec::new(),
    })
}

pub fn save_vulkan_fp32_overrides_to(
    path: &Path,
    store: &VulkanFp32OverrideStore,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("vulkan_fp32_overrides ディレクトリ作成失敗: {}", e))?;
    }
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| format!("vulkan_fp32_overrides シリアライズ失敗: {}", e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json.as_bytes())
        .map_err(|e| format!("vulkan_fp32_overrides 一時ファイル書き込み失敗: {}", e))?;
    std::fs::rename(&tmp, path)
        .or_else(|_| {
            let _ = std::fs::remove_file(path);
            std::fs::rename(&tmp, path)
        })
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("vulkan_fp32_overrides 配置失敗: {}", e)
        })
}

/// Issue #155: 指定の `(device, model, speech_version)` が FP32 起動対象として記憶されているか判定する。
/// `speech_version` が異なる場合は古い記録とみなし false（再評価）を返す。
pub fn has_vulkan_fp32_override(
    store: &VulkanFp32OverrideStore,
    device: &str,
    model: &str,
    speech_version: &str,
) -> bool {
    let dev = device.trim();
    let mdl = model.trim();
    let ver = normalize_speech_version_token(speech_version);
    if !is_vulkan_device_name(dev) || mdl.is_empty() || ver.is_empty() {
        return false;
    }
    store.entries.iter().any(|e| {
        e.device.eq_ignore_ascii_case(dev)
            && e.model.eq_ignore_ascii_case(mdl)
            && normalize_speech_version_token(&e.speech_version) == ver
    })
}

/// Issue #155: `(device, model, speech_version)` を記憶へ追加し、同一 `(device, model)` の旧バージョン記録を掃除する。
pub fn record_vulkan_fp32_override(
    store: &mut VulkanFp32OverrideStore,
    device: &str,
    model: &str,
    speech_version: &str,
) -> bool {
    let dev = device.trim();
    let mdl = model.trim();
    let ver = normalize_speech_version_token(speech_version);
    if !is_vulkan_device_name(dev) || mdl.is_empty() || ver.is_empty() {
        return false;
    }
    if has_vulkan_fp32_override(store, dev, mdl, &ver) {
        return false;
    }
    store.schema_version = 1;
    store.entries.retain(|e| {
        !(e.device.eq_ignore_ascii_case(dev) && e.model.eq_ignore_ascii_case(mdl))
    });
    store.entries.push(VulkanFp32OverrideEntry {
        device: dev.to_string(),
        model: mdl.to_string(),
        speech_version: ver,
    });
    true
}

/// Issue #154: `out_of_range` 発生・再試行ログ用のメタ情報（発話本文は絶対に含めない）。
pub fn format_out_of_range_meta_log(
    path_kind: &str,
    voice: &str,
    has_instructions: bool,
    cfg_scale: Option<f32>,
    retry_attempted: bool,
    model: &str,
    device: &str,
) -> String {
    let cfg_str = cfg_scale
        .map(|v| format!("{:.2}", v))
        .unwrap_or_else(|| "none".to_string());
    format!(
        "path={}, voice={}, has_instructions={}, cfg_scale={}, retry_attempted={}, model={}, device={}",
        path_kind, voice, has_instructions, cfg_str, retry_attempted, model, device
    )
}

impl SpeechWorkerProcess {
    fn spawn_stdout_reader(stdout: std::process::ChildStdout) -> Receiver<Result<Option<String>, String>> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = tx.send(Ok(None));
                        break;
                    }
                    Ok(_) => {
                        if tx.send(Ok(Some(line))).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e.to_string()));
                        break;
                    }
                }
            }
        });
        rx
    }

    pub fn spawn(
        speech_exe: &Path,
        normalized_model: &str,
        device_name: Option<&str>,
        initial_voices: &[(String, PathBuf)],
    ) -> Result<Self, String> {
        Self::spawn_with_options(speech_exe, normalized_model, device_name, initial_voices, false)
    }

    pub fn spawn_with_options(
        speech_exe: &Path,
        normalized_model: &str,
        device_name: Option<&str>,
        initial_voices: &[(String, PathBuf)],
        disable_vulkan_f16: bool,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(speech_exe);
        cmd.arg("worker")
            .arg(speech_cli_model_arg(normalized_model))
            .env("SPEECH_NO_UPDATE_CHECK", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if disable_vulkan_f16 {
            cmd.env("GGML_VK_DISABLE_F16", "1");
        }

        if let Some(dev) = device_name.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            cmd.arg("--device").arg(dev);
        }

        let mut loaded_voices = HashMap::new();
        for (vname, vpath) in initial_voices {
            if vpath.is_file() {
                cmd.arg("--add-voice")
                    .arg(format!("{}={}", vname, vpath.display()));
                loaded_voices.insert(vname.clone(), vpath.clone());
            }
        }
        apply_no_window(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("speech worker の起動に失敗しました: {}", e))?;

        let job = win_job::WinJobObject::new();
        if let Some(ref j) = job {
            j.assign_child(&child);
        }

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "speech worker stdin の取得に失敗しました".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "speech worker stdout の取得に失敗しました".to_string())?;
        let stdout_rx = Self::spawn_stdout_reader(stdout);

        // 最初の 1 行で ready / fatal を待機（タイムアウト付き）
        let line = match stdout_rx.recv_timeout(Duration::from_secs(WORKER_READY_TIMEOUT_SEC)) {
            Ok(Ok(Some(l))) => l,
            Ok(Ok(None)) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("speech worker が ready を返さずに終了しました（モデル未取得または Vulkan 非対応の可能性があります）".to_string());
            }
            Ok(Err(e)) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("speech worker ready 待機中にエラー: {}", e));
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "speech worker の起動がタイムアウトしました（{} 秒）",
                    WORKER_READY_TIMEOUT_SEC
                ));
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("speech worker の標準出力チャネルが切断されました".to_string());
            }
        };

        let val: serde_json::Value = serde_json::from_str(line.trim()).map_err(|e| {
            let _ = child.kill();
            let _ = child.wait();
            format!("speech worker の起動応答 JSON が不正です: {} (raw={})", e, line.trim())
        })?;

        let msg_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if msg_type == "fatal" {
            let _ = child.kill();
            let _ = child.wait();
            let err_msg = val
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown fatal error");
            return Err(format!("speech worker 起動失敗: {}", err_msg));
        }
        if msg_type != "ready" {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "speech worker から予期しない起動メッセージを受信しました: {}",
                msg_type
            ));
        }

        let sample_rate = val
            .pointer("/model/sample_rate")
            .and_then(|v| v.as_u64())
            .map(|r| r as u32)
            .unwrap_or(48000);
        let speech_version = val
            .get("version")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let ready_model_name = val
            .pointer("/model/name")
            .and_then(|v| v.as_str())
            .unwrap_or(normalized_model)
            .to_string();

        Ok(Self {
            child,
            stdin: Arc::new(Mutex::new(stdin)),
            stdout_rx,
            _job: job,
            sample_rate,
            speech_version,
            loaded_model_id: normalized_model.to_string(),
            ready_model_name,
            loaded_voices,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn stdin_handle(&self) -> Arc<Mutex<ChildStdin>> {
        self.stdin.clone()
    }

    pub fn send_json_line(stdin: &Arc<Mutex<ChildStdin>>, val: &serde_json::Value) -> Result<(), String> {
        let mut serialized = serde_json::to_string(val)
            .map_err(|e| format!("worker JSON シリアライズ失敗: {}", e))?;
        serialized.push('\n');
        let mut guard = stdin
            .lock()
            .map_err(|_| "worker stdin lock poisoned".to_string())?;
        guard
            .write_all(serialized.as_bytes())
            .and_then(|_| guard.flush())
            .map_err(|e| format!("worker stdin 書き込み失敗: {}", e))
    }

    pub fn add_voice(&mut self, name: &str, path: &Path) -> Result<(), String> {
        let req_id = format!("voice-{}", Uuid::new_v4().simple());
        let msg = serde_json::json!({
            "type": "add_voice",
            "id": req_id,
            "name": name,
            "path": path.to_string_lossy().to_string(),
        });
        Self::send_json_line(&self.stdin, &msg)?;

        let deadline = Instant::now() + Duration::from_secs(WORKER_ADD_VOICE_TIMEOUT_SEC);
        loop {
            let now = Instant::now();
            if now >= deadline {
                self.shutdown();
                return Err(format!(
                    "参照音声 '{}' の登録がタイムアウトしました（{} 秒）",
                    name, WORKER_ADD_VOICE_TIMEOUT_SEC
                ));
            }
            let wait = (deadline - now).min(Duration::from_millis(250));
            let line = match self.stdout_rx.recv_timeout(wait) {
                Ok(Ok(Some(l))) => l,
                Ok(Ok(None)) => {
                    return Err("add_voice 処理中に speech worker が終了しました".to_string());
                }
                Ok(Err(e)) => {
                    return Err(format!("add_voice 応答読み込み失敗: {}", e));
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("add_voice 処理中に speech worker が切断されました".to_string());
                }
            };
            let val: serde_json::Value = serde_json::from_str(line.trim())
                .map_err(|e| format!("add_voice 応答 JSON 不正: {}", e))?;
            let id = val.get("id").and_then(|v| v.as_str()).unwrap_or("");
            if id != req_id {
                continue;
            }
            match val.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "end" => {
                    self.loaded_voices.insert(name.to_string(), path.to_path_buf());
                    return Ok(());
                }
                "cancelled" => {
                    return Err(format!("参照音声 '{}' の登録がキャンセルされました", name));
                }
                "error" => {
                    let msg = val
                        .pointer("/error/message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("add_voice error");
                    return Err(format!("参照音声 '{}' の登録に失敗しました: {}", name, msg));
                }
                _ => {}
            }
        }
    }

    /// 1 リクエストの合成を実行し、受信した PCM 16-bit LE モノラルチャンクを即座にコールバックへ流す。
    /// コールバックが `Err(_)` を返した場合（クライアント切断・上限到達等）は worker へ即時 `cancel` を送り、
    /// キャンセル完了まで待機（猶予超過時は強制再起動）して残骸出力の混入を防ぐ。
    pub fn synthesize_pcm_stream<F>(
        &mut self,
        req_id: &str,
        text: &str,
        voice: &str,
        instructions: Option<&str>,
        voice_caption: Option<&str>,
        cfg_scale_voice_caption: Option<f32>,
        seed: Option<u64>,
        cancel_flag: &Arc<AtomicBool>,
        host_shutdown_flag: Option<&Arc<AtomicBool>>,
        mut on_chunk: F,
    ) -> Result<Option<usize>, String>
    where
        F: FnMut(&[u8], u32) -> Result<(), String>,
    {
        let mut obj = serde_json::Map::new();
        obj.insert("type".to_string(), serde_json::json!("synthesize"));
        obj.insert("id".to_string(), serde_json::json!(req_id));
        obj.insert("text".to_string(), serde_json::json!(text));
        obj.insert("voice".to_string(), serde_json::json!(voice));
        if let Some(inst) = instructions.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if !inst.eq_ignore_ascii_case("none") {
                obj.insert("instructions".to_string(), serde_json::json!(inst));
            }
        }
        // `voice_caption` は `voice="none"` かつ `irodori-tts-v5` 通常版でのみ有効（参照音声と同時指定は拒否される）
        let mut sent_voice_caption = false;
        if voice.eq_ignore_ascii_case("none") {
            if let Some(vc) = voice_caption.map(|s| s.trim()).filter(|s| !s.is_empty()) {
                obj.insert("voice_caption".to_string(), serde_json::json!(vc));
                sent_voice_caption = true;
                if let Some(scale) = clamp_cfg_scale_voice_caption(cfg_scale_voice_caption) {
                    obj.insert("cfg_scale_voice_caption".to_string(), serde_json::json!(scale));
                }
            }
        }
        if let Some(s) = seed {
            obj.insert("seed".to_string(), serde_json::json!(s.min(MAX_SYNTH_SEED)));
        }

        let req_val = serde_json::Value::Object(obj);
        if sent_voice_caption {
            append_voice_design_trace(
                "worker_stdin",
                &format!(
                    "loaded_model_id={}, ready_model_name={}, json={}",
                    self.loaded_model_id, self.ready_model_name, req_val
                ),
            );
        }
        Self::send_json_line(&self.stdin, &req_val)?;

        let mut total_pcm_bytes: usize = 0;
        let mut last_activity = Instant::now();
        let mut cancel_seen_at: Option<Instant> = None;
        let mut cancel_sent_to_worker = false;
        let sample_rate = self.sample_rate;

        loop {
            if let Some(sf) = host_shutdown_flag {
                if sf.load(Ordering::Acquire) {
                    self.shutdown();
                    return Ok(None);
                }
            }
            if cancel_flag.load(Ordering::Acquire) && cancel_seen_at.is_none() {
                cancel_seen_at = Some(Instant::now());
            }
            if let Some(since) = cancel_seen_at {
                if since.elapsed() >= Duration::from_millis(WORKER_CANCEL_GRACE_MS) {
                    // キャンセル応答が猶予内に返らない場合はワーカーを強制終了してデッドロックを防ぐ
                    self.shutdown();
                    return Ok(None);
                }
            }
            if last_activity.elapsed() >= Duration::from_secs(WORKER_SYNTH_IDLE_TIMEOUT_SEC) {
                self.shutdown();
                return Err(format!(
                    "speech worker からの応答が {} 秒間途絶えたため再起動します",
                    WORKER_SYNTH_IDLE_TIMEOUT_SEC
                ));
            }

            let line = match self.stdout_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(Ok(Some(l))) => {
                    last_activity = Instant::now();
                    l
                }
                Ok(Ok(None)) => {
                    if cancel_flag.load(Ordering::Acquire) {
                        return Ok(None);
                    }
                    return Err("合成中に speech worker が予期せず終了しました".to_string());
                }
                Ok(Err(e)) => {
                    if cancel_flag.load(Ordering::Acquire) {
                        return Ok(None);
                    }
                    return Err(format!("synthesize 応答読み込み失敗: {}", e));
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    if cancel_flag.load(Ordering::Acquire) {
                        return Ok(None);
                    }
                    return Err("合成中に speech worker の出力が切断されました".to_string());
                }
            };

            match parse_worker_synth_line(&line, req_id)? {
                WorkerSynthLineAction::Ignore | WorkerSynthLineAction::Progress => {}
                WorkerSynthLineAction::Chunk(decoded) => {
                    if !cancel_flag.load(Ordering::Acquire) && !decoded.is_empty() {
                        total_pcm_bytes = total_pcm_bytes.saturating_add(decoded.len());
                        if on_chunk(&decoded, sample_rate).is_err() {
                            // 配信先が中断・切断した場合は worker へ明示的に cancel を送信して終了を待つ
                            cancel_flag.store(true, Ordering::Release);
                            if cancel_seen_at.is_none() {
                                cancel_seen_at = Some(Instant::now());
                            }
                            if !cancel_sent_to_worker {
                                cancel_sent_to_worker = true;
                                let cancel_msg = serde_json::json!({
                                    "type": "cancel",
                                    "id": req_id,
                                });
                                let _ = Self::send_json_line(&self.stdin, &cancel_msg);
                            }
                        }
                    }
                }
                WorkerSynthLineAction::Cancelled => {
                    return Ok(None);
                }
                WorkerSynthLineAction::End { stop } => {
                    if cancel_flag.load(Ordering::Acquire) || stop == "cancelled" || total_pcm_bytes == 0 {
                        return Ok(None);
                    }
                    return Ok(Some(total_pcm_bytes));
                }
                WorkerSynthLineAction::Error { code, message } => {
                    if cancel_flag.load(Ordering::Acquire) || code == "cancelled" {
                        return Ok(None);
                    }
                    return Err(format!("speech worker 合成エラー ({}): {}", code, message));
                }
            }
        }
    }

    /// 1 リクエストの合成を実行し、WAV バイト列を返す（`synthesize_pcm_stream` の薄いラッパー）。
    pub fn synthesize_wav(
        &mut self,
        req_id: &str,
        text: &str,
        voice: &str,
        instructions: Option<&str>,
        voice_caption: Option<&str>,
        cfg_scale_voice_caption: Option<f32>,
        seed: Option<u64>,
        cancel_flag: &Arc<AtomicBool>,
        host_shutdown_flag: Option<&Arc<AtomicBool>>,
    ) -> Result<Option<Vec<u8>>, String> {
        let mut pcm_bytes: Vec<u8> = Vec::new();
        let sample_rate = self.sample_rate;
        let outcome = self.synthesize_pcm_stream(
            req_id,
            text,
            voice,
            instructions,
            voice_caption,
            cfg_scale_voice_caption,
            seed,
            cancel_flag,
            host_shutdown_flag,
            |chunk, _| {
                pcm_bytes.extend_from_slice(chunk);
                Ok(())
            },
        )?;
        match outcome {
            Some(_) if !pcm_bytes.is_empty() => Ok(Some(encode_pcm16_mono_to_wav(&pcm_bytes, sample_rate))),
            _ => Ok(None),
        }
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn shutdown(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for SpeechWorkerProcess {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ==========================================
// 共通データディレクトリ・バイナリ・モデル・音声ユーティリティ
// ==========================================

pub fn shared_speech_data_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.trim().is_empty() {
                return PathBuf::from(local).join("works.mowthow.desktop-mascot");
            }
        }
    }
    std::env::temp_dir().join("works.mowthow.desktop-mascot")
}

pub fn speech_runtime_dir() -> PathBuf {
    shared_speech_data_root()
        .join("speech_runtime")
        .join(format!("v{}", SPEECH_CPP_PINNED_VERSION))
}

pub fn managed_speech_exe_path() -> PathBuf {
    speech_runtime_dir().join("speech.exe")
}

pub fn shared_voices_dir() -> PathBuf {
    shared_speech_data_root().join("voices")
}

// ==========================================
// 参照音声のプロファイル分離（Issue #122）
// ==========================================

/// speech worker が受け付ける seed の上限（2^53 - 1）。
pub const MAX_SYNTH_SEED: u64 = 9_007_199_254_740_991;
/// 参照音声名の最大文字数。
pub const MAX_VOICE_NAME_LEN: usize = 40;

static PROFILE_VOICE_CONTEXT: std::sync::OnceLock<(String, PathBuf)> = std::sync::OnceLock::new();

/// 起動時に現在のプロバイダ（`muse` / `gemini`）とそのデータディレクトリ配下の `voices` を登録する。
pub fn init_profile_voices(provider_key: &str, profile_voices_dir: PathBuf) {
    let _ = PROFILE_VOICE_CONTEXT.set((provider_key.to_string(), profile_voices_dir));
}

/// プロファイル（Muse / Gemini）専用の参照音声フォルダ。未初期化時（テスト等）は共有フォルダへフォールバックする。
pub fn profile_voices_dir() -> PathBuf {
    PROFILE_VOICE_CONTEXT
        .get()
        .map(|(_, d)| d.clone())
        .unwrap_or_else(shared_voices_dir)
}

pub fn profile_provider_key() -> String {
    PROFILE_VOICE_CONTEXT
        .get()
        .map(|(k, _)| k.clone())
        .unwrap_or_else(|| "default".to_string())
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VoiceScope {
    /// このマスコット専用（`<データディレクトリ>/voices`）
    Profile,
    /// 旧来の共有フォルダ（Muse / Gemini 両方から読み取り専用で利用）
    Shared,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedVoice {
    /// UI / 設定ファイル上の名前（素の名前）
    pub name: String,
    /// speech worker へ登録する ID（プロファイル音声は名前空間＋更新時刻付き）
    pub worker_id: String,
    pub path: PathBuf,
    pub scope: VoiceScope,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VoiceEntryInfo {
    pub name: String,
    pub scope: VoiceScope,
}

fn voice_file_stamp(path: &Path) -> u128 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// プロファイル音声の worker 登録 ID。同名上書き時は更新時刻が変わるため新 ID となり、
/// 稼働中の worker（同名の重複登録を拒否する）でも再起動なしで新しい声に切り替わる。
pub fn profile_worker_voice_id(provider_key: &str, name: &str, path: &Path) -> String {
    format!("{}__{}__{:x}", provider_key, name, voice_file_stamp(path))
}

/// 参照音声名の厳格検証（半角英数字・`_`・`-` のみ、予約名・Windows 予約デバイス名は不可）。
pub fn validate_reference_voice_name(name: &str) -> Result<String, String> {
    let cleaned = name.trim();
    if cleaned.is_empty() {
        return Err("参照音声の名前を入力してください。".to_string());
    }
    if cleaned.chars().count() > MAX_VOICE_NAME_LEN {
        return Err(format!("名前は {} 文字以内にしてください。", MAX_VOICE_NAME_LEN));
    }
    if !cleaned
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("名前に使えるのは半角英数字・アンダースコア（_）・ハイフン（-）のみです。".to_string());
    }
    let low = cleaned.to_ascii_lowercase();
    if matches!(low.as_str(), "none" | "no_ref" | "no-ref" | "null" | "text-only") {
        return Err(format!("'{}' は予約名のため使用できません。別の名前を指定してください。", cleaned));
    }
    let win_reserved = matches!(low.as_str(), "con" | "prn" | "aux" | "nul")
        || ((low.starts_with("com") || low.starts_with("lpt"))
            && low.len() == 4
            && low.chars().nth(3).map(|c| ('1'..='9').contains(&c)).unwrap_or(false));
    if win_reserved {
        return Err(format!("'{}' は Windows の予約名のため使用できません。", cleaned));
    }
    Ok(cleaned.to_string())
}

/// 名前から参照音声を解決する（プロファイル専用フォルダを優先し、なければ共有フォルダを参照）。
pub fn resolve_voice_in_dirs(
    provider_key: &str,
    profile_dir: &Path,
    shared_dir: &Path,
    name: &str,
) -> Option<ResolvedVoice> {
    let wanted = name.trim();
    if wanted.is_empty() || wanted.eq_ignore_ascii_case("none") {
        return None;
    }
    if let Some((n, p)) = list_shared_voices_in_dir(profile_dir)
        .into_iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(wanted))
    {
        return Some(ResolvedVoice {
            worker_id: profile_worker_voice_id(provider_key, &n, &p),
            name: n,
            path: p,
            scope: VoiceScope::Profile,
        });
    }
    list_shared_voices_in_dir(shared_dir)
        .into_iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(wanted))
        .map(|(n, p)| ResolvedVoice {
            worker_id: n.clone(),
            name: n,
            path: p,
            scope: VoiceScope::Shared,
        })
}

/// プロファイル音声＋共有音声の一覧（同名はプロファイル側が優先）。
pub fn list_voice_entries_in_dirs(profile_dir: &Path, shared_dir: &Path) -> Vec<VoiceEntryInfo> {
    let mut out: Vec<VoiceEntryInfo> = Vec::new();
    let same_dir = profile_dir == shared_dir;
    for (name, _) in list_shared_voices_in_dir(profile_dir) {
        out.push(VoiceEntryInfo {
            name,
            scope: if same_dir { VoiceScope::Shared } else { VoiceScope::Profile },
        });
    }
    if !same_dir {
        for (name, _) in list_shared_voices_in_dir(shared_dir) {
            if !out.iter().any(|e| e.name.eq_ignore_ascii_case(&name)) {
                out.push(VoiceEntryInfo {
                    name,
                    scope: VoiceScope::Shared,
                });
            }
        }
    }
    out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    out
}

pub fn resolve_voice(name: &str) -> Option<ResolvedVoice> {
    resolve_voice_in_dirs(
        &profile_provider_key(),
        &profile_voices_dir(),
        &shared_voices_dir(),
        name,
    )
}

pub fn list_voice_entries() -> Vec<VoiceEntryInfo> {
    list_voice_entries_in_dirs(&profile_voices_dir(), &shared_voices_dir())
}

/// WAV バイト列（PCM）の再生秒数を返す。
pub fn wav_duration_sec(wav: &[u8]) -> Option<f64> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut byte_rate: u32 = 0;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        if id == b"fmt " && pos + 8 + 16 <= wav.len() {
            byte_rate = u32::from_le_bytes([wav[pos + 16], wav[pos + 17], wav[pos + 18], wav[pos + 19]]);
        } else if id == b"data" {
            let avail = wav.len().saturating_sub(pos + 8);
            let data_len = if size == 0 || size > avail { avail } else { size };
            if byte_rate == 0 {
                return None;
            }
            return Some(data_len as f64 / byte_rate as f64);
        }
        pos = pos.saturating_add(8).saturating_add(size + (size & 1));
    }
    None
}

pub fn speech_host_info_file_path() -> PathBuf {
    shared_speech_data_root().join("speech_host.json")
}

/// 声質設計（Voice Design）の全段トレースログパス（設定画面 → Tauri → speech-host → worker）。
pub fn voice_design_trace_log_path() -> PathBuf {
    shared_speech_data_root()
        .join("logs")
        .join("voice_design_trace.log")
}

/// Voice Design の診断トレースを UTF-8 で 1 行追記する（512 KiB 超過時は簡易ローテーション）。
pub fn append_voice_design_trace(stage: &str, detail: &str) {
    let path = voice_design_trace_log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 512 * 1024 {
            let prev = path.with_extension("log.1");
            let _ = fs::remove_file(&prev);
            let _ = fs::rename(&path, &prev);
        }
    }
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let clean_detail = detail.replace(['\r', '\n'], " ");
    let line = format!("[{}] [{}] {}\n", ts, stage, clean_detail);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// 16-bit PCM モノラル WAV から有声フレームの基本周波数（F0 中央値・Hz）を簡易推定する。
pub fn estimate_wav_median_f0_hz(wav: &[u8]) -> Option<f64> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut sample_rate: u32 = 0;
    let mut channels: u16 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut data_slice: Option<&[u8]> = None;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        if id == b"fmt " && pos + 8 + 16 <= wav.len() {
            channels = u16::from_le_bytes([wav[pos + 10], wav[pos + 11]]);
            sample_rate = u32::from_le_bytes([wav[pos + 12], wav[pos + 13], wav[pos + 14], wav[pos + 15]]);
            bits_per_sample = u16::from_le_bytes([wav[pos + 22], wav[pos + 23]]);
        } else if id == b"data" {
            let start = pos + 8;
            let avail = wav.len().saturating_sub(start);
            let len = if size == 0 || size > avail { avail } else { size };
            data_slice = Some(&wav[start..start + len]);
            break;
        }
        pos = pos.saturating_add(8).saturating_add(size + (size & 1));
    }
    let pcm = data_slice?;
    if sample_rate < 8000 || channels != 1 || bits_per_sample != 16 || pcm.len() < 2000 {
        return None;
    }
    // 48kHz -> 12kHz 相当へ間引いて軽量な自己相関 F0 推定を行う
    let step = ((sample_rate / 12000).max(1)) as usize;
    let ds_sr = sample_rate as f64 / step as f64;
    let total_samples = pcm.len() / 2;
    let ds_len = total_samples / step;
    if ds_len < 600 {
        return None;
    }
    let mut ds = Vec::with_capacity(ds_len);
    for i in 0..ds_len {
        let off = i * step * 2;
        let s = i16::from_le_bytes([pcm[off], pcm[off + 1]]) as f64 / 32768.0;
        ds.push(s);
    }
    let frame_len = (ds_sr * 0.04) as usize;
    let hop = (ds_sr * 0.02) as usize;
    let min_lag = (ds_sr / 420.0).max(4.0) as usize;
    let max_lag = (ds_sr / 65.0).min((frame_len / 2) as f64) as usize;
    if frame_len <= max_lag + 1 || hop == 0 {
        return None;
    }
    let mut f0s = Vec::new();
    let mut start = 0usize;
    while start + frame_len < ds.len() {
        let frame = &ds[start..start + frame_len];
        let energy: f64 = frame.iter().map(|v| v * v).sum();
        if energy / frame_len as f64 >= 0.002 {
            let mut best_lag = 0usize;
            let mut best_corr = 0.0f64;
            for lag in min_lag..=max_lag {
                let mut sum = 0.0f64;
                for i in 0..(frame_len - lag) {
                    sum += frame[i] * frame[i + lag];
                }
                if sum > best_corr {
                    best_corr = sum;
                    best_lag = lag;
                }
            }
            if best_lag > 0 && best_corr / energy > 0.35 {
                f0s.push(ds_sr / best_lag as f64);
            }
        }
        start += hop;
    }
    if f0s.is_empty() {
        return None;
    }
    f0s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(CmpOrdering::Equal));
    Some(f0s[f0s.len() / 2])
}

pub fn legacy_local_tts_bridge_voices_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let local = std::env::var("LOCALAPPDATA").ok()?;
        let dir = PathBuf::from(local)
            .join("LocalTTSBridge")
            .join("irodori_server")
            .join("server")
            .join("voices");
        if dir.is_dir() {
            return Some(dir);
        }
    }
    None
}

/// 利用可能な `speech.exe` を解決する（マスコット管理の固定版を最優先、未導入時は公式インストーラ配置も検出）。
pub fn resolve_speech_exe_path() -> Option<PathBuf> {
    let managed = managed_speech_exe_path();
    if managed.is_file() {
        return Some(managed);
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let official = PathBuf::from(local)
                .join("Programs")
                .join("speech.cpp")
                .join("current")
                .join("speech.exe");
            if official.is_file() {
                return Some(official);
            }
        }
    }
    None
}

/// 登録済み参照音声（`.voice.gguf` 優先、なければ `.wav`）を一覧化する。
pub fn list_shared_voices_in_dir(voices_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut map: HashMap<String, PathBuf> = HashMap::new();
    let Ok(entries) = fs::read_dir(voices_dir) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = fname.to_ascii_lowercase();
        if let Some(stem) = lower.strip_suffix(".voice.gguf") {
            // 元の大小文字を保持した stem を抽出
            let orig_stem = &fname[..fname.len() - ".voice.gguf".len()];
            if !stem.is_empty() {
                map.insert(orig_stem.to_string(), path);
            }
        } else if lower.ends_with(".wav") {
            let orig_stem = &fname[..fname.len() - 4];
            if !orig_stem.is_empty() && !map.contains_key(orig_stem) {
                map.insert(orig_stem.to_string(), path);
            }
        }
    }
    let mut items: Vec<(String, PathBuf)> = map.into_iter().collect();
    items.sort_by(|a, b| a.0.cmp(&b.0));
    items
}

pub fn list_legacy_bridge_wav_voices() -> Vec<(String, PathBuf)> {
    let Some(dir) = legacy_local_tts_bridge_voices_dir() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("wav"))
                    .unwrap_or(false)
            {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if !stem.trim().is_empty() {
                        out.push((stem.to_string(), path));
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// 参照 WAV を `speech.exe voice` で `.voice.gguf` に事前変換（読込 <0.03s 化）する。
pub fn convert_wav_to_voice_gguf(
    speech_exe: &Path,
    normalized_model: &str,
    voice_name: &str,
    wav_path: &Path,
    dest_dir: &Path,
) -> Result<PathBuf, String> {
    let clean_name: String = voice_name
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if clean_name.is_empty() || clean_name.eq_ignore_ascii_case("none") {
        return Err("無効な音声名です（英数字・ハイフン・アンダースコアのみ、none 不可）".to_string());
    }
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("音声保存フォルダの作成に失敗しました: {}", e))?;

    let out_gguf = dest_dir.join(format!("{}.voice.gguf", clean_name));
    let mut cmd = Command::new(speech_exe);
    cmd.arg("voice")
        .arg(speech_cli_model_arg(normalized_model))
        .arg(wav_path)
        .arg(&out_gguf)
        .env("SPEECH_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let output = cmd
        .output()
        .map_err(|e| format!("speech voice の実行に失敗しました: {}", e))?;
    if !output.status.success() || !out_gguf.is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("音声ファイル '{}' の変換に失敗しました", clean_name)
        } else {
            format!("音声ファイル '{}' の変換に失敗しました: {}", clean_name, stderr)
        });
    }
    Ok(out_gguf)
}

/// 固定バージョン `speech-0.17.0-windows-x64-vulkan.zip` をダウンロード＋SHA-256 検証＋展開する。
pub fn download_and_install_pinned_speech_binary<F>(
    cancel_flag: &Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(&str, u8, &str),
{
    let target_exe = managed_speech_exe_path();
    if target_exe.is_file() {
        on_progress("binary", 100, "speech.exe (v0.17.0) は導入済みです");
        return Ok(target_exe);
    }

    let runtime_parent = shared_speech_data_root().join("speech_runtime");
    fs::create_dir_all(&runtime_parent)
        .map_err(|e| format!("speech_runtime フォルダの作成に失敗しました: {}", e))?;

    let zip_part = runtime_parent.join(format!("{}.part", SPEECH_CPP_WIN_ZIP_NAME));
    on_progress(
        "binary",
        10,
        &format!("speech.cpp v{} (28.8 MB) をダウンロード中...", SPEECH_CPP_PINNED_VERSION),
    );

    let mut curl_cmd = Command::new("curl.exe");
    curl_cmd
        .args([
            "-fsSL",
            "-C",
            "-",
            "--retry",
            "2",
            "--connect-timeout",
            "15",
            "-o",
            &zip_part.to_string_lossy(),
            SPEECH_CPP_WIN_ZIP_URL,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    apply_no_window(&mut curl_cmd);

    let mut child = curl_cmd
        .spawn()
        .map_err(|e| format!("curl.exe の起動に失敗しました: {}", e))?;

    loop {
        if cancel_flag.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("セットアップをキャンセルしました".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return Err(format!(
                        "speech.cpp v{} のダウンロードに失敗しました（終了コード: {:?}）。ネットワーク接続を確認して再試行してください（途中から再開できます）。",
                        SPEECH_CPP_PINNED_VERSION,
                        status.code()
                    ));
                }
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(150)),
            Err(e) => return Err(format!("ダウンロード監視エラー: {}", e)),
        }
    }

    on_progress("binary", 70, "SHA-256 チェックサムを検証中...");
    let actual_sha = sha256_file_hex(&zip_part)?;
    if !actual_sha.eq_ignore_ascii_case(SPEECH_CPP_WIN_ZIP_SHA256) {
        let _ = fs::remove_file(&zip_part);
        return Err(format!(
            "speech.cpp バイナリの SHA-256 検証に失敗しました（期待: {}, 実際: {}）。ダウンロードを破棄しました。",
            SPEECH_CPP_WIN_ZIP_SHA256, actual_sha
        ));
    }

    on_progress("binary", 85, "speech.exe を展開中...");
    let staging_dir = runtime_parent.join(format!("staging_{}", Uuid::new_v4().simple()));
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("展開用一時フォルダの作成に失敗しました: {}", e))?;

    let mut tar_cmd = Command::new("tar.exe");
    tar_cmd
        .args([
            "-xf",
            &zip_part.to_string_lossy(),
            "-C",
            &staging_dir.to_string_lossy(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    apply_no_window(&mut tar_cmd);

    let tar_out = tar_cmd
        .output()
        .map_err(|e| format!("ZIP 展開に失敗しました: {}", e))?;
    if !tar_out.status.success() {
        let _ = fs::remove_dir_all(&staging_dir);
        let stderr = String::from_utf8_lossy(&tar_out.stderr).trim().to_string();
        return Err(format!("ZIP 展開エラー: {}", stderr));
    }

    let final_dir = speech_runtime_dir();
    if final_dir.exists() {
        let _ = fs::remove_dir_all(&final_dir);
    }
    fs::rename(&staging_dir, &final_dir)
        .map_err(|e| format!("展開先への配置に失敗しました: {}", e))?;
    let _ = fs::remove_file(&zip_part);

    if !target_exe.is_file() {
        return Err("展開後に speech.exe が見つかりませんでした".to_string());
    }
    on_progress("binary", 100, "speech.exe (v0.17.0) の導入が完了しました");
    Ok(target_exe)
}

/// `speech.exe pull <model>` を実行して GGUF モデルを取得（カタログ SHA-256 検証＆`.part` レジューム対応）。
pub fn pull_speech_model_with_cancel<F>(
    speech_exe: &Path,
    normalized_model: &str,
    cancel_flag: &Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(&str, u8, &str),
{
    let size_hint = if normalized_model == SPEECH_MODEL_F16 {
        "2.73 GB"
    } else if normalized_model == VOICE_DESIGN_SPEECH_MODEL {
        "1.66 GB"
    } else {
        "1.65 GB"
    };
    on_progress(
        "model",
        5,
        &format!("モデル {} ({}) を取得中（SHA-256 検証・レジューム対応）...", normalized_model, size_hint),
    );

    let mut cmd = Command::new(speech_exe);
    cmd.arg("pull")
        .arg(speech_cli_model_arg(normalized_model))
        .env("SPEECH_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("speech pull の起動に失敗しました: {}", e))?;

    let mut pct: u8 = 10;
    loop {
        if cancel_flag.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("モデルダウンロードをキャンセルしました（途中まで取得した .part は次回再開できます）".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let mut err_buf = String::new();
                    if let Some(mut se) = child.stderr.take() {
                        let _ = se.read_to_string(&mut err_buf);
                    }
                    let trimmed = err_buf.trim();
                    return Err(if trimmed.is_empty() {
                        format!("モデル {} のダウンロードに失敗しました（オフラインまたは容量不足の可能性があります）", normalized_model)
                    } else {
                        format!("モデル {} の取得に失敗しました: {}", normalized_model, trimmed)
                    });
                }
                break;
            }
            Ok(None) => {
                if pct < 92 {
                    pct = pct.saturating_add(2);
                    on_progress(
                        "model",
                        pct,
                        &format!("モデル {} ({}) をダウンロード中...", normalized_model, size_hint),
                    );
                }
                std::thread::sleep(Duration::from_millis(600));
            }
            Err(e) => return Err(format!("speech pull 監視エラー: {}", e)),
        }
    }

    on_progress(
        "model",
        100,
        &format!("モデル {} の取得・SHA-256 検証が完了しました", normalized_model),
    );
    Ok(())
}

/// `speech.exe rm <model>` で取得済みモデルファイルを削除し、ディスク容量を解放する。
/// 作成済みの参照音声（`.voice.gguf` / `.wav`）には一切触れない。
pub fn remove_speech_model(speech_exe: &Path, normalized_model: &str) -> Result<(), String> {
    let mut cmd = Command::new(speech_exe);
    cmd.arg("rm")
        .arg(speech_cli_model_arg(normalized_model))
        .env("SPEECH_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let output = cmd
        .output()
        .map_err(|e| format!("speech rm の実行に失敗しました: {}", e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("モデル {} の削除に失敗しました", normalized_model)
        } else {
            format!("モデル {} の削除に失敗しました: {}", normalized_model, stderr)
        });
    }
    Ok(())
}

// ==========================================
// 単体テスト
// ==========================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha256_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn test_validate_speech_model_blocks_q4_k_and_allows_q8_f16() {
        assert_eq!(
            validate_and_normalize_speech_model(None).unwrap(),
            "irodori-tts-v5-mf:q8_0"
        );
        assert_eq!(
            validate_and_normalize_speech_model(Some("irodori-tts-v5-mf")).unwrap(),
            "irodori-tts-v5-mf:q8_0"
        );
        assert_eq!(
            validate_and_normalize_speech_model(Some("irodori-tts-v5-mf:q8_0")).unwrap(),
            "irodori-tts-v5-mf:q8_0"
        );
        assert_eq!(
            validate_and_normalize_speech_model(Some("irodori-tts-v5-mf:f16")).unwrap(),
            "irodori-tts-v5-mf:f16"
        );

        // Q4_K は必ず拒否されること
        let err_q4 = validate_and_normalize_speech_model(Some("irodori-tts-v5-mf:q4_k"))
            .expect_err("q4_k must be rejected");
        assert!(err_q4.contains("q4_k"));
        assert!(err_q4.contains("15.6%"));

        // q6_k / q5_k や未知モデルも許可リスト外として拒否
        assert!(validate_and_normalize_speech_model(Some("irodori-tts-v5-mf:q6_k")).is_err());
        assert!(validate_and_normalize_speech_model(Some("unknown-model")).is_err());
    }

    #[test]
    fn test_select_best_speech_device_prefers_discrete_gpu_over_igpu() {
        let raw = r#"{"devices":[
            {"name":"Vulkan0","description":"Intel(R) UHD Graphics 630","kind":"igpu","memory_total":17087283200,"memory_free":16281976832},
            {"name":"Vulkan1","description":"NVIDIA GeForce GTX 1650","kind":"gpu","memory_total":4350541824,"memory_free":3731488768},
            {"name":"CPU","description":"Intel Core i5-8500","kind":"cpu","memory_total":34174566400,"memory_free":12587876352}
        ]}"#;
        let devices = parse_speech_devices_json(raw).unwrap();
        assert_eq!(devices.len(), 3);

        // auto 指定時は igpu の Vulkan0 (空き16GB) ではなく discrete gpu の Vulkan1 (GTX 1650) を選出すること
        let best = select_best_speech_device(&devices, Some("auto")).unwrap();
        assert_eq!(best.name, "Vulkan1");
        assert_eq!(best.kind, "gpu");

        // 明示指定時は指定デバイスを優先
        let manual = select_best_speech_device(&devices, Some("CPU")).unwrap();
        assert_eq!(manual.name, "CPU");
    }

    #[test]
    fn test_ipc_protocol_version_guard() {
        assert!(check_ipc_protocol_compatibility(IPC_PROTOCOL_VERSION).is_ok());
        let err = check_ipc_protocol_compatibility(IPC_PROTOCOL_VERSION + 1).unwrap_err();
        assert!(err.contains("プロトコルバージョン"));
    }

    #[test]
    fn test_priority_synth_queue_ordering_and_reply_cancels_active_monologue() {
        let q = Arc::new(PrioritySynthQueue::new(8));
        let cancelled_hook_ids: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let hook_ref = cancelled_hook_ids.clone();
        q.set_active_cancel_hook(Arc::new(move |req_id| {
            hook_ref.lock().unwrap().push(req_id.to_string());
        }));

        // 1. Monologue がスロット獲得
        let (out1, flag1) = q.acquire_slot("mono-1", "gemini", TtsPriority::Monologue, Some(5.0));
        assert_eq!(out1, SynthSlotAcquireOutcome::Acquired);
        assert!(!flag1.load(Ordering::Acquire));

        // 2. 別スレッドから Notice と Reply を投入（Reply が Monologue へ cancel 割込みを発火する）
        let q_n = q.clone();
        let h_notice = std::thread::spawn(move || {
            let (o, _) = q_n.acquire_slot("notice-1", "muse", TtsPriority::Notice, Some(5.0));
            o
        });
        std::thread::sleep(Duration::from_millis(30));

        let q_r = q.clone();
        let order: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
        let order_r = order.clone();
        let h_reply = std::thread::spawn(move || {
            let (o, _) = q_r.acquire_slot("reply-1", "muse", TtsPriority::Reply, Some(5.0));
            order_r.lock().unwrap().push("reply");
            q_r.release_slot("reply-1");
            o
        });
        std::thread::sleep(Duration::from_millis(40));

        // Monologue のキャンセルフラグが立ち、cancel フックが呼ばれていること
        assert!(flag1.load(Ordering::Acquire));
        assert_eq!(cancelled_hook_ids.lock().unwrap().as_slice(), &["mono-1"]);

        // Monologue がスロットを解放すると Reply が Notice より先に獲得する
        q.release_slot("mono-1");
        assert_eq!(h_reply.join().unwrap(), SynthSlotAcquireOutcome::Acquired);
        assert_eq!(h_notice.join().unwrap(), SynthSlotAcquireOutcome::Acquired);
        q.release_slot("notice-1");
        assert_eq!(order.lock().unwrap().as_slice(), &["reply"]);
    }

    #[test]
    fn test_playback_turn_manager_barge_in_and_expiry() {
        let mgr = Arc::new(PlaybackTurnManager::new(0.15));

        // 1. Monologue が再生ターン獲得
        let g1 = mgr.acquire(&PlaybackAcquireRequest {
            client_id: "gemini".to_string(),
            priority: TtsPriority::Monologue,
            lease_sec: Some(10.0),
            max_wait_sec: Some(5.0),
        });
        assert_eq!(g1.status, "acquired");
        let lease1 = g1.lease_id.clone().unwrap();

        // 2. 別スレッドから Reply が取得試行 → Monologue に preempted=true が立つ
        let mgr2 = mgr.clone();
        let h_reply = std::thread::spawn(move || {
            mgr2.acquire(&PlaybackAcquireRequest {
                client_id: "muse".to_string(),
                priority: TtsPriority::Reply,
                lease_sec: Some(10.0),
                max_wait_sec: Some(5.0),
            })
        });
        std::thread::sleep(Duration::from_millis(40));

        let ren = mgr.renew(&PlaybackRenewRequest {
            lease_id: lease1.clone(),
            extend_sec: Some(10.0),
        });
        assert!(ren.ok);
        assert!(ren.preempted);

        // 猶予(0.15s)経過後に Reply が自動獲得できること
        let g2 = h_reply.join().unwrap();
        assert_eq!(g2.status, "acquired");
        let lease2 = g2.lease_id.unwrap();
        assert!(mgr.release(&lease2));
    }

    #[test]
    fn test_playback_turn_long_reply_waits_without_fallback_play() {
        use std::sync::atomic::AtomicUsize;

        let mgr = Arc::new(PlaybackTurnManager::new(0.2));
        let active_playing = Arc::new(AtomicUsize::new(0));
        let max_concurrent = Arc::new(AtomicUsize::new(0));

        // 1. Gemini が長文 reply の再生ターンを獲得し、複数回 renew しながら再生し続ける
        let g1 = mgr.acquire(&PlaybackAcquireRequest {
            client_id: "gemini".to_string(),
            priority: TtsPriority::Reply,
            lease_sec: Some(2.0),
            max_wait_sec: Some(5.0),
        });
        assert_eq!(g1.status, "acquired");
        assert!(!g1.fallback_play);
        let lease1 = g1.lease_id.clone().unwrap();
        active_playing.fetch_add(1, Ordering::SeqCst);
        max_concurrent.fetch_max(active_playing.load(Ordering::SeqCst), Ordering::SeqCst);

        // 2. Muse が reply を要求して待機開始
        let mgr_b = mgr.clone();
        let active_b = active_playing.clone();
        let max_b = max_concurrent.clone();
        let h_muse = std::thread::spawn(move || {
            let g2 = mgr_b.acquire(&PlaybackAcquireRequest {
                client_id: "muse".to_string(),
                priority: TtsPriority::Reply,
                lease_sec: Some(2.0),
                max_wait_sec: Some(5.0),
            });
            if g2.status == "acquired" {
                let cur = active_b.fetch_add(1, Ordering::SeqCst) + 1;
                max_b.fetch_max(cur, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(40));
                active_b.fetch_sub(1, Ordering::SeqCst);
                if let Some(ref lid) = g2.lease_id {
                    mgr_b.release(lid);
                }
            }
            g2
        });

        // 待機中であることを waiter_count で観測しつつ 3 回 renew
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(mgr.waiter_count(), 1);
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(60));
            let ren = mgr.renew(&PlaybackRenewRequest {
                lease_id: lease1.clone(),
                extend_sec: Some(2.0),
            });
            assert!(ren.ok);
            assert!(!ren.preempted); // reply 同士ではバージインされない
        }

        // Gemini が再生完了して解放
        active_playing.fetch_sub(1, Ordering::SeqCst);
        assert!(mgr.release(&lease1));

        let g2 = h_muse.join().unwrap();
        assert_eq!(g2.status, "acquired");
        assert!(!g2.fallback_play);
        assert_eq!(max_concurrent.load(Ordering::SeqCst), 1);
        assert_eq!(mgr.waiter_count(), 0);
    }

    #[test]
    fn test_playback_turn_wait_timeout_never_returns_fallback_play() {
        let mgr = Arc::new(PlaybackTurnManager::new(0.2));

        let g1 = mgr.acquire(&PlaybackAcquireRequest {
            client_id: "gemini".to_string(),
            priority: TtsPriority::Reply,
            lease_sec: Some(10.0),
            max_wait_sec: Some(5.0),
        });
        assert_eq!(g1.status, "acquired");
        let lease1 = g1.lease_id.unwrap();

        // Reply / Notice ともに待機タイムアウト時は skipped かつ fallback_play=false であること
        let g_reply_timeout = mgr.acquire(&PlaybackAcquireRequest {
            client_id: "muse".to_string(),
            priority: TtsPriority::Reply,
            lease_sec: Some(10.0),
            max_wait_sec: Some(0.12),
        });
        assert_eq!(g_reply_timeout.status, "skipped");
        assert!(!g_reply_timeout.fallback_play);
        assert!(g_reply_timeout.lease_id.is_none());

        let g_notice_timeout = mgr.acquire(&PlaybackAcquireRequest {
            client_id: "muse".to_string(),
            priority: TtsPriority::Notice,
            lease_sec: Some(10.0),
            max_wait_sec: Some(0.12),
        });
        assert_eq!(g_notice_timeout.status, "skipped");
        assert!(!g_notice_timeout.fallback_play);
        assert!(g_notice_timeout.lease_id.is_none());

        assert!(mgr.release(&lease1));
    }

    #[test]
    fn test_playback_turn_owner_crash_releases_via_ttl() {
        let mgr = Arc::new(PlaybackTurnManager::new(0.2));

        // 最小リース長 (1.0s) で取得し、release も renew も行わない（クラッシュ想定）
        let g1 = mgr.acquire(&PlaybackAcquireRequest {
            client_id: "gemini".to_string(),
            priority: TtsPriority::Reply,
            lease_sec: Some(1.0),
            max_wait_sec: Some(2.0),
        });
        assert_eq!(g1.status, "acquired");

        let started = Instant::now();
        let g2 = mgr.acquire(&PlaybackAcquireRequest {
            client_id: "muse".to_string(),
            priority: TtsPriority::Reply,
            lease_sec: Some(2.0),
            max_wait_sec: Some(3.0),
        });
        let elapsed = started.elapsed();
        assert_eq!(g2.status, "acquired");
        assert!(!g2.fallback_play);
        assert!(elapsed >= Duration::from_millis(850));
        assert!(elapsed < Duration::from_millis(2500));
        assert!(mgr.release(&g2.lease_id.unwrap()));
    }

    #[test]
    fn test_playback_turn_watch_immediate_barge_in_and_shutdown() {
        let mgr = Arc::new(PlaybackTurnManager::new(0.3));

        // 1. Monologue がリース獲得 → watch が reply 割込みで即座に preempted を返すこと
        let g1 = mgr.acquire(&PlaybackAcquireRequest {
            client_id: "gemini".to_string(),
            priority: TtsPriority::Monologue,
            lease_sec: Some(10.0),
            max_wait_sec: Some(5.0),
        });
        let lease1 = g1.lease_id.unwrap();

        let mgr_w = mgr.clone();
        let lease1_w = lease1.clone();
        let h_watch = std::thread::spawn(move || {
            let t0 = Instant::now();
            let res = mgr_w.watch(&lease1_w, Duration::from_secs(5));
            (res, t0.elapsed())
        });

        std::thread::sleep(Duration::from_millis(40));
        let mgr_r = mgr.clone();
        let h_reply = std::thread::spawn(move || {
            mgr_r.acquire(&PlaybackAcquireRequest {
                client_id: "muse".to_string(),
                priority: TtsPriority::Reply,
                lease_sec: Some(10.0),
                max_wait_sec: Some(5.0),
            })
        });

        let (watch_res, watch_elapsed) = h_watch.join().unwrap();
        assert_eq!(watch_res.status, "preempted");
        assert!(watch_res.preempted);
        assert!(watch_elapsed < Duration::from_millis(250));

        // Monologue 側が即時 release → Reply がすぐ取得できる
        assert!(mgr.release(&lease1));
        let g2 = h_reply.join().unwrap();
        assert_eq!(g2.status, "acquired");
        let lease2 = g2.lease_id.unwrap();

        // 2. watch 待機中に notify_shutdown() されたら即座に status="shutdown" で抜けること
        let mgr_w2 = mgr.clone();
        let lease2_w = lease2.clone();
        let h_watch2 = std::thread::spawn(move || {
            let t0 = Instant::now();
            let res = mgr_w2.watch(&lease2_w, Duration::from_secs(5));
            (res, t0.elapsed())
        });
        std::thread::sleep(Duration::from_millis(40));
        mgr.notify_shutdown();
        let (watch_res2, watch_elapsed2) = h_watch2.join().unwrap();
        assert_eq!(watch_res2.status, "shutdown");
        assert!(!watch_res2.preempted);
        assert!(watch_elapsed2 < Duration::from_millis(250));
    }

    #[test]
    fn test_encode_pcm16_mono_to_wav_header() {
        let pcm = vec![0u8; 960];
        let wav = encode_pcm16_mono_to_wav(&pcm, 48000);
        assert_eq!(wav.len(), 44 + 960);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 48000);
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 960);
    }

    #[test]
    fn test_parse_fetched_models_table() {
        let sample = "\
NAME                                              TYPE    SIZE     FETCHED  TASK         LANGUAGES
irodori-tts-v5-mf                                 q8_0    1.65 GB  yes      synthesis    ja
irodori-tts-v5-mf:f16                             f16     2.73 GB  no       synthesis    ja
irodori-tts-v5-mf:q4_k                            q4_k    1.11 GB  yes      synthesis    ja
";
        let fetched = parse_fetched_models_table(sample);
        // q4_k は禁止されているため除外され、q8_0 のみ含まれること
        assert_eq!(fetched, vec!["irodori-tts-v5-mf:q8_0".to_string()]);
    }

    #[test]
    fn test_parse_worker_synth_line_handles_cancelled_event() {
        // speech.cpp 0.16/0.17 protocol 4 はキャンセル時に {"type":"cancelled","id":"..."} を返す
        let cancelled = parse_worker_synth_line(r#"{"type":"cancelled","id":"req-42"}"#, "req-42").unwrap();
        assert_eq!(cancelled, WorkerSynthLineAction::Cancelled);

        // 別リクエスト ID のイベントは無視する
        let other = parse_worker_synth_line(r#"{"type":"cancelled","id":"req-other"}"#, "req-42").unwrap();
        assert_eq!(other, WorkerSynthLineAction::Ignore);

        let end_ok = parse_worker_synth_line(r#"{"type":"end","id":"req-42","stop":"complete"}"#, "req-42").unwrap();
        assert_eq!(
            end_ok,
            WorkerSynthLineAction::End {
                stop: "complete".to_string()
            }
        );

        let chunk = parse_worker_synth_line(r#"{"type":"chunk","id":"req-42","pcm":"AAAB"}"#, "req-42").unwrap();
        assert_eq!(chunk, WorkerSynthLineAction::Chunk(vec![0, 0, 1]));
    }

    #[test]
    fn test_parse_nvidia_smi_vram_csv_and_warning_evaluation() {
        let csv = "1620, 4096\n";
        assert_eq!(parse_nvidia_smi_vram_csv(csv), Some((1620, 4096)));

        let multi = "512, 2048\n3400, 8192\n";
        assert_eq!(parse_nvidia_smi_vram_csv(multi), Some((3400, 8192)));

        // 1. 未ロード時：空き VRAM 不足＋LocalTTSBridge 稼働中
        let w1 = evaluate_speech_vram_warning(SPEECH_MODEL_Q8_0, Some(1620), Some(4096), true, None).unwrap();
        assert!(w1.contains("1620 MiB"));
        assert!(w1.contains("LocalTTSBridge"));

        // 2. 未ロード時：空き VRAM 不足＋他アプリ競合（ブリッジ停止中）
        let w2 = evaluate_speech_vram_warning(SPEECH_MODEL_Q8_0, Some(1500), Some(4096), false, None).unwrap();
        assert!(w2.contains("1500 MiB"));
        assert!(w2.contains("他の GPU アプリ"));
        assert!(!w2.contains("LocalTTSBridge"));

        // 3. 未ロード時：空き VRAM 十分＋6GB 以下 GPU＋LocalTTSBridge 稼働中
        let w3 = evaluate_speech_vram_warning(SPEECH_MODEL_Q8_0, Some(3200), Some(4096), true, None).unwrap();
        assert!(w3.contains("LocalTTSBridge"));

        // 4. 未ロード時：空き VRAM 十分＋競合なし → q8_0 は警告なし、f16 (推奨 3800 MiB) は警告あり
        assert_eq!(
            evaluate_speech_vram_warning(SPEECH_MODEL_Q8_0, Some(3500), Some(4096), false, None),
            None
        );
        let w_f16 = evaluate_speech_vram_warning(SPEECH_MODEL_F16, Some(3500), Some(4096), false, None).unwrap();
        assert!(w_f16.contains("3800 MiB"));

        // 5. Issue #127: 共有ワーカーロード済み（q8_0）・同一モデル選択中・残り 1732 MiB → 誤警告なし
        assert_eq!(
            evaluate_speech_vram_warning(
                SPEECH_MODEL_Q8_0,
                Some(1732),
                Some(4096),
                false,
                Some(SPEECH_MODEL_Q8_0)
            ),
            None
        );

        // 6. Issue #127: 共有ワーカーロード済み（q8_0）・残り 220 MiB（300 MiB 未満逼迫）→ 警告あり
        let w_tight = evaluate_speech_vram_warning(
            SPEECH_MODEL_Q8_0,
            Some(220),
            Some(4096),
            false,
            Some(SPEECH_MODEL_Q8_0),
        )
        .unwrap();
        assert!(w_tight.contains("共有ホスト稼働中"));
        assert!(w_tight.contains("220 MiB"));

        // 7. Issue #127: 共有ワーカーロード済み（q8_0）・上位モデル f16 選択中・残り 1732 MiB（追加 1900 MiB 不足）→ 切替警告
        let w_upgrade = evaluate_speech_vram_warning(
            SPEECH_MODEL_F16,
            Some(1732),
            Some(4096),
            false,
            Some(SPEECH_MODEL_Q8_0),
        )
        .unwrap();
        assert!(w_upgrade.contains("f16"));
        assert!(w_upgrade.contains("1900 MiB"));

        // 8. Issue #127: 共有ワーカーロード済みでも LocalTTSBridge 同時起動（<=6GB GPU）は警告維持
        let w_bridge_loaded = evaluate_speech_vram_warning(
            SPEECH_MODEL_Q8_0,
            Some(1732),
            Some(4096),
            true,
            Some(SPEECH_MODEL_Q8_0),
        )
        .unwrap();
        assert!(w_bridge_loaded.contains("LocalTTSBridge"));
    }

    #[test]
    fn test_pcm_chunk_coalescer_monotonic_seq_and_alignment() {
        // 48kHz 16-bit mono: 50ms = 4800 bytes, 100ms = 9600 bytes
        let mut c = PcmChunkCoalescer::new(48000);
        // 3000 bytes では初回 50ms 閾値未満なので保留
        assert!(c.push(&vec![1u8; 3000]).is_none());
        // さらに 2001 bytes 追加（計 5001 bytes）→ 偶数 5000 bytes が seq=0 で出力され 1 byte 残留
        let (seq0, out0) = c.push(&vec![2u8; 2001]).expect("first chunk");
        assert_eq!(seq0, 0);
        assert_eq!(out0.len(), 5000);

        // 2 回目以降は 100ms = 9600 bytes 閾値
        assert!(c.push(&vec![3u8; 5000]).is_none());
        let (seq1, out1) = c.push(&vec![4u8; 4599]).expect("second chunk");
        assert_eq!(seq1, 1);
        assert_eq!(out1.len(), 9600);

        // 残り 1200 bytes は flush() で seq=2 として出力
        assert!(c.push(&vec![5u8; 1200]).is_none());
        let (seq2, out2) = c.flush().expect("flush remainder");
        assert_eq!(seq2, 2);
        assert_eq!(out2.len(), 1200);
        assert!(c.flush().is_none());
    }

    #[test]
    fn test_speech_stream_event_ndjson_roundtrip() {
        let meta = SpeechStreamEvent::Meta {
            sample_rate: 48000,
            channels: 1,
            bits_per_sample: 16,
        };
        let chunk = SpeechStreamEvent::Chunk {
            seq: 3,
            pcm: "AAAB".to_string(),
        };
        let end = SpeechStreamEvent::End {
            stop: "complete".to_string(),
            total_pcm_bytes: 96000,
        };
        for ev in [meta, chunk, end, SpeechStreamEvent::Skipped] {
            let line = serde_json::to_string(&ev).unwrap();
            assert!(!line.contains('\n'));
            let back: SpeechStreamEvent = serde_json::from_str(&line).unwrap();
            assert_eq!(back, ev);
        }
    }

    // ==========================================
    // Issue #122: 参照音声の作成・プロファイル分離
    // ==========================================

    fn voice_test_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("mascot_voice_test_{}_{}", tag, Uuid::new_v4().simple()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn test_validate_reference_voice_name_rules() {
        assert_eq!(validate_reference_voice_name("  male_announcer-1 ").unwrap(), "male_announcer-1");
        assert!(validate_reference_voice_name("").is_err());
        assert!(validate_reference_voice_name("   ").is_err());
        assert!(validate_reference_voice_name("日本語").is_err());
        assert!(validate_reference_voice_name("a b").is_err());
        assert!(validate_reference_voice_name("a/b").is_err());
        assert!(validate_reference_voice_name("a.b").is_err());
        // 予約名（大文字小文字を問わない）
        for reserved in ["none", "NONE", "no_ref", "no-ref", "null", "text-only"] {
            assert!(validate_reference_voice_name(reserved).is_err(), "{}", reserved);
        }
        // Windows 予約デバイス名
        for dev in ["con", "PRN", "aux", "nul", "com1", "LPT9"] {
            assert!(validate_reference_voice_name(dev).is_err(), "{}", dev);
        }
        assert!(validate_reference_voice_name("com0").is_ok());
        assert!(validate_reference_voice_name("console").is_ok());
        assert!(validate_reference_voice_name(&"a".repeat(MAX_VOICE_NAME_LEN)).is_ok());
        assert!(validate_reference_voice_name(&"a".repeat(MAX_VOICE_NAME_LEN + 1)).is_err());
    }

    #[test]
    fn test_resolve_voice_profile_priority_and_shared_fallback() {
        let root = voice_test_dir("resolve");
        let profile = root.join("muse_profile");
        let shared = root.join("shared");
        fs::create_dir_all(&profile).unwrap();
        fs::create_dir_all(&shared).unwrap();
        fs::write(profile.join("mine.voice.gguf"), b"p").unwrap();
        fs::write(shared.join("mine.voice.gguf"), b"s").unwrap();
        fs::write(shared.join("legacy.wav"), b"w").unwrap();

        // 同名はプロファイル専用が優先され、worker ID は名前空間付き
        let mine = resolve_voice_in_dirs("muse", &profile, &shared, "mine").unwrap();
        assert_eq!(mine.scope, VoiceScope::Profile);
        assert_eq!(mine.name, "mine");
        assert!(mine.worker_id.starts_with("muse__mine__"));
        assert_eq!(mine.path, profile.join("mine.voice.gguf"));

        // プロファイルに無い名前は共有フォルダへフォールバック（worker ID は素の名前のまま）
        let legacy = resolve_voice_in_dirs("muse", &profile, &shared, "LEGACY").unwrap();
        assert_eq!(legacy.scope, VoiceScope::Shared);
        assert_eq!(legacy.worker_id, "legacy");

        // none / 空 / 存在しない名前は解決しない
        assert!(resolve_voice_in_dirs("muse", &profile, &shared, "none").is_none());
        assert!(resolve_voice_in_dirs("muse", &profile, &shared, "").is_none());
        assert!(resolve_voice_in_dirs("muse", &profile, &shared, "missing").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_profile_worker_voice_ids_are_isolated_between_muse_and_gemini() {
        let root = voice_test_dir("isolate");
        let muse_dir = root.join("muse");
        let gemini_dir = root.join("gemini");
        let shared = root.join("shared");
        fs::create_dir_all(&muse_dir).unwrap();
        fs::create_dir_all(&gemini_dir).unwrap();
        fs::create_dir_all(&shared).unwrap();
        fs::write(muse_dir.join("my_voice.voice.gguf"), b"muse").unwrap();
        fs::write(gemini_dir.join("my_voice.voice.gguf"), b"gemini").unwrap();

        let m = resolve_voice_in_dirs("muse", &muse_dir, &shared, "my_voice").unwrap();
        let g = resolve_voice_in_dirs("gemini", &gemini_dir, &shared, "my_voice").unwrap();
        // 同じ表示名でも 1 つの worker 内で衝突しない
        assert_eq!(m.name, g.name);
        assert_ne!(m.worker_id, g.worker_id);
        assert_ne!(m.path, g.path);
        assert!(m.worker_id.starts_with("muse__"));
        assert!(g.worker_id.starts_with("gemini__"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_profile_worker_voice_id_changes_when_voice_is_overwritten() {
        let root = voice_test_dir("overwrite");
        let profile = root.join("p");
        let shared = root.join("s");
        fs::create_dir_all(&profile).unwrap();
        fs::create_dir_all(&shared).unwrap();
        let path = profile.join("v.voice.gguf");
        fs::write(&path, b"one").unwrap();
        let first = resolve_voice_in_dirs("muse", &profile, &shared, "v").unwrap();

        // 上書き（更新時刻が変わる）後は新しい worker ID になる（worker は同名の重複登録を拒否するため）
        fs::write(&path, b"two").unwrap();
        let f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_modified(std::time::SystemTime::now() + Duration::from_secs(5)).unwrap();
        drop(f);
        let second = resolve_voice_in_dirs("muse", &profile, &shared, "v").unwrap();
        assert_ne!(first.worker_id, second.worker_id);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_list_voice_entries_marks_scope_and_dedupes() {
        let root = voice_test_dir("entries");
        let profile = root.join("p");
        let shared = root.join("s");
        fs::create_dir_all(&profile).unwrap();
        fs::create_dir_all(&shared).unwrap();
        fs::write(profile.join("beta.voice.gguf"), b"x").unwrap();
        fs::write(profile.join("dup.voice.gguf"), b"x").unwrap();
        fs::write(shared.join("alpha.voice.gguf"), b"x").unwrap();
        fs::write(shared.join("Dup.voice.gguf"), b"x").unwrap();

        let entries = list_voice_entries_in_dirs(&profile, &shared);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "beta", "dup"]);
        let scope = |n: &str| entries.iter().find(|e| e.name == n).unwrap().scope;
        assert_eq!(scope("alpha"), VoiceScope::Shared);
        assert_eq!(scope("beta"), VoiceScope::Profile);
        assert_eq!(scope("dup"), VoiceScope::Profile);

        // プロファイルと共有が同一ディレクトリ（未初期化フォールバック）の場合は全て共有扱い
        let same = list_voice_entries_in_dirs(&shared, &shared);
        assert!(same.iter().all(|e| e.scope == VoiceScope::Shared));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_wav_duration_sec_matches_encoded_pcm() {
        let pcm = vec![0u8; 48000 * 2 * 2]; // 48kHz / 16bit mono で 2.0 秒
        let wav = encode_pcm16_mono_to_wav(&pcm, 48000);
        let d = wav_duration_sec(&wav).expect("duration");
        assert!((d - 2.0).abs() < 1e-6, "{}", d);
        assert!(wav_duration_sec(b"not a wav").is_none());
        assert!(wav_duration_sec(&[]).is_none());
    }

    #[test]
    fn test_speak_request_accepts_legacy_json_and_new_fields() {
        // 旧形式（seed / voice_path なし）は既定値 None で受理される
        let legacy: SpeakRequest =
            serde_json::from_str(r#"{"client_id":"muse","text":"こんにちは","voice":"x"}"#).unwrap();
        assert!(legacy.seed.is_none());
        assert!(legacy.voice_path.is_none());

        let new_req: SpeakRequest = serde_json::from_str(
            r#"{"client_id":"muse","text":"t","voice":"none","seed":42,"voice_path":"C:\\v.voice.gguf","priority":"monologue"}"#,
        )
        .unwrap();
        assert_eq!(new_req.seed, Some(42));
        assert_eq!(new_req.voice_path.as_deref(), Some("C:\\v.voice.gguf"));
        assert_eq!(new_req.priority, TtsPriority::Monologue);
        assert!(MAX_SYNTH_SEED < (1u64 << 53));
    }

    #[test]
    fn test_voice_design_model_table_parsing_and_cli_arg() {
        let table = r#"
NAME                      TYPE  SIZE    FETCHED  TASK       LANGUAGES
irodori-tts-v5            q8_0  1.66 GB yes      synthesis  ja
irodori-tts-v5:f16        f16   2.75 GB no       synthesis  ja
irodori-tts-v5-mf         q8_0  1.65 GB yes      synthesis  ja
irodori-tts-v5-mf:f16     f16   2.73 GB no       synthesis  ja
"#;
        let fetched = parse_fetched_models_table(table);
        assert!(fetched.contains(&VOICE_DESIGN_SPEECH_MODEL.to_string()));
        assert!(fetched.contains(&SPEECH_MODEL_Q8_0.to_string()));
        assert!(!fetched.contains(&SPEECH_MODEL_F16.to_string()));
        assert_eq!(speech_cli_model_arg(VOICE_DESIGN_SPEECH_MODEL), "irodori-tts-v5");

        let vd: VoiceDesignTakeRequest = serde_json::from_str(
            r#"{"client_id":"muse","text":"こんにちは","voice_caption":"落ち着いた低い男性の声","instructions":"丁寧に","seed":77}"#,
        )
        .unwrap();
        assert_eq!(vd.voice_caption, "落ち着いた低い男性の声");
        assert_eq!(vd.instructions.as_deref(), Some("丁寧に"));
        assert_eq!(vd.seed, Some(77));
    }

    #[test]
    fn test_estimate_wav_median_f0_hz_detects_sine_pitch() {
        let sr = 48000u32;
        let freq = 240.0f64;
        let samples = sr as usize; // 1 秒
        let mut pcm = Vec::with_capacity(samples * 2);
        for i in 0..samples {
            let t = i as f64 / sr as f64;
            let v = (2.0 * std::f64::consts::PI * freq * t).sin();
            let s = (v * 16000.0) as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        let wav = encode_pcm16_mono_to_wav(&pcm, sr);
        let f0 = estimate_wav_median_f0_hz(&wav).expect("f0");
        assert!((f0 - freq).abs() < 8.0, "expected ~{}Hz, got {}Hz", freq, f0);
    }

    #[test]
    fn test_issue154_cfg_scale_clamp_and_out_of_range_helpers() {
        assert_eq!(clamp_cfg_scale_voice_caption(None), None);
        assert_eq!(clamp_cfg_scale_voice_caption(Some(f32::NAN)), None);
        assert_eq!(clamp_cfg_scale_voice_caption(Some(f32::INFINITY)), None);
        assert_eq!(clamp_cfg_scale_voice_caption(Some(0.0)), None);
        assert_eq!(clamp_cfg_scale_voice_caption(Some(-2.0)), None);
        assert_eq!(clamp_cfg_scale_voice_caption(Some(0.2)), Some(1.0));
        assert_eq!(clamp_cfg_scale_voice_caption(Some(3.5)), Some(3.5));
        assert_eq!(clamp_cfg_scale_voice_caption(Some(12.0)), Some(5.0));

        assert!(is_synth_out_of_range_error(
            "speech worker 合成エラー (out_of_range): the speech came out as numbers that are not finite"
        ));
        assert!(is_synth_out_of_range_error("values are not finite"));
        assert!(!is_synth_out_of_range_error("Connection refused"));

        let s1 = next_out_of_range_fallback_seed(Some(42));
        assert_ne!(s1, 42);
        assert!(s1 > 0 && s1 <= MAX_SYNTH_SEED);
        let s2 = next_out_of_range_fallback_seed(None);
        assert!(s2 > 0 && s2 <= MAX_SYNTH_SEED);

        let log = format_out_of_range_meta_log(
            "pcm_stream",
            "secretary",
            true,
            Some(5.0),
            true,
            "irodori-tts-v5-mf:q8_0",
            "Vulkan1",
        );
        assert!(log.contains("path=pcm_stream"));
        assert!(log.contains("voice=secretary"));
        assert!(log.contains("has_instructions=true"));
        assert!(log.contains("cfg_scale=5.00"));
        assert!(log.contains("retry_attempted=true"));

        assert!(is_vulkan_device_name("Vulkan1"));
        assert!(is_vulkan_device_name("vulkan0"));
        assert!(!is_vulkan_device_name("CPU"));
        assert!(!is_vulkan_device_name("unknown"));
    }

    #[test]
    fn test_issue155_vulkan_fp32_override_store_roundtrip_and_version_invalidation() {
        assert_eq!(
            normalize_speech_version_token("speech.cpp 0.16.0, C API 4.6"),
            "0.16.0"
        );
        assert_eq!(normalize_speech_version_token("0.16.0"), "0.16.0");
        assert_eq!(normalize_speech_version_token("v0.18.0"), "0.18.0");

        let mut store = VulkanFp32OverrideStore::default();
        assert!(!has_vulkan_fp32_override(
            &store,
            "Vulkan1",
            "irodori-tts-v5-mf:q8_0",
            "0.16.0"
        ));

        // 登録後は大文字小文字を問わずヒットする
        assert!(record_vulkan_fp32_override(
            &mut store,
            "Vulkan1",
            "irodori-tts-v5-mf:q8_0",
            "speech.cpp 0.16.0, C API 4.6"
        ));
        assert!(has_vulkan_fp32_override(
            &store,
            "vulkan1",
            "irodori-tts-v5-mf:q8_0",
            "0.16.0"
        ));
        // 重複登録は変更なし (false)
        assert!(!record_vulkan_fp32_override(
            &mut store,
            "Vulkan1",
            "irodori-tts-v5-mf:q8_0",
            "0.16.0"
        ));
        // 別モデルや speech.cpp バージョン更新後はヒットしない（自動再評価）
        assert!(!has_vulkan_fp32_override(
            &store,
            "Vulkan1",
            "irodori-tts-v5:q8_0",
            "0.16.0"
        ));
        assert!(!has_vulkan_fp32_override(
            &store,
            "Vulkan1",
            "irodori-tts-v5-mf:q8_0",
            "0.18.0"
        ));
        // 非 Vulkan デバイスは記録しない
        assert!(!record_vulkan_fp32_override(
            &mut store,
            "CPU",
            "irodori-tts-v5-mf:q8_0",
            "0.16.0"
        ));

        // 新バージョンで再記録すると旧バージョン記録が置換される
        assert!(record_vulkan_fp32_override(
            &mut store,
            "Vulkan1",
            "irodori-tts-v5-mf:q8_0",
            "0.18.0"
        ));
        assert_eq!(store.entries.len(), 1);
        assert!(has_vulkan_fp32_override(
            &store,
            "Vulkan1",
            "irodori-tts-v5-mf:q8_0",
            "0.18.0"
        ));

        // ファイル保存・再読込のラウンドトリップ
        let tmp_dir = std::env::temp_dir().join(format!(
            "muse_issue155_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let path = tmp_dir.join("vulkan_fp32_overrides.json");
        save_vulkan_fp32_overrides_to(&path, &store).expect("save");
        let loaded = load_vulkan_fp32_overrides_from(&path);
        assert_eq!(loaded, store);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
