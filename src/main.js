// main.js - Muse Desktop Gadget 本番フロントエンドコントローラー

const invoke = window.__TAURI__ ? window.__TAURI__.core.invoke : async (cmd, args) => {
  console.log(`[Mock Invoke] ${cmd}`, args);
  if (cmd === 'get_gadget_config') return { size_mode: 'small', message_limit: 5, hotkey: 'Ctrl+Shift+M' };
  if (cmd === 'get_chat_messages') return [
    { role: 'assistant', text: 'こんにちは！Muse です。何かお手伝いできることはありますか？' },
    { role: 'user', text: '今日のタスクを教えて。' },
    { role: 'assistant', text: '承知しました！本日のスケジュールを確認しますね。' }
  ];
  if (cmd === 'get_delivery_status') return {
    total_count: 3,
    assistant_count: 2,
    user_count: 1,
    last_user_index: 1,
    last_assistant_index: 2,
    delivery_status: 'ok',
    delivery_detail: null,
    session_focused: false
  };
  if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 17, remaining_percent: 83, reset_text: '1週間の上限は11月6日にリセットされます', updated_at: '2026-11-02 21:00' };
  if (cmd === 'check_for_app_update') return {
    update_available: false,
    current_version: '1.1.11',
    latest_version: null,
    show_badge: false,
    show_bubble: false,
    distribution_url: 'https://mowthow-works.com/desktop-mascot-for-muse/',
    notify_enabled: true
  };
  if (cmd === 'handle_update_notification_action') return {
    update_available: false,
    current_version: '1.1.11',
    latest_version: null,
    show_badge: false,
    show_bubble: false,
    distribution_url: 'https://mowthow-works.com/desktop-mascot-for-muse/',
    notify_enabled: true
  };
  if (cmd === 'open_release_page') return null;
  return {};
};

// UI 要素の取得
const statusDot = document.getElementById('status-dot');
const planBadge = document.getElementById('plan-badge');

const btnOpenBrowser = document.getElementById('btn-open-browser');
const btnToggleSession = document.getElementById('btn-toggle-session');
const btnRefreshAll = document.getElementById('btn-refresh-all');
const btnToggleSize = document.getElementById('btn-toggle-size');
const btnMinimize = document.getElementById('btn-minimize');
const btnClose = document.getElementById('btn-close');
const dragHeader = document.getElementById('drag-header');

const avatarContainer = document.getElementById('avatar-container');
const avatarVideoA = document.getElementById('avatar-video-a');
const avatarVideoB = document.getElementById('avatar-video-b');
const avatarLipsyncCanvas = document.getElementById('avatar-lipsync-canvas');

// <video> 要素のエラー検知と自律復旧リスナー (Issue #31)
[avatarVideoA, avatarVideoB].forEach((videoEl, idx) => {
  if (videoEl) {
    videoEl.addEventListener('error', (e) => {
      console.error(`avatarVideo${idx === 0 ? 'A' : 'B'} error:`, e);
      setTimeout(() => {
        loadAvatar(true);
      }, 500);
    });
  }
});
const avatarFallback = document.getElementById('avatar-fallback');
const btnFetchAvatar = document.getElementById('btn-fetch-avatar');
const avatarNameEl = document.getElementById('avatar-name');
const avatarNameTextEl = document.getElementById('avatar-name-text');
const avatarLimitBadgeEl = document.getElementById('avatar-limit-badge');
const avatarUpdateBadgeEl = document.getElementById('avatar-update-badge');
const avatarStatusPillEl = document.getElementById('avatar-status-pill');
const avatarStatusTextEl = document.getElementById('avatar-status-text');
const unreadBadgeEl = document.getElementById('unread-badge');
const avatarColumn = document.getElementById('avatar-column');
const mascotRestoreBtn = document.getElementById('mascot-restore-btn');

let unreadCount = 0;

// マスコット吹き出し要素
const mascotBubble = document.getElementById('mascot-bubble');
const mascotBubbleTitle = mascotBubble ? mascotBubble.querySelector('.mascot-bubble-title') : null;
const mascotBubbleChatNameEl = document.getElementById('mascot-bubble-chat-name');
const mascotTtsStatusEl = document.getElementById('mascot-tts-status');
const mascotTtsLabelEl = document.getElementById('mascot-tts-label');
const mascotBubbleText = document.getElementById('mascot-bubble-text');
const mascotBubbleCursor = document.getElementById('mascot-bubble-cursor');
const btnBubbleClose = document.getElementById('btn-bubble-close');
const mascotBubbleOptions = document.getElementById('mascot-bubble-options');

// マスコットミニ入力バー要素 (Issue #27) ＋ おまかせショートカット (Issue #68) ＋ チャット名ラベル (Issue #94)
const mascotInputBar = document.getElementById('mascot-input-bar');
const mascotInputChatHeaderEl = document.getElementById('mascot-input-chat-header');
const mascotInputChatNameEl = document.getElementById('mascot-input-chat-name');
const avatarThreadBadgeEl = document.getElementById('avatar-thread-badge');
const mascotThreadPopoverEl = document.getElementById('mascot-thread-popover');
const mascotThreadPopoverListEl = document.getElementById('mascot-thread-popover-list');
const mascotThreadPopoverStatusEl = document.getElementById('mascot-thread-popover-status');
const btnThreadPopoverClose = document.getElementById('btn-thread-popover-close');
const mascotInputField = document.getElementById('mascot-input-field');
const btnMascotInputSend = document.getElementById('btn-mascot-input-send');
const btnMascotInputMic = document.getElementById('btn-mascot-input-mic');
const mascotMicIcon = document.getElementById('mascot-mic-icon');
const mascotMicModeBadge = document.getElementById('mascot-mic-mode-badge');
const mascotSttStatus = document.getElementById('mascot-stt-status');
const btnMascotInputClose = document.getElementById('btn-mascot-input-close');
const btnMascotQuickInput = document.getElementById('btn-mascot-quick-input');
const mascotShortcutChips = document.getElementById('mascot-shortcut-chips');
const mascotShortcutNote = document.getElementById('mascot-shortcut-note');

const limitPercentText = document.getElementById('limit-percent-text');
const limitProgressBar = document.getElementById('limit-progress-bar');
const limitResetText = document.getElementById('limit-reset-text');
const btnRefreshLimit = document.getElementById('btn-refresh-limit');

const chatSyncIndicator = document.getElementById('chat-sync-indicator');
const msgLimitSelect = document.getElementById('msg-limit-select');
const chatMessagesContainer = document.getElementById('chat-messages');

const chatInput = document.getElementById('chat-input');
const btnSendMessage = document.getElementById('btn-send-message');
const footerSyncTime = document.getElementById('footer-sync-time');

const healthR1 = document.getElementById('health-r1');
const healthR2 = document.getElementById('health-r2');
const healthR3 = document.getElementById('health-r3');
const healthR5 = document.getElementById('health-r5');

let isSessionVisible = false;
let isSessionFocused = false;
const MASCOT_ORIGINATED_REPLY_TTL_MS = 120000;
let mascotOriginatedReplyPending = null; // { expiresAt: number } | null (Issue #120)
let deferredMascotReply = null; // { text: string, committedByTimer: boolean } | null (Issue #120)
let lastReplySuppressedLogAt = 0;

function markMascotOriginatedReplyPending() {
  mascotOriginatedReplyPending = {
    expiresAt: Date.now() + MASCOT_ORIGINATED_REPLY_TTL_MS,
  };
  deferredMascotReply = null;
}

function isMascotOriginatedReplyPending(now = Date.now()) {
  if (!mascotOriginatedReplyPending) return false;
  if (now >= mascotOriginatedReplyPending.expiresAt) {
    mascotOriginatedReplyPending = null;
    return false;
  }
  return true;
}

function clearMascotOriginatedReplyPending() {
  mascotOriginatedReplyPending = null;
  deferredMascotReply = null;
}

function canDisplayAssistantBubbleNow() {
  if (!document.body.classList.contains('mode-mascot')) return false;
  const isInputActive = Boolean(mascotInputBar && !mascotInputBar.classList.contains('hidden'));
  if (isInputActive) return false;
  if (!isSessionVisible) return true;
  // Issue #120 パターンB: 裏側でセッション画面が開いている（非フォーカス）状態でも、
  // マスコット入力バー／選択肢起点の返信待ち中は吹き出し・TTS を許可する
  return !isSessionFocused && isMascotOriginatedReplyPending();
}

function logReplyDisplaySuppressed(reason) {
  const now = Date.now();
  if (now - lastReplySuppressedLogAt < 5000) return;
  lastReplySuppressedLogAt = now;
  try {
    Promise.resolve(
      invoke('log_session_recovery_event', {
        event: 'reply_display_suppressed',
        detail: `reason=${reason}, visible=${isSessionVisible}, focused=${isSessionFocused}, mascot_pending=${isMascotOriginatedReplyPending(now)}`,
      })
    ).catch(() => {});
  } catch (_) {}
}
let currentLimit = 5;
let lastSeenAssistantText = null;
let consecutiveEmptyChatPollCount = 0;
let pendingAssistantText = null;

function markEmptyChatBaselineIfUnset() {
  if (lastSeenAssistantText === null) {
    lastSeenAssistantText = '';
  }
  consecutiveEmptyChatPollCount = 0;
}
let assistantCommitTimer = null;
let lastAssistantTextChangedAt = 0;
let lastKnownAvatarBlobUrl = null;
let typingTimer = null;
let autoHideTimer = null;
let currentBubbleKind = 'message'; // 'message' | 'quote' | 'update'
let currentUpdateBubbleVersion = null;
let currentUpdateInfo = null;
let currentChatTitle = null; // セッション WebView から同期された現在のチャット名 (Issue #94)
let bubbleSnapshotChatTitle = null; // 表示中の吹き出し本文に紐付くスナップショットチャット名 (Issue #94)
let threadBadgeHighlightTimer = null;
const THREAD_BADGE_HIGHLIGHT_MS = 1200;
let isThreadPopoverOpen = false;
let isSwitchingThread = false;
let threadPopoverLoadSeq = 0;
let threadBadgePointerDownPos = null;
let threadSwitchIgnorePrevText = null;
let threadSwitchIgnoreUntil = 0;
let pendingUpdateBubbleVersion = null;
let isCheckingAppUpdate = false;

// ==========================================
// ルパン風パタパタタイピング吹き出し制御
// ==========================================
function cleanMascotMessageText(text) {
  if (!text) return '';
  return text
    .replace(/^[\s\uFEFF\xA0\u3000]+/g, '')  // 先頭の空白・改行・全角スペース・NBSP等を完全に除去
    .replace(/[\s\uFEFF\xA0\u3000]+$/g, '')  // 末尾の空白を除去
    .replace(/^[ \t\u3000]+/gm, '');          // 各行頭の不自然なインデントを除去
}

function applyMascotBubbleDirectionClass(onLeft) {
  const heroCard = document.getElementById('hero-card');
  if (!heroCard) return;
  if (onLeft) {
    heroCard.classList.add('bubble-on-left');
    heroCard.classList.remove('bubble-on-right');
  } else {
    heroCard.classList.add('bubble-on-right');
    heroCard.classList.remove('bubble-on-left');
  }
  scheduleSyncMascotHitRects();
}

let mascotHitSyncPending = false;

function collectMascotHitRects() {
  if (!document.body.classList.contains('mode-mascot')) return [];
  const ids = ['avatar-column', 'avatar-thread-badge', 'mascot-thread-popover', 'mascot-bubble', 'mascot-input-bar'];
  const rects = [];
  for (const id of ids) {
    const el = document.getElementById(id);
    if (!el || el.classList.contains('hidden')) continue;
    if (typeof window.getComputedStyle === 'function' && window.getComputedStyle(el).display === 'none') {
      continue;
    }
    const r = el.getBoundingClientRect();
    if (r && r.width > 0 && r.height > 0) {
      rects.push({
        x: r.left,
        y: r.top,
        width: r.width,
        height: r.height,
      });
    }
  }
  return rects;
}

function syncMascotHitRectsNow() {
  mascotHitSyncPending = false;
  if (!document.body.classList.contains('mode-mascot')) return;
  const rects = collectMascotHitRects();
  invoke('update_mascot_hit_rects', { rects }).catch(() => {});
}

function scheduleSyncMascotHitRects() {
  if (!document.body.classList.contains('mode-mascot')) return;
  if (mascotHitSyncPending) return;
  mascotHitSyncPending = true;
  if (typeof window.requestAnimationFrame === 'function') {
    window.requestAnimationFrame(syncMascotHitRectsNow);
  } else {
    setTimeout(syncMascotHitRectsNow, 16);
  }
}

async function updateMascotBubbleDirection() {
  if (!document.body.classList.contains('mode-mascot')) return;
  const heroCard = document.getElementById('hero-card');
  if (!heroCard) return;

  const currentOnLeft = !heroCard.classList.contains('bubble-on-right');
  try {
    const shouldBeOnLeft = await invoke('sync_mascot_bubble_direction', { currentOnLeft });
    applyMascotBubbleDirectionClass(Boolean(shouldBeOnLeft));
  } catch (_) {}
}

// ==========================================
// Web Audio API サウンドエンジン (Issue #24)
// ==========================================
let audioCtx = null;
let typingAudioBuffers = [];

function getAudioContext() {
  if (!audioCtx) {
    const AudioContextClass = window.AudioContext || window.webkitAudioContext;
    if (AudioContextClass) {
      audioCtx = new AudioContextClass();
      initTypingBuffers();
    }
  }
  if (audioCtx && audioCtx.state === 'suspended') {
    audioCtx.resume().catch(() => {});
  }
  return audioCtx;
}

// メカニカルキースイッチの打鍵音バッファを事前生成（4バリエーション）
function initTypingBuffers() {
  if (!audioCtx || typingAudioBuffers.length > 0) return;
  const sampleRate = audioCtx.sampleRate;
  const duration = 0.035; // 35ms の打鍵音
  const length = Math.floor(sampleRate * duration);

  // 4種類の打鍵バリエーション（ピッチや共鳴を少しずつ変えてリアルな人間味を出す）
  const configs = [
    { startFreq: 1400, endFreq: 480, lowFreq: 320, noiseMix: 0.08 },
    { startFreq: 1250, endFreq: 420, lowFreq: 280, noiseMix: 0.06 },
    { startFreq: 1550, endFreq: 520, lowFreq: 350, noiseMix: 0.07 },
    { startFreq: 1350, endFreq: 450, lowFreq: 300, noiseMix: 0.09 },
  ];

  for (let i = 0; i < 4; i++) {
    const buffer = audioCtx.createBuffer(1, length, sampleRate);
    const data = buffer.getChannelData(0);
    const cfg = configs[i];

    for (let j = 0; j < length; j++) {
      const t = j / sampleRate;
      // ピッチ急降下（硬質なキースイッチ接触音「カチッ」）
      const freq1 = cfg.startFreq * Math.exp(-t * 180) + cfg.endFreq;
      const attack = Math.sin(2 * Math.PI * freq1 * t) * Math.exp(-t * 150);

      // 底打ちの低音共鳴音「コッ」
      const bottom = Math.sin(2 * Math.PI * cfg.lowFreq * t) * Math.exp(-t * 100);

      // わずかなクリックノイズ（指先とキートップの接触）
      const noise = (Math.random() * 2 - 1) * Math.exp(-t * 260) * cfg.noiseMix;

      data[j] = (attack * 0.8 + bottom * 0.45 + noise) * (1 - t / duration);
    }
    typingAudioBuffers.push(buffer);
  }
}

// カタカタタイピング音の再生（心地よい打鍵リズムにスロットリング）
let lastTypingSoundTime = 0;
function playTypingSound() {
  // 会話モード中は単体側のカタカタ音を抑止する（Issue #110 Phase 2a）
  if (conversationModeActive) return;
  if (pluginSettings.sound_enabled === false) return;
  const ctx = getAudioContext();
  if (!ctx || typingAudioBuffers.length === 0) return;

  const now = ctx.currentTime;
  // 60ms 以内の連続再生はスロットル（秒間約16打鍵の心地よい「カタカタカタ…」リズムを維持）
  if (now - lastTypingSoundTime < 0.060) return;
  lastTypingSoundTime = now;

  const volumeRatio = Math.max(0, Math.min(100, Number(pluginSettings.sound_volume) ?? 30)) / 100;
  if (volumeRatio <= 0) return;

  try {
    const buf = typingAudioBuffers[Math.floor(Math.random() * typingAudioBuffers.length)];
    const source = ctx.createBufferSource();
    source.buffer = buf;

    const gain = ctx.createGain();
    gain.gain.value = volumeRatio * 1.0;

    source.connect(gain);
    gain.connect(ctx.destination);
    source.start(now);
  } catch (_) {}
}

// 新着通知音「ピコン♪」（2音アルペジオチャイム）
function playNotificationSound() {
  // 会話モード中は単体側のピコン音を抑止する（Issue #110 Phase 2a）
  if (conversationModeActive) return;
  if (pluginSettings.sound_enabled === false) return;
  const ctx = getAudioContext();
  if (!ctx) return;

  const volumeRatio = Math.max(0, Math.min(100, Number(pluginSettings.sound_volume) ?? 30)) / 100;
  if (volumeRatio <= 0) return;

  try {
    const now = ctx.currentTime;
    // 1音目: C6 (1046.5Hz)
    const osc1 = ctx.createOscillator();
    const gain1 = ctx.createGain();
    osc1.type = 'sine';
    osc1.frequency.setValueAtTime(1046.5, now);
    gain1.gain.setValueAtTime(volumeRatio * 0.45, now);
    gain1.gain.exponentialRampToValueAtTime(0.001, now + 0.12);

    osc1.connect(gain1);
    gain1.connect(ctx.destination);
    osc1.start(now);
    osc1.stop(now + 0.12);

    // 2音目: G6 (1567.98Hz)
    const osc2 = ctx.createOscillator();
    const gain2 = ctx.createGain();
    osc2.type = 'sine';
    osc2.frequency.setValueAtTime(1567.98, now + 0.08);
    gain2.gain.setValueAtTime(0.001, now);
    gain2.gain.setValueAtTime(volumeRatio * 0.55, now + 0.08);
    gain2.gain.exponentialRampToValueAtTime(0.0001, now + 0.35);

    osc2.connect(gain2);
    gain2.connect(ctx.destination);
    osc2.start(now + 0.08);
    osc2.stop(now + 0.35);
  } catch (_) {}
}

// マスコットクリック時の「ポコッ♪」音
function playTouchReactionSound() {
  if (pluginSettings.sound_enabled === false) return;
  const ctx = getAudioContext();
  if (!ctx) return;

  const volumeRatio = Math.max(0, Math.min(100, Number(pluginSettings.sound_volume) ?? 30)) / 100;
  if (volumeRatio <= 0) return;

  try {
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();

    osc.type = 'sine';
    osc.frequency.setValueAtTime(420, now);
    osc.frequency.exponentialRampToValueAtTime(680, now + 0.05);

    gain.gain.setValueAtTime(volumeRatio * 0.4, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.12);

    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.12);
  } catch (_) {}
}

// ==========================================
// 外部 TTS ブリッジ音声読み上げ制御 (Issue #72, #73)
// ==========================================
const TTS_DEFAULT_ENDPOINT_URL = 'http://127.0.0.1:8080/tts';
const TTS_MAX_CHARS = 1000;
const TTS_CHUNK_MIN_CHARS = 10;
const TTS_FIRST_CHUNK_SOFT_MAX_CHARS = 24;
const TTS_CHUNK_SOFT_MAX_CHARS = 50;
const STT_DEFAULT_ENDPOINT_URL = 'http://127.0.0.1:8081';
const MIC_MODE_LONG_PRESS_MS = 600;

let sttRecorder = null;
let isSttRecording = false;
let isSttStarting = false;
let isSttTranscribing = false;
let isKeyboardPttActive = false;
let pttReleaseRequested = false;
let pttReleaseCleanup = null;
let sttStatusClearTimer = null;
let micLongPressTimer = null;
let micLongPressCleanup = null;
let suppressNextMicClick = false;
let isSttModeSwitching = false;

let currentTtsAudio = null;
let currentTtsAudioCancel = null;
let ttsRequestSeq = 0;
let conversationModeActive = false; // 会話モード中フラグ（揮発・非永続：Phase 2a Issue #110）
let activeConversationSpeech = null; // { speechId, mySeq, sentFirstAudio, lastAudioTime, heartbeatTimer }
let ttsDebounceTimer = null;
let isTtsPipelineActive = false;
let isTtsSynthesizing = false;
let deferredAutoHidePending = false;
let activeTtsLease = null; // { leaseId, endpointUrl, engine, seq }
let ttsLeaseRenewTimer = null;
let ttsLeaseWatchBackoffTimer = null;
let ttsLeaseWatchBackoffResolve = null;

// Issue #118: speech.cpp PCM ストリーミング再生・アンダーラン対策・句点ポーズ定数
const TTS_PCM_PREBUFFER_MS = 200;
const TTS_PCM_MAX_PENDING_BUFFER_MS = 10000;
const TTS_PCM_UNDERRUN_FALLBACK_LIMIT = 2;
const TTS_PCM_RTFX_WINDOW_SIZE = 3;
const TTS_PCM_RTFX_FALLBACK_THRESHOLD = 1.05;
const TTS_SENTENCE_PAUSE_MS = 180;
const TTS_COMMA_PAUSE_MS = 40;

let ttsPcmStreamingDisabledForSession = false;
let ttsPcmRecentRtfxSamples = [];
let activeTtsStreamPlayer = null;
const ttsPcmStreamHandlers = new Map();

// Stage 3 (Issue #100) / 案 4 Phase 1a (Issue #128): 感情演出（案 3 枠と光 ＋ 案 1 下地 ＋ 案 4 多層合成・感情符・頬赤み・ハイブリッド遷移）
const EMOTION_FADE_IN_SEC = 0.25;
const EMOTION_FADE_OUT_SEC = 0.6;
const EMOTION_COLOR_LERP_SEC = 0.25;
const EMOTION_MOUTH_GAIN_LERP_SEC = 0.25;
const EMOTION_BLINK_TRANSITION_COOLDOWN_MS = 1200;
const EMOTION_BLINK_TRANSITION_MS = 90;
const EMOTION_BLINK_SWAP_OFFSET_MS = 45;
const EMOTION_RETURN_HOLD_FADE_THRESHOLD = 0.35;

let activeEmotionCategory = 'neutral';
let activeEmotionAppliedTag = null;
let activeEmotionSlot = null;
let displayedEmotionCategory = 'neutral';
let displayedEmotionSlot = null;
let pendingEmotionSwap = null;
let lastEmotionBlinkTransitionAt = -999999;
let activeEmotionEnteredAt = 0;
let activeEmotionPulse = 0;
let activeEmotionMouthGain = 1.0;
let activeEmotionFade = 0.0;
let activeEmotionCurRgb = [56, 189, 248];
let activeEmotionSpeaking = false;
let emotionFadeOutRafId = null;
let emotionLastFrameAt = 0;
let emotionPreviewTimer = null;
let emotionPreviewRafId = null;
let emotionPreviewActive = false;
let emotionPreviewSeq = 0;
let emotionPreviewMarksOverride = null;
let emotionPreviewIntensityOverride = null;
const emotionSparkles = Array.from({ length: 5 }, (_, i) => ({
  phase: i * 0.21,
  speed: 0.36 + i * 0.06,
  size: 2.2 + (i % 3) * 0.7,
}));

function getEmotionTagApi() {
  if (typeof window !== 'undefined' && window.MascotEmotionTags) {
    return window.MascotEmotionTags;
  }
  return null;
}

function getEmotionProfile(category) {
  const api = getEmotionTagApi();
  if (api && api.EMOTION_PROFILES) {
    return api.EMOTION_PROFILES[category] || api.EMOTION_PROFILES.neutral;
  }
  return {
    category: 'neutral',
    hex: '#38bdf8',
    rgb: [56, 189, 248],
    mouthGain: 1.0,
    tiltDeg: 0,
    yOffsetPx: 0,
    eyeHalfBias: 0,
    blinkIntervalMs: [3200, 5600],
    eyeBlinkPolicy: 'normal',
    blushAlpha: 0,
    markType: null,
  };
}

function buildFallbackEmotionSlot(category) {
  const api = getEmotionTagApi();
  if (api && typeof api.buildEmotionSlot === 'function') {
    return api.buildEmotionSlot(category);
  }
  const prof = getEmotionProfile(category);
  const cat = prof.category || 'neutral';
  const isNeutral = cat === 'neutral';
  const markType = isNeutral ? null : (prof.markType || null);
  return {
    category: cat,
    baseKey: isNeutral ? null : `emotion_${cat}_base`,
    browKey: isNeutral ? null : `emotion_${cat}_brow`,
    eyeKey: isNeutral ? null : `emotion_${cat}_eye`,
    mouthCloseKey: isNeutral ? null : `emotion_${cat}_mouth_close`,
    mouthKey: isNeutral ? null : `emotion_${cat}_mouth`,
    blushKey: isNeutral ? null : `emotion_${cat}_blush`,
    sharedBlushKey: 'emotion_blush',
    markType,
    markKey: markType ? `emotion_mark_${markType}` : null,
    optionalBaseAsset: isNeutral ? null : `emotion_${cat}_base.png`,
    optionalBrowAsset: isNeutral ? null : `emotion_${cat}_brow.png`,
    optionalEyeAsset: isNeutral ? null : `emotion_${cat}_eye.png`,
    optionalMouthCloseAsset: isNeutral ? null : `emotion_${cat}_mouth_close.png`,
    optionalMouthAsset: isNeutral ? null : `emotion_${cat}_mouth.png`,
    optionalBlushAsset: isNeutral ? null : `emotion_${cat}_blush.png`,
    optionalMarkAsset: markType ? `emotion_mark_${markType}.png` : null,
  };
}

function isReducedMotionPreferred() {
  if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
    try {
      return Boolean(window.matchMedia('(prefers-reduced-motion: reduce)').matches);
    } catch (_) {}
  }
  return false;
}

function stripMascotEmotionTagsForDisplay(text) {
  const api = getEmotionTagApi();
  if (api && typeof api.stripEmotionTags === 'function') {
    return api.stripEmotionTags(text);
  }
  return String(text || '')
    .replace(/\[\/?[a-zA-Z][a-zA-Z0-9_-]{0,31}\]/g, ' ')
    .replace(/[ \t]{2,}/g, ' ')
    .trim();
}

function parseMascotEmotionTags(rawText, options = {}) {
  const api = getEmotionTagApi();
  if (api && typeof api.parseEmotionTags === 'function') {
    return api.parseEmotionTags(rawText, options);
  }
  const stripped = stripMascotEmotionTagsForDisplay(rawText);
  const engine = options && options.engine === 'external' ? 'external' : 'speech_cpp';
  return {
    rawText: String(rawText || '').trim(),
    displayText: stripped,
    ttsText: engine === 'speech_cpp' ? String(rawText || '').trim() : stripped,
    category: 'neutral',
    appliedTag: null,
    hasExplicitTag: false,
    mouthGain: 1.0,
    profile: getEmotionProfile('neutral'),
    emotionSlot: buildFallbackEmotionSlot('neutral'),
  };
}

function resolveEmotionExpressionIntensity() {
  if (typeof emotionPreviewIntensityOverride === 'number' && Number.isFinite(emotionPreviewIntensityOverride)) {
    return Math.max(0, Math.min(1, emotionPreviewIntensityOverride));
  }
  const ttsCfg = pluginSettings && pluginSettings.tts;
  if (ttsCfg && typeof ttsCfg.emotion_expression_intensity === 'number' && Number.isFinite(ttsCfg.emotion_expression_intensity)) {
    return Math.max(0, Math.min(100, ttsCfg.emotion_expression_intensity)) / 100;
  }
  // 明示設定がない場合のみ OS の prefers-reduced-motion: reduce を尊重して既定 OFF
  if (isReducedMotionPreferred()) {
    return 0;
  }
  return 1.0;
}

function resolveEmotionMarksEnabled() {
  if (resolveEmotionExpressionIntensity() <= 0) return false;
  if (typeof emotionPreviewMarksOverride === 'boolean') {
    return emotionPreviewMarksOverride;
  }
  const ttsCfg = pluginSettings && pluginSettings.tts;
  // 実機質感判断前の仮置き既定 true（OFF で記号のみ確実に非表示）
  return ttsCfg ? ttsCfg.emotion_marks_enabled !== false : true;
}

function requestEmotionDisplayTransition(targetCategory, targetSlot, nowMs) {
  const cleanCat = targetCategory || 'neutral';
  const cleanSlot = cleanCat === 'neutral' ? null : (targetSlot || buildFallbackEmotionSlot(cleanCat));
  if (cleanCat === displayedEmotionCategory && !pendingEmotionSwap) {
    displayedEmotionSlot = cleanSlot;
    return;
  }
  const intensity = resolveEmotionExpressionIntensity();
  const now = nowMs > 0 ? nowMs : (typeof performance !== 'undefined' ? performance.now() : Date.now());
  const canBlinkMask =
    intensity > 0 &&
    !isReducedMotionPreferred() &&
    cleanCat !== 'surprised' &&
    hasEyePartsForPack(lipsyncPack) &&
    now - lastEmotionBlinkTransitionAt >= EMOTION_BLINK_TRANSITION_COOLDOWN_MS;

  if (!canBlinkMask) {
    displayedEmotionCategory = cleanCat;
    displayedEmotionSlot = cleanSlot;
    pendingEmotionSwap = null;
    return;
  }
  lastEmotionBlinkTransitionAt = now;
  pendingEmotionSwap = {
    targetCategory: cleanCat,
    targetSlot: cleanSlot,
    startAt: now,
    swapAt: now + EMOTION_BLINK_SWAP_OFFSET_MS,
    endAt: now + EMOTION_BLINK_TRANSITION_MS,
    committed: false,
  };
}

function stepPendingEmotionSwap(nowMs) {
  if (!pendingEmotionSwap) return null;
  const now = nowMs > 0 ? nowMs : (typeof performance !== 'undefined' ? performance.now() : Date.now());
  if (!pendingEmotionSwap.committed && now >= pendingEmotionSwap.swapAt) {
    displayedEmotionCategory = pendingEmotionSwap.targetCategory;
    displayedEmotionSlot = pendingEmotionSwap.targetSlot;
    pendingEmotionSwap.committed = true;
  }
  if (now >= pendingEmotionSwap.endAt) {
    pendingEmotionSwap = null;
    return null;
  }
  const elapsed = now - pendingEmotionSwap.startAt;
  return elapsed < 20 || elapsed > 70 ? 'half' : 'close';
}

function cancelEmotionPreview(clearOverrides = true) {
  emotionPreviewSeq++;
  if (emotionPreviewTimer) {
    clearTimeout(emotionPreviewTimer);
    emotionPreviewTimer = null;
  }
  if (emotionPreviewRafId !== null && typeof cancelAnimationFrame === 'function') {
    cancelAnimationFrame(emotionPreviewRafId);
    emotionPreviewRafId = null;
  }
  emotionPreviewActive = false;
  if (clearOverrides) {
    emotionPreviewMarksOverride = null;
    emotionPreviewIntensityOverride = null;
  }
}

function isSystemBorderPriorityLocked() {
  if (!avatarContainer) return false;
  // 優先順位: チャレンジ停止・未ログイン・エラー(赤: limit-danger) > 生成中(黄: working) > 発話中感情(案3) > 平常色
  if (avatarContainer.classList.contains('limit-danger')) return true;
  if (latestMuseSyncedState === 'working' || latestMuseSyncedState === 'making_something') return true;
  return false;
}

function clearAvatarEmotionRimStyle() {
  if (!avatarContainer) return;
  avatarContainer.style.borderColor = '';
  avatarContainer.style.boxShadow = '';
}

function applyAvatarEmotionRim(effAlpha, rgb) {
  if (!avatarContainer) return;
  if (isSystemBorderPriorityLocked() || activeEmotionCategory === 'neutral' || effAlpha <= 0.01) {
    clearAvatarEmotionRimStyle();
    return;
  }
  const baseRgb =
    avatarContainer.classList.contains('limit-safe')
      ? [16, 185, 129]
      : avatarContainer.classList.contains('limit-neutral')
        ? [148, 163, 184]
        : [56, 189, 248];
  const r = Math.round(baseRgb[0] + (rgb[0] - baseRgb[0]) * effAlpha);
  const g = Math.round(baseRgb[1] + (rgb[1] - baseRgb[1]) * effAlpha);
  const b = Math.round(baseRgb[2] + (rgb[2] - baseRgb[2]) * effAlpha);
  const glowRadius = Math.round(14 + 10 * effAlpha);
  const glowAlpha = (0.32 + 0.36 * effAlpha).toFixed(2);
  avatarContainer.style.borderColor = `rgba(${r}, ${g}, ${b}, 0.92)`;
  avatarContainer.style.boxShadow = `0 8px 24px rgba(0, 0, 0, 0.55), 0 0 ${glowRadius}px rgba(${r}, ${g}, ${b}, ${glowAlpha})`;
}

function setActiveMascotEmotion(parsed, options = {}) {
  const fromPreview = Boolean(options && options.fromPreview);
  if (!fromPreview) {
    cancelEmotionPreview(true);
  }
  const cat = parsed && parsed.category ? parsed.category : 'neutral';
  const now = typeof performance !== 'undefined' ? performance.now() : Date.now();
  const changed = cat !== activeEmotionCategory || !activeEmotionSpeaking;
  const nextSlot = parsed && parsed.emotionSlot ? parsed.emotionSlot : buildFallbackEmotionSlot(cat);
  activeEmotionCategory = cat;
  activeEmotionAppliedTag = parsed ? parsed.appliedTag || null : null;
  activeEmotionSlot = nextSlot;
  activeEmotionSpeaking = true;
  if (emotionFadeOutRafId !== null && typeof cancelAnimationFrame === 'function') {
    cancelAnimationFrame(emotionFadeOutRafId);
    emotionFadeOutRafId = null;
  }
  if (changed) {
    activeEmotionEnteredAt = now;
    activeEmotionPulse = 1.0;
    const prof = getEmotionProfile(cat);
    // 待機からの立ち上がり時は目標色へ即スナップ（チャンク間切替時は 0.25s 線形補間を維持）
    if (activeEmotionFade <= 0.05) {
      activeEmotionCurRgb = [prof.rgb[0], prof.rgb[1], prof.rgb[2]];
    }
    requestEmotionDisplayTransition(cat, nextSlot, now);
  }
  if (avatarLipsyncCanvas) {
    avatarLipsyncCanvas.dataset.emotionCategory = cat;
    avatarLipsyncCanvas.dataset.emotionTag = activeEmotionAppliedTag || '';
  }
  if (avatarContainer) {
    avatarContainer.dataset.emotionCategory = cat;
  }
  const intensity = resolveEmotionExpressionIntensity();
  if (intensity > 0 && cat !== 'neutral') {
    activeEmotionFade = Math.max(activeEmotionFade, 0.25);
    applyAvatarEmotionRim(intensity * activeEmotionFade, activeEmotionCurRgb);
  } else {
    clearAvatarEmotionRimStyle();
  }
}

function hideLipsyncCanvasIfIdle() {
  if (isTtsPipelineActive || currentTtsAudio || emotionPreviewActive) return;
  if (avatarLipsyncCanvas) {
    avatarLipsyncCanvas.classList.remove('is-active');
    avatarLipsyncCanvas.dataset.lipsyncSlot = '';
    avatarLipsyncCanvas.dataset.lipsyncEye = '';
    if (!isLipsyncAvailable()) {
      const ctx = avatarLipsyncCanvas.getContext ? avatarLipsyncCanvas.getContext('2d') : null;
      if (ctx) ctx.clearRect(0, 0, avatarLipsyncCanvas.width || 512, avatarLipsyncCanvas.height || 512);
    }
  }
  lipsyncCurrentSlot = null;
  lipsyncCurrentEyeSlot = 'open';
  lipsyncBlinkStartAt = 0;
  lipsyncNextBlinkAt = 0;
}

function beginEmotionFadeOut(immediate = false, hideWhenDone = false) {
  activeEmotionSpeaking = false;
  if (emotionFadeOutRafId !== null && typeof cancelAnimationFrame === 'function') {
    cancelAnimationFrame(emotionFadeOutRafId);
    emotionFadeOutRafId = null;
  }
  if (immediate || activeEmotionFade <= 0.01 || typeof requestAnimationFrame !== 'function') {
    activeEmotionFade = 0;
    activeEmotionPulse = 0;
    activeEmotionMouthGain = 1.0;
    activeEmotionCategory = 'neutral';
    activeEmotionAppliedTag = null;
    activeEmotionSlot = null;
    displayedEmotionCategory = 'neutral';
    displayedEmotionSlot = null;
    pendingEmotionSwap = null;
    emotionPreviewMarksOverride = null;
    emotionPreviewIntensityOverride = null;
    clearAvatarEmotionRimStyle();
    if (avatarLipsyncCanvas) {
      avatarLipsyncCanvas.dataset.emotionCategory = '';
      avatarLipsyncCanvas.dataset.emotionTag = '';
    }
    if (avatarContainer) {
      avatarContainer.dataset.emotionCategory = '';
    }
    if (isLipsyncAvailable()) {
      try {
        renderLipsyncCanvasWithEmotion('close', 'open');
      } catch (_) {}
    } else if (avatarLipsyncCanvas) {
      const ctx = avatarLipsyncCanvas.getContext ? avatarLipsyncCanvas.getContext('2d') : null;
      if (ctx && typeof ctx.clearRect === 'function') {
        ctx.clearRect(0, 0, avatarLipsyncCanvas.width || 512, avatarLipsyncCanvas.height || 512);
      }
    }
    if (immediate || hideWhenDone) {
      hideLipsyncCanvasIfIdle();
    }
    return;
  }
  let prev = typeof performance !== 'undefined' ? performance.now() : Date.now();
  const step = (now) => {
    if (activeEmotionSpeaking) {
      emotionFadeOutRafId = null;
      return;
    }
    const dt = Math.min(0.05, Math.max(0.001, (now - prev) / 1000));
    prev = now;
    activeEmotionFade = Math.max(0, activeEmotionFade - dt / EMOTION_FADE_OUT_SEC);
    // 戻り時の余韻ホールド：前半（fade > 0.35）は表情を保ち、後半で瞬きマスク遷移により neutral へ復帰
    if (activeEmotionFade <= EMOTION_RETURN_HOLD_FADE_THRESHOLD && displayedEmotionCategory !== 'neutral' && !pendingEmotionSwap) {
      requestEmotionDisplayTransition('neutral', null, now);
    }
    const intensity = resolveEmotionExpressionIntensity();
    const eyeSlot = isLipsyncAvailable() ? computePartsBlinkEyeSlot(lipsyncPack, now) : 'open';
    try {
      renderLipsyncCanvasWithEmotion('close', eyeSlot, now, 0);
    } catch (_) {
      applyAvatarEmotionRim(intensity * activeEmotionFade, activeEmotionCurRgb);
    }
    if (activeEmotionFade > 0.01) {
      emotionFadeOutRafId = requestAnimationFrame(step);
    } else {
      emotionFadeOutRafId = null;
      beginEmotionFadeOut(true, true);
    }
  };
  emotionFadeOutRafId = requestAnimationFrame(step);
}

const EMOTION_PREVIEW_DEMO_MOUTH_PATTERN = [
  'small',
  'mid',
  'open',
  'mid',
  'open',
  'small',
  'close',
  'small',
  'open',
  'mid',
  'open',
  'small',
];

function computeEmotionPreviewDemoMouthState(elapsedMs, durationMs, pack) {
  if (!pack) return { mouthSlot: 'close', speakingNorm: 0 };
  const hasMouth =
    pack.ready_mode === 'parts'
      ? hasMouthPartsForPack(pack)
      : Boolean((pack.ready_mode === '4step' || pack.ready_mode === '2step') && pack.open);
  if (!hasMouth) return { mouthSlot: 'close', speakingNorm: 0 };

  const leadCloseMs = 450;
  const tailCloseMs = 650;
  if (elapsedMs < leadCloseMs || elapsedMs >= Math.max(leadCloseMs + 200, durationMs - tailCloseMs)) {
    return { mouthSlot: 'close', speakingNorm: 0 };
  }
  const stepMs = 115;
  const idx = Math.floor((elapsedMs - leadCloseMs) / stepMs) % EMOTION_PREVIEW_DEMO_MOUTH_PATTERN.length;
  const rawSlot = EMOTION_PREVIEW_DEMO_MOUTH_PATTERN[idx] || 'close';
  const mouthSlot =
    pack.ready_mode === 'parts'
      ? resolvePartsMouthSlot(pack, rawSlot)
      : pack[rawSlot]
        ? rawSlot
        : rawSlot === 'close'
          ? 'close'
          : 'open';
  const normMap = { open: 0.72, mid: 0.45, small: 0.22, close: 0 };
  return { mouthSlot, speakingNorm: normMap[mouthSlot] || 0 };
}

function startEmotionExpressionPreview(payload) {
  if (!payload || typeof payload !== 'object') return;
  // 実発話中はプレビューを抑止して本発話を優先する
  if (isTtsPipelineActive || currentTtsAudio) return;

  // 保存直後（settings-updated 経由の loadLipsyncPack 実行中）は新パックのデコード完了を待ってから開始する
  if (lipsyncPackLoadPromise) {
    cancelEmotionPreview(false);
    const reqSeq = ++emotionPreviewSeq;
    lipsyncPackLoadPromise.finally(() => {
      if (reqSeq !== emotionPreviewSeq) return;
      if (isTtsPipelineActive || currentTtsAudio) return;
      startEmotionExpressionPreview(payload);
    });
    return;
  }

  const rawCat = String(payload.category || 'neutral').trim().toLowerCase();
  const prof = getEmotionProfile(rawCat);
  const cat = prof.category || 'neutral';
  const durationMs = Math.max(500, Math.min(6000, Number(payload.duration_ms) || 2400));
  const lipsyncDemo = Boolean(payload.lipsync_demo);

  cancelEmotionPreview(false);
  emotionPreviewMarksOverride = typeof payload.marks_enabled === 'boolean' ? payload.marks_enabled : null;
  emotionPreviewIntensityOverride =
    typeof payload.intensity === 'number' && Number.isFinite(payload.intensity)
      ? Math.max(0, Math.min(100, payload.intensity)) / 100
      : null;

  if (cat === 'neutral') {
    beginEmotionFadeOut(false, true);
    return;
  }

  emotionPreviewActive = true;
  if (lipsyncDeactivateTimer) {
    clearTimeout(lipsyncDeactivateTimer);
    lipsyncDeactivateTimer = null;
  }
  if (avatarLipsyncCanvas) {
    if (!avatarLipsyncCanvas.width || !avatarLipsyncCanvas.height) {
      avatarLipsyncCanvas.width = 512;
      avatarLipsyncCanvas.height = 512;
    }
    avatarLipsyncCanvas.classList.add('is-active');
  }

  const parsed = {
    category: cat,
    appliedTag: null,
    emotionSlot: buildFallbackEmotionSlot(cat),
    profile: prof,
  };
  setActiveMascotEmotion(parsed, { fromPreview: true });

  const startedAt = typeof performance !== 'undefined' ? performance.now() : Date.now();
  const tickPreview = (now) => {
    if (!emotionPreviewActive || isTtsPipelineActive || currentTtsAudio) {
      emotionPreviewRafId = null;
      return;
    }
    const elapsedMs = Math.max(0, now - startedAt);
    const eyeSlot = isLipsyncAvailable() ? computePartsBlinkEyeSlot(lipsyncPack, now) : 'open';
    const demoMouth = lipsyncDemo
      ? computeEmotionPreviewDemoMouthState(elapsedMs, durationMs, lipsyncPack)
      : { mouthSlot: 'close', speakingNorm: 0 };
    try {
      renderLipsyncCanvasWithEmotion(demoMouth.mouthSlot, eyeSlot, now, demoMouth.speakingNorm);
    } catch (_) {}
    if (typeof requestAnimationFrame === 'function') {
      emotionPreviewRafId = requestAnimationFrame(tickPreview);
    }
  };
  if (typeof requestAnimationFrame === 'function') {
    emotionPreviewRafId = requestAnimationFrame(tickPreview);
  } else {
    try {
      renderLipsyncCanvasWithEmotion('close', 'open');
    } catch (_) {}
  }

  emotionPreviewTimer = setTimeout(() => {
    emotionPreviewTimer = null;
    emotionPreviewActive = false;
    if (emotionPreviewRafId !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(emotionPreviewRafId);
      emotionPreviewRafId = null;
    }
    beginEmotionFadeOut(false);
  }, durationMs);
}

function drawOption4CheekBlush(ctx, cw, ch, prof, slot, effIntensity) {
  if (!ctx || effIntensity <= 0.01 || !prof || !(prof.blushAlpha > 0)) return;
  const alpha = Math.min(1, prof.blushAlpha * effIntensity);
  if (alpha <= 0.01) return;
  const customBlush =
    (slot && slot.blushKey && lipsyncDecodedImages[slot.blushKey]) ||
    (slot && slot.sharedBlushKey && lipsyncDecodedImages[slot.sharedBlushKey]) ||
    lipsyncDecodedImages.emotion_blush ||
    null;

  ctx.save();
  if (customBlush) {
    ctx.globalAlpha = alpha;
    drawFittedSquareImage(ctx, customBlush, cw, ch);
  } else {
    // プロシージャル頬赤み（パーツ未配置時の標準フォールバック）
    const cheeks = [
      { cx: cw * 0.34, cy: ch * 0.56 },
      { cx: cw * 0.66, cy: ch * 0.56 },
    ];
    const rx = cw * 0.095;
    const ry = ch * 0.055;
    for (const c of cheeks) {
      ctx.save();
      ctx.translate(c.cx, c.cy);
      ctx.scale(1, ry / rx);
      const g = ctx.createRadialGradient(0, 0, rx * 0.05, 0, 0, rx);
      g.addColorStop(0, `rgba(255, 118, 150, ${(0.42 * alpha).toFixed(3)})`);
      g.addColorStop(0.55, `rgba(255, 142, 170, ${(0.18 * alpha).toFixed(3)})`);
      g.addColorStop(1, 'rgba(255, 142, 170, 0)');
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.arc(0, 0, rx, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }
  }
  ctx.restore();
}

function drawOption4EmotionMark(ctx, cw, ch, prof, slot, tSec, effIntensity) {
  if (!ctx || effIntensity <= 0.01 || !resolveEmotionMarksEnabled()) return;
  const markType = prof && prof.markType ? prof.markType : null;
  if (!markType) return;

  const animOn = !isReducedMotionPreferred();
  const s = cw / 280;
  const enteredMs = activeEmotionEnteredAt > 0 ? Math.max(0, tSec * 1000 - activeEmotionEnteredAt) : 1000;
  const popT = animOn ? Math.min(1, enteredMs / 200) : 1;
  const popScale = popT < 1 ? 0.82 + 0.18 * (1 - Math.pow(1 - popT, 3)) : 1.0;

  // 円形クリップ安全域（中心から半径 42% 以内）にアンカー配置
  const isLeft = markType === 'sweat';
  const ax = cw * (isLeft ? 0.24 : 0.76);
  const ay = ch * (isLeft ? 0.28 : 0.25);

  const customMark = slot && slot.markKey ? lipsyncDecodedImages[slot.markKey] : null;
  if (customMark) {
    const box = cw * 0.15 * popScale;
    ctx.save();
    ctx.globalAlpha = effIntensity;
    ctx.drawImage(customMark, ax - box / 2, ay - box / 2, box, box);
    ctx.restore();
    return;
  }

  ctx.save();
  ctx.globalAlpha = effIntensity;
  ctx.lineJoin = 'round';
  ctx.lineCap = 'round';

  if (markType === 'note') {
    // happy: 音符 ♪（右上・軽い上下ゆらぎ）
    const bob = animOn ? Math.sin(tSec * 3.4) * 2.6 * s : 0;
    ctx.translate(ax, ay + bob);
    ctx.scale(popScale, popScale);
    ctx.rotate(-0.12);
    const drawNotePath = () => {
      ctx.beginPath();
      ctx.ellipse(-4.5 * s, 9.5 * s, 6.2 * s, 4.6 * s, -0.35, 0, Math.PI * 2);
      ctx.moveTo(0.8 * s, 8.5 * s);
      ctx.lineTo(0.8 * s, -11.5 * s);
      ctx.quadraticCurveTo(9.5 * s, -9.5 * s, 9.5 * s, -2.5 * s);
    };
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.96)';
    ctx.lineWidth = 5.4 * s;
    drawNotePath();
    ctx.stroke();

    ctx.fillStyle = '#fb923c';
    ctx.strokeStyle = '#fb923c';
    ctx.lineWidth = 3.0 * s;
    ctx.beginPath();
    ctx.ellipse(-4.5 * s, 9.5 * s, 5.6 * s, 4.0 * s, -0.35, 0, Math.PI * 2);
    ctx.fill();
    ctx.beginPath();
    ctx.moveTo(0.8 * s, 8.5 * s);
    ctx.lineTo(0.8 * s, -11.5 * s);
    ctx.quadraticCurveTo(9.5 * s, -9.5 * s, 9.5 * s, -2.5 * s);
    ctx.stroke();
  } else if (markType === 'bang') {
    // surprised: マンガ風 !!（右上・キレのあるポップイン）
    const jitter = animOn ? activeEmotionPulse * Math.sin(tSec * 28) * 1.4 * s : 0;
    ctx.translate(ax + jitter, ay);
    ctx.scale(popScale, popScale);
    ctx.rotate(0.16);
    const bars = [-5.2 * s, 5.2 * s];
    for (const bx of bars) {
      // 白縁取り
      ctx.strokeStyle = 'rgba(255, 255, 255, 0.96)';
      ctx.lineWidth = 6.2 * s;
      ctx.beginPath();
      ctx.moveTo(bx, -13.5 * s);
      ctx.lineTo(bx - 0.6 * s, 2.5 * s);
      ctx.stroke();
      ctx.fillStyle = 'rgba(255, 255, 255, 0.96)';
      ctx.beginPath();
      ctx.arc(bx - 0.8 * s, 10.2 * s, 3.8 * s, 0, Math.PI * 2);
      ctx.fill();
      // 本体シアン
      ctx.strokeStyle = '#38bdf8';
      ctx.lineWidth = 3.2 * s;
      ctx.beginPath();
      ctx.moveTo(bx, -13.5 * s);
      ctx.lineTo(bx - 0.6 * s, 2.5 * s);
      ctx.stroke();
      ctx.fillStyle = '#38bdf8';
      ctx.beginPath();
      ctx.arc(bx - 0.8 * s, 10.2 * s, 2.2 * s, 0, Math.PI * 2);
      ctx.fill();
    }
  } else if (markType === 'sweat') {
    // sad: 汗滴 💧（左上・ゆっくり滴る微アニメ）
    const drift = animOn ? ((tSec * 0.5) % 1) * 4.5 * s : 0;
    ctx.translate(ax, ay + drift);
    ctx.scale(popScale, popScale);
    ctx.beginPath();
    ctx.moveTo(0, -13.0 * s);
    ctx.bezierCurveTo(8.5 * s, -2.0 * s, 9.5 * s, 9.5 * s, 0, 11.8 * s);
    ctx.bezierCurveTo(-9.5 * s, 9.5 * s, -8.5 * s, -2.0 * s, 0, -13.0 * s);
    ctx.closePath();
    const grad = ctx.createLinearGradient(0, -12 * s, 0, 12 * s);
    grad.addColorStop(0, '#bae6fd');
    grad.addColorStop(1, '#3b82f6');
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.96)';
    ctx.lineWidth = 3.2 * s;
    ctx.stroke();
    ctx.fillStyle = grad;
    ctx.fill();
    // ハイライト
    ctx.fillStyle = 'rgba(255, 255, 255, 0.85)';
    ctx.beginPath();
    ctx.ellipse(-2.6 * s, 1.5 * s, 1.6 * s, 3.4 * s, 0.25, 0, Math.PI * 2);
    ctx.fill();
  } else if (markType === 'focus') {
    // serious: 控えめなシャープ集中アクセント（3本放射ライン・怒りマークほど強すぎない塩梅）
    const pulseAlpha = animOn ? 0.8 + 0.2 * Math.sin(tSec * 2.4) : 1.0;
    ctx.globalAlpha = effIntensity * pulseAlpha;
    ctx.translate(ax, ay);
    ctx.scale(popScale, popScale);
    const rays = [
      [-8 * s, 3 * s, -2 * s, -9 * s],
      [-2 * s, 7 * s, 9 * s, -5 * s],
      [2 * s, 11 * s, 12 * s, 5 * s],
    ];
    for (const [x1, y1, x2, y2] of rays) {
      ctx.strokeStyle = 'rgba(255, 255, 255, 0.92)';
      ctx.lineWidth = 4.6 * s;
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.lineTo(x2, y2);
      ctx.stroke();

      ctx.strokeStyle = '#818cf8';
      ctx.lineWidth = 2.2 * s;
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.lineTo(x2, y2);
      ctx.stroke();
    }
  }
  ctx.restore();
}

function drawOption3EmotionOverlay(ctx, cw, ch, tSec, effIntensity) {
  if (!ctx || effIntensity <= 0.01 || activeEmotionCategory === 'neutral') return;
  ctx.save();
  if (activeEmotionCategory === 'happy') {
    const g = ctx.createRadialGradient(cw / 2, ch / 2, cw * 0.34, cw / 2, ch / 2, cw * 0.52);
    g.addColorStop(0, 'rgba(251, 146, 60, 0)');
    g.addColorStop(1, `rgba(251, 146, 60, ${(0.24 * effIntensity).toFixed(3)})`);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, cw, ch);
    for (let idx = 0; idx < emotionSparkles.length; idx++) {
      const p = emotionSparkles[idx];
      const cyc = (tSec * p.speed + p.phase) % 1;
      const x = cw * (0.18 + ((idx * 17) % 64) / 100) + Math.sin(tSec * 1.8 + idx) * (cw * 0.018);
      const y = ch * (0.84 - cyc * 0.68);
      const a = Math.sin(cyc * Math.PI) * 0.72 * effIntensity;
      ctx.fillStyle = `rgba(255, 224, 150, ${a.toFixed(3)})`;
      ctx.beginPath();
      ctx.arc(x, y, p.size * (cw / 280), 0, Math.PI * 2);
      ctx.fill();
    }
  } else if (activeEmotionCategory === 'gentle') {
    const br = 0.5 + 0.5 * Math.sin(tSec * 1.8);
    const g = ctx.createRadialGradient(cw / 2, ch / 2, cw * 0.32, cw / 2, ch / 2, cw * 0.52);
    g.addColorStop(0, 'rgba(244, 168, 204, 0)');
    g.addColorStop(1, `rgba(244, 168, 204, ${((0.12 + 0.11 * br) * effIntensity).toFixed(3)})`);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, cw, ch);
  } else if (activeEmotionCategory === 'surprised' && activeEmotionPulse > 0.02) {
    const r1 = cw * (0.33 + (1 - activeEmotionPulse) * 0.18);
    const r2 = cw * (0.28 + (1 - activeEmotionPulse) * 0.22);
    ctx.strokeStyle = `rgba(56, 189, 248, ${(activeEmotionPulse * 0.78 * effIntensity).toFixed(3)})`;
    ctx.lineWidth = Math.max(1, 3.5 * (cw / 280) * activeEmotionPulse);
    ctx.beginPath();
    ctx.arc(cw / 2, ch / 2, r1, 0, Math.PI * 2);
    ctx.stroke();
    ctx.strokeStyle = `rgba(224, 242, 254, ${(activeEmotionPulse * 0.55 * effIntensity).toFixed(3)})`;
    ctx.lineWidth = Math.max(1, 2.0 * (cw / 280) * activeEmotionPulse);
    ctx.beginPath();
    ctx.arc(cw / 2, ch / 2, r2, 0, Math.PI * 2);
    ctx.stroke();
  } else if (activeEmotionCategory === 'sad') {
    const g = ctx.createLinearGradient(0, 0, 0, ch);
    g.addColorStop(0, `rgba(30, 58, 138, ${(0.24 * effIntensity).toFixed(3)})`);
    g.addColorStop(0.55, 'rgba(59, 130, 246, 0.03)');
    g.addColorStop(1, `rgba(30, 41, 59, ${(0.22 * effIntensity).toFixed(3)})`);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, cw, ch);
  } else if (activeEmotionCategory === 'serious') {
    const g = ctx.createRadialGradient(cw / 2, ch / 2, cw * 0.37, cw / 2, ch / 2, cw * 0.51);
    g.addColorStop(0, 'rgba(129, 140, 248, 0)');
    g.addColorStop(1, `rgba(129, 140, 248, ${(0.26 * effIntensity).toFixed(3)})`);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, cw, ch);
  }
  ctx.restore();
}

// Stage 2: プロバイダ情報・チャレンジ停止ゲート状態
let activeProviderInfo = {
  key: 'muse',
  display_name: 'Muse',
  default_avatar_name: 'ラッキー',
  default_tts_voice: null,
  default_tts_caption: null,
  default_tts_speaker: null,
  capabilities: {
    supports_usage_limit: true,
    supports_model_name_badge: false,
    syncs_avatar_name_from_session: true,
    supports_remote_avatar_video: true,
    supports_custom_session_url: false,
    supports_live_quotes: true
  }
};
let lastKnownModelName = null;
let isChallengeBlocked = false;
let isAutomationChallengeWarningActive = false;
let activeChallengeState = null;

function getProviderDisplayName() {
  return (activeProviderInfo && activeProviderInfo.display_name) || 'Muse';
}

function isAutomationChallengeWarning(state) {
  // fail-closed: manual_login 由来のみ警告抑止し、automation および未指定時は警告赤を最優先する
  return Boolean(state && state.blocked && state.origin !== 'manual_login');
}

function applyProviderBrandingUI() {
  const displayName = getProviderDisplayName();
  const supportsUsageLimit = activeProviderInfo?.capabilities?.supports_usage_limit !== false;

  const appTitleEl = document.querySelector('.app-title');
  if (appTitleEl) appTitleEl.textContent = displayName;

  const avatarPlaceholderEl = document.querySelector('.avatar-placeholder-text');
  if (avatarPlaceholderEl) avatarPlaceholderEl.textContent = displayName;

  if (btnOpenBrowser) {
    btnOpenBrowser.title = `ブラウザで ${displayName} を開く (R6)`;
  }
  if (mascotInputField) {
    mascotInputField.placeholder = `${displayName} に質問... (Enterで送信 / Escで閉じる)`;
  }
  if (chatInput && !chatInput.disabled) {
    chatInput.placeholder = `${displayName} にメッセージを入力... (Enterで送信)`;
  }
  const hotkeyTipEl = document.querySelector('.hotkey-tip');
  if (hotkeyTipEl && activeProviderInfo?.default_hotkey) {
    hotkeyTipEl.innerHTML = `ホットキー: <kbd>${activeProviderInfo.default_hotkey}</kbd>`;
  }
  if (mascotBubbleTitle && currentBubbleKind === 'message') {
    mascotBubbleTitle.textContent = displayName;
  }

  const limitTitleEl = document.querySelector('.limit-title');
  const btnRefreshLimitEl = document.getElementById('btn-refresh-limit');
  if (supportsUsageLimit) {
    if (avatarNameEl) avatarNameEl.title = 'クリックで利用枠を最新化 / ドラッグで移動';
    if (limitTitleEl) limitTitleEl.textContent = '利用枠 (Weekly)';
    if (btnRefreshLimitEl) btnRefreshLimitEl.title = '利用枠を再取得';
    if (healthR5) healthR5.title = 'R5: 利用枠セレクタ';
  } else {
    if (avatarNameEl) avatarNameEl.title = 'クリックでモデル・状態を最新化 / ドラッグで移動';
    if (limitTitleEl) limitTitleEl.textContent = 'モデル / 状態';
    if (btnRefreshLimitEl) btnRefreshLimitEl.title = 'モデル・状態を再取得';
    if (healthR5) healthR5.title = 'R5: モデル表示セレクタ';
  }
}

// ==========================================
// TTS連動 PNGTuber 4段階リップシンク制御 (Issue #80)
// ==========================================
let lipsyncPack = null;
let lipsyncPackLoadPromise = null;
let lipsyncDecodedImages = {};
let lipsyncCurrentSlot = null;
let lipsyncCurrentEyeSlot = 'open';
let lipsyncRafId = null;
let lipsyncDeactivateTimer = null;
let lipsyncActiveSource = null;
let lipsyncActiveAnalyser = null;
let lipsyncActiveGain = null;
let lipsyncAgcPeak = 0.08;
let lipsyncPrevNorm = 0;
let lipsyncSmoothedNorm = 0;
let lipsyncLastSwitchAt = 0;
let lipsyncNextBlinkAt = 0;
let lipsyncBlinkUntil = 0;
let lipsyncBlinkStartAt = 0;

function hasMouthPartsForPack(pack) {
  return Boolean(pack && (pack.mouth_open || pack.mouth_mid || pack.mouth_small));
}

function hasEyePartsForPack(pack) {
  return Boolean(pack && (pack.eye_close || pack.eye_half));
}

function isLipsyncAvailable() {
  if (!lipsyncPack || !lipsyncPack.close) return false;
  if (lipsyncPack.ready_mode === 'parts') {
    return hasMouthPartsForPack(lipsyncPack) || hasEyePartsForPack(lipsyncPack);
  }
  return Boolean(
    (lipsyncPack.ready_mode === '4step' || lipsyncPack.ready_mode === '2step') &&
    lipsyncPack.open
  );
}

function isDrawableLipsyncImage(img) {
  if (!img) return false;
  if (typeof img.complete === 'boolean' && !img.complete) return false;
  const w = Number(img.naturalWidth || img.width || 0);
  const h = Number(img.naturalHeight || img.height || 0);
  return w > 0 && h > 0;
}

function decodeLipsyncImage(src) {
  return new Promise((resolve) => {
    if (!src || typeof Image === 'undefined') {
      resolve(null);
      return;
    }
    const img = new Image();
    img.onload = () => {
      if (typeof img.decode === 'function') {
        img
          .decode()
          .then(() => resolve(isDrawableLipsyncImage(img) ? img : null))
          .catch(() => resolve(isDrawableLipsyncImage(img) ? img : null));
      } else {
        resolve(isDrawableLipsyncImage(img) ? img : null);
      }
    };
    img.onerror = () => resolve(null);
    img.src = src;
  });
}

function loadLipsyncPack() {
  const run = (async () => {
    try {
      const pack = await invoke('get_lipsync_pack');
      if (
        pack &&
        typeof pack === 'object' &&
        (pack.ready_mode === 'parts' || pack.ready_mode === '4step' || pack.ready_mode === '2step')
      ) {
        lipsyncPack = pack;
        const decoded = {};
        const keys = [
          'close',
          'small',
          'mid',
          'open',
          'blink',
          'eye_half',
          'eye_close',
          'mouth_small',
          'mouth_mid',
          'mouth_open',
        ];
        await Promise.all(
          keys.map(async (key) => {
            if (pack[key]) {
              const img = await decodeLipsyncImage(pack[key]);
              if (img) decoded[key] = img;
            }
          })
        );
        // Issue #100 案4 予約: emotion_<category>_<part>.png が存在すれば追加デコード
        if (pack.emotion_parts && typeof pack.emotion_parts === 'object') {
          const emoEntries = Object.entries(pack.emotion_parts);
          await Promise.all(
            emoEntries.map(async ([emoKey, dataUrl]) => {
              if (typeof dataUrl === 'string' && dataUrl) {
                const img = await decodeLipsyncImage(dataUrl);
                if (img) decoded[emoKey] = img;
              }
            })
          );
        }
        if (lipsyncPack === pack) {
          lipsyncDecodedImages = decoded;
          if (avatarLipsyncCanvas && isDrawableLipsyncImage(decoded.close)) {
            const nw = decoded.close.naturalWidth || decoded.close.width || 512;
            const nh = decoded.close.naturalHeight || decoded.close.height || 512;
            const side = Math.min(512, Math.max(64, Math.min(nw, nh)));
            if (avatarLipsyncCanvas.width !== side || avatarLipsyncCanvas.height !== side) {
              avatarLipsyncCanvas.width = side;
              avatarLipsyncCanvas.height = side;
            }
          }
        }
      } else {
        lipsyncPack = null;
        lipsyncDecodedImages = {};
        deactivateLipsyncLayer(true);
      }
    } catch (err) {
      console.warn('[Lipsync] Failed to load lipsync pack:', err);
      lipsyncPack = null;
      lipsyncDecodedImages = {};
    }
  })();

  lipsyncPackLoadPromise = run;
  run.finally(() => {
    if (lipsyncPackLoadPromise === run) {
      lipsyncPackLoadPromise = null;
    }
  });
  return run;
}

function drawFittedSquareImage(ctx, img, cw, ch) {
  if (!ctx || !img) return;
  const iw = img.naturalWidth || img.width || cw;
  const ih = img.naturalHeight || img.height || ch;
  const edge = Math.min(iw, ih);
  const sx = Math.floor((iw - edge) / 2);
  const sy = Math.floor((ih - edge) / 2);
  ctx.drawImage(img, sx, sy, edge, edge, 0, 0, cw, ch);
}

function resolvePartsMouthSlot(pack, slot) {
  if (!pack || slot === 'close') return 'close';
  if (slot === 'open' && pack.mouth_open) return 'open';
  if (slot === 'mid' && pack.mouth_mid) return 'mid';
  if (slot === 'small' && pack.mouth_small) return 'small';
  if (pack.mouth_open) return 'open';
  if (pack.mouth_mid) return 'mid';
  if (pack.mouth_small) return 'small';
  return 'close';
}

function resolvePartsEyeSlot(pack, eyeSlot) {
  if (!pack || eyeSlot === 'open') return 'open';
  if (eyeSlot === 'close') {
    if (pack.eye_close) return 'close';
    if (pack.eye_half) return 'half';
    return 'open';
  }
  if (eyeSlot === 'half') {
    if (pack.eye_half) return 'half';
    if (pack.eye_close) return 'close';
    return 'open';
  }
  return 'open';
}

function resolvePartsMouthStepMode(pack) {
  if (!pack) return '2step';
  if (pack.mouth_small && pack.mouth_mid && pack.mouth_open) return '4step';
  if (pack.mouth_mid && pack.mouth_open) return '3step';
  return '2step';
}

function computePartsBlinkEyeSlot(pack, now) {
  if (!hasEyePartsForPack(pack)) {
    stepPendingEmotionSwap(now);
    return 'open';
  }
  // ハイブリッド遷移（Blink-Masked Transition）中は一瞬のまばたきで表情切替を隠す
  const swapBlink = stepPendingEmotionSwap(now);
  if (swapBlink) {
    // すでに suppress_blink のカスタム閉じ目／感情ベースへ切替完了した直後は通常 eye_close/eye_half を重ねない
    if (pendingEmotionSwap && pendingEmotionSwap.committed) {
      const curCat = displayedEmotionCategory || activeEmotionCategory;
      const curProf = getEmotionProfile(curCat);
      const curSlot = displayedEmotionSlot || activeEmotionSlot;
      const hasCustomClosedAfterSwap =
        curProf &&
        curProf.eyeBlinkPolicy === 'suppress_blink' &&
        Boolean(
          (curSlot && curSlot.eyeKey && isDrawableLipsyncImage(lipsyncDecodedImages[curSlot.eyeKey])) ||
          (curSlot && curSlot.baseKey && isDrawableLipsyncImage(lipsyncDecodedImages[curSlot.baseKey]))
        );
      if (hasCustomClosedAfterSwap) {
        return 'open';
      }
    }
    return resolvePartsEyeSlot(pack, swapBlink);
  }

  const intensity = resolveEmotionExpressionIntensity();
  const dispCat = displayedEmotionCategory || activeEmotionCategory;
  const prof = getEmotionProfile(dispCat);
  const sinceEmo = activeEmotionEnteredAt > 0 ? now - activeEmotionEnteredAt : 99999;

  if (intensity > 0 && (activeEmotionSpeaking || emotionPreviewActive)) {
    // 案 4 eyeBlinkPolicy: happy（笑顔閉じ目など既に閉じた感情ベース/目パーツがある場合）は通常まばたきを抑止
    const dispSlot = displayedEmotionSlot || activeEmotionSlot;
    const hasCustomClosedEye =
      prof &&
      prof.eyeBlinkPolicy === 'suppress_blink' &&
      Boolean(
        (dispSlot && dispSlot.eyeKey && lipsyncDecodedImages[dispSlot.eyeKey]) ||
        (dispSlot && dispSlot.baseKey && lipsyncDecodedImages[dispSlot.baseKey])
      );
    if (hasCustomClosedEye) {
      return 'open';
    }
    // パーツ未配置時の happy 冒頭の短い笑顔 eye_close アクセント（40〜240ms）
    if (dispCat === 'happy' && sinceEmo >= 40 && sinceEmo <= 240) {
      return resolvePartsEyeSlot(pack, 'close');
    }
    // surprised 冒頭 1.0 秒は見開き維持（まばたき抑制）
    if (dispCat === 'surprised' && sinceEmo < 1000) {
      return 'open';
    }
  }

  if (lipsyncBlinkStartAt <= 0 && now >= lipsyncNextBlinkAt) {
    lipsyncBlinkStartAt = now;
    const range = (intensity > 0 && prof && prof.blinkIntervalMs) ? prof.blinkIntervalMs : [2200, 4200];
    lipsyncNextBlinkAt = now + range[0] + Math.random() * Math.max(500, range[1] - range[0]);
  }
  if (lipsyncBlinkStartAt > 0) {
    const dt = now - lipsyncBlinkStartAt;
    if (dt < 45) return resolvePartsEyeSlot(pack, 'half');
    if (dt < 135) return resolvePartsEyeSlot(pack, 'close');
    if (dt < 185) return resolvePartsEyeSlot(pack, 'half');
    lipsyncBlinkStartAt = 0;
  }

  // 感情専用ベース絵／感情目パーツが配置されている場合は、通常 eye_half の常時上書きを行わない (Issue #131)
  const dispSlotForHalf = displayedEmotionSlot || activeEmotionSlot;
  const hasCustomFaceForHalf = Boolean(
    dispSlotForHalf && (
      (dispSlotForHalf.baseKey && isDrawableLipsyncImage(lipsyncDecodedImages[dispSlotForHalf.baseKey])) ||
      (dispSlotForHalf.eyeKey && isDrawableLipsyncImage(lipsyncDecodedImages[dispSlotForHalf.eyeKey]))
    )
  );
  if (!hasCustomFaceForHalf && intensity > 0 && (activeEmotionSpeaking || emotionPreviewActive) && prof && prof.eyeHalfBias > 0) {
    const wave = 0.5 + 0.5 * Math.sin(now * 0.0014);
    if (wave < prof.eyeHalfBias) {
      return resolvePartsEyeSlot(pack, 'half');
    }
  }
  return 'open';
}

function renderLipsyncCanvasWithEmotion(mouthSlot, eyeSlot, nowMs = 0, speakingNorm = 0) {
  if (!avatarLipsyncCanvas) return;
  const ctx = avatarLipsyncCanvas.getContext ? avatarLipsyncCanvas.getContext('2d') : null;
  if (!ctx) return;

  const cw = avatarLipsyncCanvas.width || 512;
  const ch = avatarLipsyncCanvas.height || 512;
  const now = nowMs > 0 ? nowMs : (typeof performance !== 'undefined' ? performance.now() : Date.now());
  const dt = emotionLastFrameAt > 0 ? Math.min(0.05, Math.max(0.001, (now - emotionLastFrameAt) / 1000)) : 0.016;
  emotionLastFrameAt = now;
  const tSec = now / 1000;

  stepPendingEmotionSwap(now);

  const intensity = resolveEmotionExpressionIntensity();
  const targetProf = getEmotionProfile(activeEmotionCategory);
  const dispCat = displayedEmotionCategory || activeEmotionCategory;
  const dispProf = getEmotionProfile(dispCat);
  const dispSlot = dispCat === 'neutral' ? null : (displayedEmotionSlot || buildFallbackEmotionSlot(dispCat));

  // 0.25s 線形補間（mouthGain / 枠色 RGB / フェードイン）
  const gainAlpha = Math.min(1, dt / EMOTION_MOUTH_GAIN_LERP_SEC);
  const targetGain = 1.0 + (targetProf.mouthGain - 1.0) * intensity;
  activeEmotionMouthGain += (targetGain - activeEmotionMouthGain) * gainAlpha;

  const colorAlpha = Math.min(1, dt / EMOTION_COLOR_LERP_SEC);
  for (let i = 0; i < 3; i++) {
    activeEmotionCurRgb[i] += (targetProf.rgb[i] - activeEmotionCurRgb[i]) * colorAlpha;
  }

  if (activeEmotionSpeaking) {
    activeEmotionFade = Math.min(1, activeEmotionFade + dt / EMOTION_FADE_IN_SEC);
  }
  activeEmotionPulse = Math.max(0, activeEmotionPulse - dt * 2.1);

  const effIntensity = intensity * activeEmotionFade;

  if (typeof ctx.clearRect === 'function') {
    ctx.clearRect(0, 0, cw, ch);
  }

  if (lipsyncPack) {
    ctx.save();
    if (effIntensity > 0.01 && !isReducedMotionPreferred()) {
      // 案 1 下地: 首元ピボット（下部中央）での微細な呼吸・うなずき・首かしげ（ステッカー揺れ防止）
      const breath = Math.sin(tSec * 1.65);
      const sway = Math.sin(tSec * 1.15);
      const nod = speakingNorm * (ch * 0.01);
      const rotDeg = (dispProf.tiltDeg + sway * 0.9) * effIntensity;
      const ty = (dispProf.yOffsetPx * (ch / 280) + breath * (ch * 0.004) + nod) * effIntensity;
      const sy = 1.0 + breath * 0.007 * effIntensity;
      const zoom =
        1.0 +
        0.05 * effIntensity +
        (dispCat === 'surprised' ? activeEmotionPulse * 0.03 * effIntensity : 0) +
        (dispCat === 'serious' ? 0.02 * effIntensity : 0);
      const px = cw * 0.5;
      const py = ch * 0.86;
      ctx.translate(px, py + ty);
      ctx.rotate((rotDeg * Math.PI) / 180);
      ctx.scale(zoom, sy * zoom);
      ctx.translate(-px, -py);
    }

    let drewBaseFace = false;
    if (lipsyncPack.ready_mode === 'parts') {
      // Layer 0: ベース絵（二段フォールバック：emotion_<cat>_base.png → close.png → 描画不可時はパーツ単体浮き防止のため動画へ委譲）
      const rawCustomBaseImg =
        effIntensity > 0.01 && dispSlot && dispSlot.baseKey
          ? lipsyncDecodedImages[dispSlot.baseKey] || null
          : null;
      const customBaseImg = isDrawableLipsyncImage(rawCustomBaseImg) ? rawCustomBaseImg : null;
      const fallbackCloseImg = isDrawableLipsyncImage(lipsyncDecodedImages.close)
        ? lipsyncDecodedImages.close
        : null;
      const baseImg = customBaseImg || fallbackCloseImg;
      if (baseImg) {
        drewBaseFace = true;
        drawFittedSquareImage(ctx, baseImg, cw, ch);

        // Layer 1: 頬赤み（emotion_<cat>_blush → emotion_blush → プロシージャル頬赤み）
        drawOption4CheekBlush(ctx, cw, ch, dispProf, dispSlot, effIntensity);

        // Layer 2: 独立眉パーツ（まばたきと独立して常に感情眉を維持）
        const rawCustomBrowImg =
          effIntensity > 0.01 && dispSlot && dispSlot.browKey
            ? lipsyncDecodedImages[dispSlot.browKey] || null
            : null;
        const customBrowImg = isDrawableLipsyncImage(rawCustomBrowImg) ? rawCustomBrowImg : null;
        if (customBrowImg) {
          drawFittedSquareImage(ctx, customBrowImg, cw, ch);
        }

        // Layer 3: 目パーツ（eyeBlinkPolicy に従い瞬きと調停。swap 完了直後から suppress_blink を即時適用）
        const rawCustomEyeImg =
          effIntensity > 0.01 && dispSlot && dispSlot.eyeKey
            ? lipsyncDecodedImages[dispSlot.eyeKey] || null
            : null;
        const customEyeImg = isDrawableLipsyncImage(rawCustomEyeImg) ? rawCustomEyeImg : null;
        const suppressNormalBlink =
          (!pendingEmotionSwap || Boolean(pendingEmotionSwap.committed)) &&
          dispProf.eyeBlinkPolicy === 'suppress_blink' &&
          Boolean(customEyeImg || customBaseImg);

        if (!suppressNormalBlink && eyeSlot === 'close' && isDrawableLipsyncImage(lipsyncDecodedImages.eye_close)) {
          drawFittedSquareImage(ctx, lipsyncDecodedImages.eye_close, cw, ch);
        } else if (!suppressNormalBlink && eyeSlot === 'half' && isDrawableLipsyncImage(lipsyncDecodedImages.eye_half)) {
          drawFittedSquareImage(ctx, lipsyncDecodedImages.eye_half, cw, ch);
        } else if (customEyeImg) {
          drawFittedSquareImage(ctx, customEyeImg, cw, ch);
        }

        // Layer 4: 口パーツ（リップシンク独立・無音時はベース絵または mouth_close の口角基準）
        const rawCustomMouthCloseImg =
          effIntensity > 0.01 && dispSlot && dispSlot.mouthCloseKey
            ? lipsyncDecodedImages[dispSlot.mouthCloseKey] || null
            : null;
        const customMouthCloseImg = isDrawableLipsyncImage(rawCustomMouthCloseImg) ? rawCustomMouthCloseImg : null;
        const rawCustomMouthImg =
          effIntensity > 0.01 && (mouthSlot === 'open' || mouthSlot === 'mid') && dispSlot && dispSlot.mouthKey
            ? lipsyncDecodedImages[dispSlot.mouthKey] || null
            : null;
        const customMouthImg = isDrawableLipsyncImage(rawCustomMouthImg) ? rawCustomMouthImg : null;
        if (mouthSlot === 'close') {
          if (customMouthCloseImg) {
            drawFittedSquareImage(ctx, customMouthCloseImg, cw, ch);
          }
        } else if (customMouthImg) {
          drawFittedSquareImage(ctx, customMouthImg, cw, ch);
        } else if (mouthSlot === 'open' && isDrawableLipsyncImage(lipsyncDecodedImages.mouth_open)) {
          drawFittedSquareImage(ctx, lipsyncDecodedImages.mouth_open, cw, ch);
        } else if (mouthSlot === 'mid' && isDrawableLipsyncImage(lipsyncDecodedImages.mouth_mid)) {
          drawFittedSquareImage(ctx, lipsyncDecodedImages.mouth_mid, cw, ch);
        } else if (mouthSlot === 'small' && isDrawableLipsyncImage(lipsyncDecodedImages.mouth_small)) {
          drawFittedSquareImage(ctx, lipsyncDecodedImages.mouth_small, cw, ch);
        }
      }
    } else {
      const candidateImg = lipsyncDecodedImages[mouthSlot] || lipsyncDecodedImages.close;
      const img = isDrawableLipsyncImage(candidateImg) ? candidateImg : null;
      if (img) {
        drewBaseFace = true;
        drawFittedSquareImage(ctx, img, cw, ch);
        drawOption4CheekBlush(ctx, cw, ch, dispProf, dispSlot, effIntensity);
      }
    }
    ctx.restore();
    if (!drewBaseFace && effIntensity > 0.01) {
      // ベース絵が描画不可の場合は目・口パーツを浮かせず、動画環境と同じ頬赤みフォールバックへ委譲
      drawOption4CheekBlush(ctx, cw, ch, dispProf, dispSlot, effIntensity);
    }
  } else if (effIntensity > 0.01) {
    // リップシンク PNG 未設定環境（MP4 動画のみ等）でも透過キャンバス上へ頬赤みを描画
    drawOption4CheekBlush(ctx, cw, ch, dispProf, dispSlot, effIntensity);
  }

  // Layer 5: 案 4 同梱ベクター感情符（または emotion_mark_<id>.png 上書き）
  drawOption4EmotionMark(ctx, cw, ch, dispProf, dispSlot, tSec, effIntensity);

  // Layer 6: 案 3 感情演出オーバーレイ＋外枠リム（状態優先順位ガード付き）
  drawOption3EmotionOverlay(ctx, cw, ch, tSec, effIntensity);
  applyAvatarEmotionRim(effIntensity, activeEmotionCurRgb);
}

function setLipsyncState(mouthSlot, eyeSlot = 'open', forceRedraw = false, nowMs = 0, speakingNorm = 0) {
  if (!avatarLipsyncCanvas || !lipsyncPack) return;
  if (lipsyncPack.ready_mode === 'parts') {
    const resolvedMouth = resolvePartsMouthSlot(lipsyncPack, mouthSlot || 'close');
    const resolvedEye = resolvePartsEyeSlot(lipsyncPack, eyeSlot || 'open');
    if (!forceRedraw && lipsyncCurrentSlot === resolvedMouth && lipsyncCurrentEyeSlot === resolvedEye) return;
    lipsyncCurrentSlot = resolvedMouth;
    lipsyncCurrentEyeSlot = resolvedEye;
    avatarLipsyncCanvas.dataset.lipsyncSlot = resolvedMouth;
    avatarLipsyncCanvas.dataset.lipsyncEye = resolvedEye;

    if (lipsyncDecodedImages.close) {
      try {
        renderLipsyncCanvasWithEmotion(resolvedMouth, resolvedEye, nowMs, speakingNorm);
      } catch (_) {}
    }
    return;
  }

  const resolved = lipsyncPack[mouthSlot] ? mouthSlot : 'close';
  if (!forceRedraw && lipsyncCurrentSlot === resolved) return;
  lipsyncCurrentSlot = resolved;
  lipsyncCurrentEyeSlot = resolved === 'blink' ? 'close' : 'open';
  avatarLipsyncCanvas.dataset.lipsyncSlot = resolved;
  avatarLipsyncCanvas.dataset.lipsyncEye = '';

  if (lipsyncDecodedImages[resolved] || lipsyncDecodedImages.close) {
    try {
      renderLipsyncCanvasWithEmotion(resolved, lipsyncCurrentEyeSlot, nowMs, speakingNorm);
    } catch (_) {}
  }
}

function setLipsyncSlot(slot) {
  setLipsyncState(slot, 'open');
}

function computeLipsyncSlot(smoothedLevel, delta, readyMode, currentSlot) {
  const score = Math.max(0, smoothedLevel) + Math.max(0, delta) * 0.35;
  if (readyMode === '4step') {
    const cur = currentSlot === 'blink' ? 'close' : (currentSlot || 'close');
    if (cur === 'open') {
      if (score >= 0.54) return 'open';
      if (score >= 0.28) return 'mid';
      if (score >= 0.11) return 'small';
      return 'close';
    }
    if (cur === 'mid') {
      if (score >= 0.66) return 'open';
      if (score >= 0.28) return 'mid';
      if (score >= 0.11) return 'small';
      return 'close';
    }
    if (cur === 'small') {
      if (score >= 0.66) return 'open';
      if (score >= 0.38) return 'mid';
      if (score >= 0.11) return 'small';
      return 'close';
    }
    // close
    if (score >= 0.66) return 'open';
    if (score >= 0.38) return 'mid';
    if (score >= 0.16) return 'small';
    return 'close';
  }
  if (readyMode === '3step') {
    const cur = currentSlot === 'blink' ? 'close' : (currentSlot || 'close');
    if (cur === 'open') {
      if (score >= 0.52) return 'open';
      if (score >= 0.15) return 'mid';
      return 'close';
    }
    if (cur === 'mid') {
      if (score >= 0.62) return 'open';
      if (score >= 0.15) return 'mid';
      return 'close';
    }
    if (score >= 0.62) return 'open';
    if (score >= 0.22) return 'mid';
    return 'close';
  }
  // 2step ヒステリシス
  const isOpen = currentSlot === 'open';
  if (isOpen) return score >= 0.16 ? 'open' : 'close';
  return score >= 0.24 ? 'open' : 'close';
}

function detachLipsyncAudioAnalysis() {
  if (lipsyncRafId !== null) {
    if (typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(lipsyncRafId);
    }
    lipsyncRafId = null;
  }
  if (lipsyncActiveSource) {
    try { lipsyncActiveSource.disconnect(); } catch (_) {}
    lipsyncActiveSource = null;
  }
  if (lipsyncActiveAnalyser) {
    try { lipsyncActiveAnalyser.disconnect(); } catch (_) {}
    lipsyncActiveAnalyser = null;
  }
  if (lipsyncActiveGain) {
    try { lipsyncActiveGain.disconnect(); } catch (_) {}
    lipsyncActiveGain = null;
  }
  if (isLipsyncAvailable()) {
    setLipsyncState('close', 'open');
  }
}

function deactivateLipsyncLayer(immediate = false) {
  detachLipsyncAudioAnalysis();
  const willFadeEmotion =
    !immediate &&
    activeEmotionFade > 0.01 &&
    resolveEmotionExpressionIntensity() > 0 &&
    typeof requestAnimationFrame === 'function';
  beginEmotionFadeOut(immediate);
  if (lipsyncDeactivateTimer) {
    clearTimeout(lipsyncDeactivateTimer);
    lipsyncDeactivateTimer = null;
  }
  if (immediate) {
    hideLipsyncCanvasIfIdle();
  } else if (!willFadeEmotion) {
    lipsyncDeactivateTimer = setTimeout(() => {
      lipsyncDeactivateTimer = null;
      hideLipsyncCanvasIfIdle();
    }, 280);
  }
}

function startLipsyncAnalyserLoop(analyser, isStillActiveFn) {
  const timeData = new Uint8Array(analyser.fftSize);
  const tick = () => {
    if (!isStillActiveFn() || !lipsyncActiveAnalyser) {
      lipsyncRafId = null;
      return;
    }
    lipsyncActiveAnalyser.getByteTimeDomainData(timeData);
    let sumSq = 0;
    for (let i = 0; i < timeData.length; i++) {
      const sample = (timeData[i] - 128) / 128;
      sumSq += sample * sample;
    }
    const rms = Math.sqrt(sumSq / timeData.length);
    // AGC（自動ゲイン正規化）: 声量の違いを自動追従
    lipsyncAgcPeak = Math.max(rms, lipsyncAgcPeak * 0.992, 0.04);
    const normLevel = Math.min(1, rms / lipsyncAgcPeak);
    // EMA スムージング（開きは速く、閉じは滑らかに）
    const alpha = normLevel > lipsyncSmoothedNorm ? 0.55 : 0.35;
    lipsyncSmoothedNorm = lipsyncSmoothedNorm * (1 - alpha) + normLevel * alpha;
    const delta = Math.max(0, normLevel - lipsyncPrevNorm);
    lipsyncPrevNorm = normLevel;

    const t = performance.now();
    const gainedNorm = Math.min(1, lipsyncSmoothedNorm * activeEmotionMouthGain);
    const gainedDelta = delta * activeEmotionMouthGain;
    const emotionAnimActive = resolveEmotionExpressionIntensity() > 0 && activeEmotionFade > 0.01;

    if (lipsyncPack.ready_mode === 'parts') {
      const hasMouth = hasMouthPartsForPack(lipsyncPack);
      const candidateMouth = hasMouth
        ? resolvePartsMouthSlot(
            lipsyncPack,
            computeLipsyncSlot(
              gainedNorm,
              gainedDelta,
              resolvePartsMouthStepMode(lipsyncPack),
              lipsyncCurrentSlot
            )
          )
        : 'close';
      const nextEye = computePartsBlinkEyeSlot(lipsyncPack, t);
      const mouthChanged = candidateMouth !== lipsyncCurrentSlot && t - lipsyncLastSwitchAt >= 100;
      const eyeChanged = nextEye !== lipsyncCurrentEyeSlot;
      if (mouthChanged || eyeChanged || emotionAnimActive) {
        const finalMouth = mouthChanged ? candidateMouth : (lipsyncCurrentSlot || 'close');
        setLipsyncState(finalMouth, nextEye, emotionAnimActive, t, lipsyncSmoothedNorm);
        if (mouthChanged) lipsyncLastSwitchAt = t;
      }
    } else {
      let targetSlot = computeLipsyncSlot(
        gainedNorm,
        gainedDelta,
        lipsyncPack.ready_mode,
        lipsyncCurrentSlot
      );

      // blink.png がある場合、口閉じタイミングで自然なまばたきを挿入
      if (lipsyncPack.blink) {
        if (t >= lipsyncNextBlinkAt && targetSlot === 'close') {
          lipsyncBlinkUntil = t + 125;
          lipsyncNextBlinkAt = t + 3200 + Math.random() * 2400;
        }
        if (t < lipsyncBlinkUntil && targetSlot === 'close') {
          targetSlot = 'blink';
        }
      }

      if ((targetSlot !== lipsyncCurrentSlot && (t - lipsyncLastSwitchAt >= 100 || targetSlot === 'blink')) || emotionAnimActive) {
        const finalSlot =
          targetSlot !== lipsyncCurrentSlot && (t - lipsyncLastSwitchAt >= 100 || targetSlot === 'blink')
            ? targetSlot
            : (lipsyncCurrentSlot || 'close');
        setLipsyncState(finalSlot, finalSlot === 'blink' ? 'close' : 'open', emotionAnimActive, t, lipsyncSmoothedNorm);
        if (finalSlot === targetSlot && targetSlot !== lipsyncCurrentSlot) lipsyncLastSwitchAt = t;
      }
    }

    if (typeof requestAnimationFrame === 'function') {
      lipsyncRafId = requestAnimationFrame(tick);
    }
  };

  if (typeof requestAnimationFrame === 'function') {
    lipsyncRafId = requestAnimationFrame(tick);
  }
}

function createStreamAudioOutput(ctx, volumeRatio, isStillActiveFn) {
  const inputGain = ctx.createGain();
  inputGain.gain.value = 1.0;
  const masterGain = ctx.createGain();
  masterGain.gain.value = volumeRatio;

  let usingLipsync = false;
  if (isLipsyncAvailable() && avatarLipsyncCanvas) {
    if (lipsyncDeactivateTimer) {
      clearTimeout(lipsyncDeactivateTimer);
      lipsyncDeactivateTimer = null;
    }
    detachLipsyncAudioAnalysis();
    setLipsyncState('close', 'open');
    avatarLipsyncCanvas.classList.add('is-active');

    const now = performance.now();
    lipsyncAgcPeak = 0.08;
    lipsyncPrevNorm = 0;
    lipsyncSmoothedNorm = 0;
    lipsyncLastSwitchAt = now;
    lipsyncBlinkUntil = 0;
    lipsyncBlinkStartAt = 0;
    if (lipsyncNextBlinkAt <= 0 || lipsyncNextBlinkAt < now - 500) {
      lipsyncNextBlinkAt = now + 1200 + Math.random() * 1200;
    }

    if (typeof ctx.createAnalyser === 'function') {
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 512;
      analyser.smoothingTimeConstant = 0.45;
      inputGain.connect(analyser);
      analyser.connect(masterGain);
      masterGain.connect(ctx.destination);
      lipsyncActiveSource = inputGain;
      lipsyncActiveAnalyser = analyser;
      lipsyncActiveGain = masterGain;
      usingLipsync = true;
      startLipsyncAnalyserLoop(analyser, isStillActiveFn);
    } else {
      inputGain.connect(masterGain);
      masterGain.connect(ctx.destination);
      const fallbackMouth =
        lipsyncPack.ready_mode === 'parts' && !hasMouthPartsForPack(lipsyncPack) ? 'close' : 'open';
      setLipsyncState(fallbackMouth, 'open');
    }
  } else {
    inputGain.connect(masterGain);
    masterGain.connect(ctx.destination);
  }

  return {
    input: inputGain,
    disconnect() {
      if (usingLipsync) {
        detachLipsyncAudioAnalysis();
      } else {
        try { inputGain.disconnect(); } catch (_) {}
        try { masterGain.disconnect(); } catch (_) {}
      }
    },
  };
}

function attachLipsyncToAudio(audio, volumeRatio) {
  if (!isLipsyncAvailable() || !avatarLipsyncCanvas) {
    audio.volume = volumeRatio;
    return;
  }

  if (lipsyncDeactivateTimer) {
    clearTimeout(lipsyncDeactivateTimer);
    lipsyncDeactivateTimer = null;
  }
  detachLipsyncAudioAnalysis();

  setLipsyncState('close', 'open');
  avatarLipsyncCanvas.classList.add('is-active');

  const now = performance.now();
  lipsyncAgcPeak = 0.08;
  lipsyncPrevNorm = 0;
  lipsyncSmoothedNorm = 0;
  lipsyncLastSwitchAt = now;
  lipsyncBlinkUntil = 0;
  lipsyncBlinkStartAt = 0;
  // 短文チャンク連続時はまばたきタイマーを引き継ぎ、発話全体終了時のみリセット
  if (lipsyncNextBlinkAt <= 0 || lipsyncNextBlinkAt < now - 500) {
    lipsyncNextBlinkAt = now + 1200 + Math.random() * 1200;
  }

  let connectedWebAudio = false;
  try {
    const ctx = getAudioContext();
    if (ctx && typeof ctx.createMediaElementSource === 'function' && typeof ctx.createAnalyser === 'function') {
      const source = ctx.createMediaElementSource(audio);
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 512;
      analyser.smoothingTimeConstant = 0.45;

      const gain = ctx.createGain();
      gain.gain.value = volumeRatio;

      source.connect(analyser);
      analyser.connect(gain);
      gain.connect(ctx.destination);

      // Web Audio GainNode で音量を制御するため Audio 本体は 1.0 に維持
      audio.volume = 1.0;

      lipsyncActiveSource = source;
      lipsyncActiveAnalyser = analyser;
      lipsyncActiveGain = gain;
      connectedWebAudio = true;

      startLipsyncAnalyserLoop(analyser, () => currentTtsAudio === audio);
    }
  } catch (err) {
    console.warn('[Lipsync] Web Audio analyser fallback:', err);
  }

  if (!connectedWebAudio) {
    audio.volume = volumeRatio;
    const fallbackMouth =
      lipsyncPack.ready_mode === 'parts' && !hasMouthPartsForPack(lipsyncPack) ? 'close' : 'open';
    setLipsyncState(fallbackMouth, 'open');
  }
}

function isTtsBusy() {
  return Boolean(
    ttsDebounceTimer || isTtsPipelineActive || isTtsSynthesizing || currentTtsAudio || activeTtsStreamPlayer
  );
}

function setMascotTtsStatus(state, label = '', title = '') {
  // 会話モード専用読み上げキューへの進捗通知（単体設定 OFF でも override_enabled 再生時に確実に通知）
  if (activeConversationSpeech && state === 'playing') {
    const stage = activeConversationSpeech.sentFirstAudio ? 'playback_progress' : 'first_audio';
    activeConversationSpeech.sentFirstAudio = true;
    Promise.resolve(
      invoke('report_conversation_speech_progress', {
        speechId: activeConversationSpeech.speechId,
        stage,
      })
    ).catch(() => {});
  }
  if (!mascotTtsStatusEl) return;
  const ttsEnabled = Boolean(pluginSettings && pluginSettings.tts && pluginSettings.tts.enabled === true);
  mascotTtsStatusEl.classList.remove('is-preparing', 'is-playing', 'is-skipped', 'is-error');

  if (!ttsEnabled || !state || state === 'idle') {
    mascotTtsStatusEl.classList.add('hidden');
    mascotTtsStatusEl.dataset.ttsState = 'idle';
    if (mascotTtsLabelEl) mascotTtsLabelEl.textContent = '';
    mascotTtsStatusEl.title = '音声読み上げ状態';
    return;
  }

  mascotTtsStatusEl.classList.remove('hidden');
  mascotTtsStatusEl.classList.add(`is-${state}`);
  mascotTtsStatusEl.dataset.ttsState = state;
  if (mascotTtsLabelEl) mascotTtsLabelEl.textContent = label;
  mascotTtsStatusEl.title = title || label;
}

function resolveTtsEngine(ttsCfg) {
  if (ttsCfg && ttsCfg.engine === 'speech_cpp') return 'speech_cpp';
  return 'external_bridge';
}

function classifyTtsError(err) {
  const msg = String(err?.message || err || '');
  if (/IPC\s*プロトコル|protocol_mismatch/i.test(msg)) {
    return {
      label: '要再起動',
      title: msg,
    };
  }
  if (/Vulkan|speech\.cpp|未導入|セットアップ|連続起動失敗/i.test(msg)) {
    return {
      label: '音声未準備',
      title: msg,
    };
  }
  if (/timed?\s*out|timeout|status\s*28|exit\s*code:\s*28|\(28\)/i.test(msg)) {
    return {
      label: 'TTSタイムアウト',
      title: 'TTS サーバーの応答がタイムアウトしました（無音で継続）',
    };
  }
  return {
    label: 'TTS未接続',
    title: 'TTS サーバーへ接続できませんでした（無音で継続）',
  };
}

function scheduleDeferredAutoHideIfNeeded() {
  if (!deferredAutoHidePending || isTtsBusy()) return;
  deferredAutoHidePending = false;
  if (!mascotBubble || mascotBubble.classList.contains('hidden')) return;
  if (autoHideTimer) {
    clearTimeout(autoHideTimer);
  }
  autoHideTimer = setTimeout(() => {
    autoHideTimer = null;
    if (isTtsBusy()) {
      deferredAutoHidePending = true;
      return;
    }
    hideMascotBubble();
  }, 1500);
}

function cancelPendingTtsDebounce() {
  if (ttsDebounceTimer) {
    clearTimeout(ttsDebounceTimer);
    ttsDebounceTimer = null;
  }
}

function clearTtsLeaseHeartbeat() {
  if (ttsLeaseRenewTimer) {
    clearInterval(ttsLeaseRenewTimer);
    ttsLeaseRenewTimer = null;
  }
  if (ttsLeaseWatchBackoffTimer) {
    clearTimeout(ttsLeaseWatchBackoffTimer);
    ttsLeaseWatchBackoffTimer = null;
  }
  if (ttsLeaseWatchBackoffResolve) {
    const resolveBackoff = ttsLeaseWatchBackoffResolve;
    ttsLeaseWatchBackoffResolve = null;
    resolveBackoff();
  }
}

function releaseActiveTtsLease() {
  clearTtsLeaseHeartbeat();
  if (!activeTtsLease) return;
  const toRelease = activeTtsLease;
  activeTtsLease = null;
  if (toRelease.leaseId && (toRelease.engine === 'speech_cpp' || toRelease.endpointUrl)) {
    const releaseArgs = {
      endpointUrl: toRelease.endpointUrl || '',
      leaseId: toRelease.leaseId,
    };
    if (toRelease.engine === 'speech_cpp') {
      releaseArgs.engine = 'speech_cpp';
    }
    Promise.resolve(invoke('release_tts_playback_turn', releaseArgs)).catch(() => {});
  }
}

function stopTtsPlayback() {
  const shouldCancelSpeechHost =
    (isTtsPipelineActive || isTtsSynthesizing) &&
    resolveTtsEngine(pluginSettings && pluginSettings.tts) === 'speech_cpp';
  cancelPendingTtsDebounce();
  isTtsPipelineActive = false;
  isTtsSynthesizing = false;
  deferredAutoHidePending = false;
  ttsRequestSeq++;
  releaseActiveTtsLease();
  if (shouldCancelSpeechHost) {
    Promise.resolve(invoke('cancel_speech_tts', {})).catch(() => {});
  }
  ttsPcmStreamHandlers.clear();
  if (activeTtsStreamPlayer) {
    const sp = activeTtsStreamPlayer;
    activeTtsStreamPlayer = null;
    try {
      sp.stop();
    } catch (_) {}
  }
  if (currentTtsAudio) {
    try {
      currentTtsAudio.pause();
      currentTtsAudio.src = '';
    } catch (_) {}
    currentTtsAudio = null;
  }
  if (currentTtsAudioCancel) {
    const cancelFn = currentTtsAudioCancel;
    currentTtsAudioCancel = null;
    try {
      cancelFn();
    } catch (_) {}
  }
  deactivateLipsyncLayer(true);
  setMascotTtsStatus('idle');
}

function splitLongSentenceByComma(sentence, maxChars = TTS_CHUNK_SOFT_MAX_CHARS) {
  if (sentence.length <= maxChars) return [sentence];
  const parts = sentence.match(/[^、,]+[、,]*/g) || [sentence];
  const merged = [];
  let buf = '';
  for (const part of parts) {
    if (!buf) {
      buf = part;
    } else if ((buf + part).length <= maxChars || buf.length < TTS_CHUNK_MIN_CHARS) {
      buf += part;
    } else {
      merged.push(buf.trim());
      buf = part;
    }
  }
  if (buf.trim()) merged.push(buf.trim());
  return merged.length > 0 ? merged : [sentence];
}

function splitTextIntoTtsChunks(text) {
  const cleaned = cleanMascotMessageText(text);
  if (!cleaned) return [];

  // 1. 改行ごとに段落分割し、各段落を句点・感嘆符・疑問符（直後の閉じ括弧含む）で文分割
  const rawSentences = [];
  const paragraphs = cleaned.split(/\r?\n+/).map((p) => p.trim()).filter(Boolean);
  for (const para of paragraphs) {
    const matches = para.match(/[^。！？!?]+(?:[。！？!?]+[」』）\)]*)?|[。！？!?]+[」』）\)]*/g);
    if (matches) {
      for (const m of matches) {
        const s = m.trim();
        if (s) rawSentences.push(s);
      }
    } else {
      rawSentences.push(para);
    }
  }

  // 2. 長い単文は読点で自然に分割（先頭チャンク候補のみ 24 文字目安で早めに切り、しゃべり出し遅延を短縮）
  const splitParts = [];
  let leadingChars = 0;
  for (let idx = 0; idx < rawSentences.length; idx++) {
    const s = rawSentences[idx];
    const isLeadingCandidate = idx === 0 || leadingChars < TTS_CHUNK_MIN_CHARS;
    const softLimit = isLeadingCandidate ? TTS_FIRST_CHUNK_SOFT_MAX_CHARS : TTS_CHUNK_SOFT_MAX_CHARS;
    for (const piece of splitLongSentenceByComma(s, softLimit)) {
      if (piece) {
        splitParts.push(piece);
        leadingChars += piece.length;
      }
    }
  }

  // 3. 極端に短い断片（10文字未満）はハルシネーション防止のため隣接チャンクと結合
  //    ただし先頭チャンクは肥大化防止のため結合上限を 30 文字（24+6）に抑える
  const chunks = [];
  for (let i = 0; i < splitParts.length; i++) {
    let cur = splitParts[i];
    const mergeLimit =
      chunks.length === 0 ? TTS_FIRST_CHUNK_SOFT_MAX_CHARS + 6 : TTS_CHUNK_SOFT_MAX_CHARS + 15;
    while (cur.length < TTS_CHUNK_MIN_CHARS && i + 1 < splitParts.length) {
      const next = splitParts[i + 1];
      if ((cur + next).length <= mergeLimit) {
        cur += next;
        i++;
      } else {
        break;
      }
    }
    if (cur.length < TTS_CHUNK_MIN_CHARS && chunks.length > 0) {
      chunks[chunks.length - 1] += cur;
    } else {
      chunks.push(cur);
    }
  }

  return chunks;
}

function sanitizeTextForTts(text) {
  const cleaned = cleanMascotMessageText(text);
  if (!cleaned) return '';

  return cleaned
    // フェンスコードブロック（```...```）を除外
    .replace(/```[\s\S]*?```/g, '\n')
    // Markdown リンク [ラベル](URL) はラベルだけ残す
    .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '$1')
    // 生の URL を除外
    .replace(/https?:\/\/\S+/g, '')
    // インラインコードのバッククォートを除去
    .replace(/`([^`]+)`/g, '$1')
    // 太字・斜体・打ち消し記号を除去
    .replace(/(\*\*|__|~~)/g, '')
    // 行頭の見出し・引用・箇条書き記号を除去
    .replace(/^[ \t]*(?:#{1,6}\s+|>\s*|[-*+]\s+)/gm, '')
    // 連続する空白・空行を整理
    .replace(/[ \t]{2,}/g, ' ')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

function shouldSpeakBubbleText(text, kind) {
  const ttsCfg = pluginSettings && pluginSettings.tts;
  if (!ttsCfg || ttsCfg.enabled !== true) return false;
  const engine = resolveTtsEngine(ttsCfg);
  const endpointUrl = typeof ttsCfg.endpoint_url === 'string' ? ttsCfg.endpoint_url.trim() : '';
  if (engine !== 'speech_cpp' && !endpointUrl) return false;

  const cleaned = cleanMascotMessageText(text);
  if (!cleaned) return false;
  if (kind === 'update') return false;

  // システムステータス系の吹き出しは除外
  if (cleaned.startsWith('送信エラー:') || cleaned.endsWith('」を送信中…')) {
    return false;
  }

  const sanitized = sanitizeTextForTts(cleaned);
  if (!sanitized) return false;
  if (sanitized.length > TTS_MAX_CHARS) return false;

  return true;
}

function mapBubbleKindToTtsPriority(kind) {
  if (kind === 'quote') return 'monologue';
  if (kind === 'notice' || kind === 'challenge') return 'notice';
  return 'reply';
}

function resolveTtsVoiceParams(ttsCfg) {
  const fallbackVoice =
    typeof activeProviderInfo?.default_tts_voice === 'string' && activeProviderInfo.default_tts_voice.trim() !== ''
      ? activeProviderInfo.default_tts_voice.trim()
      : null;
  const fallbackCaption =
    typeof activeProviderInfo?.default_tts_caption === 'string' && activeProviderInfo.default_tts_caption.trim() !== ''
      ? activeProviderInfo.default_tts_caption.trim()
      : null;
  const fallbackSpeaker =
    activeProviderInfo?.default_tts_speaker !== null &&
    activeProviderInfo?.default_tts_speaker !== undefined &&
    Number.isInteger(Number(activeProviderInfo.default_tts_speaker))
      ? Number(activeProviderInfo.default_tts_speaker)
      : null;

  const voice = typeof ttsCfg?.voice === 'string' && ttsCfg.voice.trim() !== ''
    ? ttsCfg.voice.trim()
    : fallbackVoice;
  const caption = typeof ttsCfg?.caption === 'string' && ttsCfg.caption.trim() !== ''
    ? ttsCfg.caption.trim()
    : fallbackCaption;
  const rawSp = ttsCfg?.speaker;
  const speaker =
    rawSp !== null && rawSp !== undefined && rawSp !== '' && Number.isInteger(Number(rawSp))
      ? Number(rawSp)
      : fallbackSpeaker;
  const coordinationEnabled = ttsCfg?.coordination_enabled !== false;
  return { voice, caption, speaker, coordinationEnabled };
}

function canUseSpeechPcmStreaming() {
  if (ttsPcmStreamingDisabledForSession) return false;
  const ctx = getAudioContext();
  if (
    !ctx ||
    typeof ctx.createBuffer !== 'function' ||
    typeof ctx.createBufferSource !== 'function' ||
    typeof ctx.createGain !== 'function'
  ) {
    return false;
  }
  return Boolean(
    window.__TAURI__ &&
      window.__TAURI__.event &&
      typeof window.__TAURI__.event.listen === 'function'
  );
}

function computeChunkTrailingPauseMs(chunkText, isLastChunk) {
  if (isLastChunk) return 0;
  const trimmed = String(chunkText || '').trim();
  if (!trimmed) return 0;
  // 閉じ括弧・引用符（」』）" 等）を透過して実質的な文末記号を判定
  const stripped = trimmed.replace(/[」』）】〉》〕〗〙〛"'”’\s]+$/g, '');
  if (!stripped) return 0;
  const lastChar = stripped[stripped.length - 1];
  if (lastChar === '。' || lastChar === '！' || lastChar === '？' || lastChar === '!' || lastChar === '?') {
    return TTS_SENTENCE_PAUSE_MS;
  }
  if (lastChar === '、' || lastChar === ',') {
    return TTS_COMMA_PAUSE_MS;
  }
  return 0;
}

function decodePcm16Base64ToFloat32(b64) {
  if (!b64 || typeof atob !== 'function') return new Float32Array(0);
  const bin = atob(b64);
  const byteLen = bin.length & ~1;
  if (byteLen === 0) return new Float32Array(0);
  const bytes = new Uint8Array(byteLen);
  for (let i = 0; i < byteLen; i++) {
    bytes[i] = bin.charCodeAt(i);
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, byteLen);
  const sampleCount = byteLen >> 1;
  const out = new Float32Array(sampleCount);
  for (let i = 0; i < sampleCount; i++) {
    out[i] = view.getInt16(i * 2, true) / 32768;
  }
  return out;
}

function recordPcmStreamingRtfx(audioDurationMs, elapsedMs) {
  if (!Number.isFinite(audioDurationMs) || !Number.isFinite(elapsedMs)) return;
  if (audioDurationMs < 300 || elapsedMs <= 0) return;
  const rtfx = audioDurationMs / elapsedMs;
  ttsPcmRecentRtfxSamples.push(rtfx);
  if (ttsPcmRecentRtfxSamples.length > TTS_PCM_RTFX_WINDOW_SIZE) {
    ttsPcmRecentRtfxSamples.shift();
  }
  if (ttsPcmRecentRtfxSamples.length >= TTS_PCM_RTFX_WINDOW_SIZE) {
    const avg =
      ttsPcmRecentRtfxSamples.reduce((acc, v) => acc + v, 0) / ttsPcmRecentRtfxSamples.length;
    if (avg < TTS_PCM_RTFX_FALLBACK_THRESHOLD) {
      ttsPcmStreamingDisabledForSession = true;
      console.warn(
        `[TTS] PCM streaming RTFx moving avg (${avg.toFixed(2)}) < ${TTS_PCM_RTFX_FALLBACK_THRESHOLD}; falling back to chunk WAV for this session.`
      );
    }
  }
}

function splitTextIntoTtsChunksWithEmotionCarry(text) {
  const cleaned = cleanMascotMessageText(text);
  if (!cleaned) return [];

  const paragraphs = cleaned.split(/\r?\n+/).map((p) => p.trim()).filter(Boolean);
  const allPieces = [];
  let leadingChars = 0;

  for (let pIdx = 0; pIdx < paragraphs.length; pIdx++) {
    const para = paragraphs[pIdx];
    const matches = para.match(/[^。！？!?]+(?:[。！？!?]+[」』）\)]*)?|[。！？!?]+[」』）\)]*/g);
    const sentences = matches
      ? matches.map((m) => m.trim()).filter(Boolean)
      : [para];

    for (let sIdx = 0; sIdx < sentences.length; sIdx++) {
      const s = sentences[sIdx];
      const isLeadingCandidate = allPieces.length === 0 || leadingChars < TTS_CHUNK_MIN_CHARS;
      const softLimit = isLeadingCandidate ? TTS_FIRST_CHUNK_SOFT_MAX_CHARS : TTS_CHUNK_SOFT_MAX_CHARS;
      for (const piece of splitLongSentenceByComma(s, softLimit)) {
        if (piece) {
          allPieces.push({ text: piece, paraIdx: pIdx });
          leadingChars += piece.length;
        }
      }
    }
  }

  // 極端に短い断片（10文字未満）はハルシネーション防止のため隣接結合
  // ただし感情タグを含む段落境界だけは跨いで結合しない（感情混在を防止しつつ、タグ無し短文の既存結合挙動を維持）
  const tagDetectRe = /\[\/?[a-zA-Z][a-zA-Z0-9_-]{0,31}\]/;
  const paraHasTag = new Set();
  for (const p of allPieces) {
    if (tagDetectRe.test(p.text)) paraHasTag.add(p.paraIdx);
  }
  const merged = [];
  for (let i = 0; i < allPieces.length; i++) {
    let curText = allPieces[i].text;
    const curPara = allPieces[i].paraIdx;
    const mergeLimit =
      merged.length === 0 ? TTS_FIRST_CHUNK_SOFT_MAX_CHARS + 6 : TTS_CHUNK_SOFT_MAX_CHARS + 15;
    while (curText.length < TTS_CHUNK_MIN_CHARS && i + 1 < allPieces.length) {
      const nextPara = allPieces[i + 1].paraIdx;
      if (nextPara !== curPara && (paraHasTag.has(curPara) || paraHasTag.has(nextPara))) {
        break;
      }
      const nextText = allPieces[i + 1].text;
      if ((curText + nextText).length <= mergeLimit) {
        curText += nextText;
        i++;
      } else {
        break;
      }
    }
    merged.push({ text: curText, paraIdx: curPara });
  }

  // 同段落内で明示感情タグを後続チャンクへ引き継ぎ（改行・閉じタグ・[neutral]・別明示タグで上書き/終了）
  const tagRegex = /\[(\/?)([a-zA-Z][a-zA-Z0-9_-]{0,31})\]/g;
  const resetTagNames = new Set(['neutral', 'calm', 'normal']);
  let lastParaIdx = -1;
  let carriedTag = null;

  return merged.map((item) => {
    if (item.paraIdx !== lastParaIdx) {
      lastParaIdx = item.paraIdx;
      carriedTag = null;
    }
    const matches = Array.from(item.text.matchAll(tagRegex));
    if (matches.length === 0) {
      if (carriedTag) {
        return `[${carriedTag}] ${item.text}`;
      }
      return item.text;
    }
    for (const m of matches) {
      const isClosing = m[1] === '/';
      const tagName = String(m[2] || '').trim();
      const lower = tagName.toLowerCase();
      if (isClosing || resetTagNames.has(lower)) {
        carriedTag = null;
      } else if (tagName) {
        carriedTag = tagName;
      }
    }
    return item.text;
  });
}

async function executeTtsSynthesis(cleaned, endpointUrl, timeoutSec, volumeRatio, mySeq, kind = 'message') {
  const chunks = splitTextIntoTtsChunksWithEmotionCarry(cleaned);
  if (chunks.length === 0) {
    if (mySeq === ttsRequestSeq) {
      setMascotTtsStatus('idle');
      scheduleDeferredAutoHideIfNeeded();
    }
    return;
  }

  const ttsCfg = (pluginSettings && pluginSettings.tts) || {};
  const engine = resolveTtsEngine(ttsCfg);
  const speechModel =
    typeof ttsCfg.speech_model === 'string' && ttsCfg.speech_model.trim() !== ''
      ? ttsCfg.speech_model.trim()
      : null;
  const speechDevice =
    typeof ttsCfg.speech_device === 'string' && ttsCfg.speech_device.trim() !== ''
      ? ttsCfg.speech_device.trim()
      : null;
  const { voice, caption, speaker, coordinationEnabled } = resolveTtsVoiceParams(ttsCfg);
  const priority = mapBubbleKindToTtsPriority(kind);
  const clientId = (activeProviderInfo && activeProviderInfo.key) || 'muse';

  isTtsPipelineActive = true;
  let playedAnyChunk = false;
  let lastErrorInfo = null;
  let acquiredTurnForPipeline = false;
  let pendingTurnPromise = null;

  const requestChunk = (chunkText) => {
    const parsedChunk = parseMascotEmotionTags(chunkText, {
      engine,
      defaultDeliveryTag: typeof ttsCfg.default_delivery_tag === 'string' ? ttsCfg.default_delivery_tag : '',
    });
    if (!parsedChunk.ttsText) {
      return Promise.resolve({ dataUrl: null, skipped: true, error: null, emotion: parsedChunk });
    }
    isTtsSynthesizing = true;
    const args = {
      text: parsedChunk.ttsText,
      endpointUrl,
      timeoutSec,
      priority,
      clientId,
      coordinationEnabled,
    };
    if (engine === 'speech_cpp') {
      args.engine = 'speech_cpp';
      if (speechModel !== null) args.speechModel = speechModel;
      if (speechDevice !== null) args.speechDevice = speechDevice;
    }
    if (voice !== null) args.voice = voice;
    if (caption !== null) args.caption = caption;
    if (speaker !== null) args.speaker = speaker;

    return Promise.resolve(invoke('synthesize_tts_audio', args))
      .then((dataUrl) => {
        if (mySeq === ttsRequestSeq) isTtsSynthesizing = false;
        // HTTP 204（monologue 鮮度切れ破棄 / 感情タグ単体スキップ）は空文字で無音スキップ
        if (dataUrl === '') {
          return { dataUrl: null, skipped: true, error: null, emotion: parsedChunk };
        }
        if (typeof dataUrl === 'string' && dataUrl.startsWith('data:audio/')) {
          return { dataUrl, skipped: false, error: null, emotion: parsedChunk };
        }
        return { dataUrl: null, skipped: false, error: new Error('Invalid TTS audio payload'), emotion: parsedChunk };
      })
      .catch((err) => {
        console.warn('[TTS] Chunk synthesis failed (fallback to silent):', err);
        if (mySeq === ttsRequestSeq) isTtsSynthesizing = false;
        return { dataUrl: null, skipped: false, error: err, emotion: parsedChunk };
      });
  };

  const ensurePlaybackTurn = () => {
    if (acquiredTurnForPipeline) return Promise.resolve(true);
    if (pendingTurnPromise) return pendingTurnPromise;
    if (!coordinationEnabled) {
      acquiredTurnForPipeline = true;
      return Promise.resolve(true);
    }
    pendingTurnPromise = (async () => {
      try {
        const acquireArgs = {
          endpointUrl,
          priority,
          leaseSec: 15,
          // Issue #119: reply / notice の待機上限を 60 秒へ統一（鮮度上限を保ちつつ長文発話の重なりを防止）
          maxWaitSec: priority === 'monologue' ? 30 : 60,
          coordinationEnabled,
        };
        if (engine === 'speech_cpp') {
          acquireArgs.engine = 'speech_cpp';
          if (speechModel !== null) acquireArgs.speechModel = speechModel;
          if (speechDevice !== null) acquireArgs.speechDevice = speechDevice;
        }
        const turn = await invoke('acquire_tts_playback_turn', acquireArgs);
        if (mySeq !== ttsRequestSeq) {
          if (turn && turn.lease_id) {
            const relArgs = { endpointUrl, leaseId: turn.lease_id };
            if (engine === 'speech_cpp') relArgs.engine = 'speech_cpp';
            invoke('release_tts_playback_turn', relArgs).catch(() => {});
          }
          return false;
        }
        // 旧テストモック等で undefined が返った場合はそのまま再生を許可
        if (!turn || typeof turn !== 'object') {
          acquiredTurnForPipeline = true;
          return true;
        }
        if (turn.status === 'skipped') {
          // 待機上限到達・鮮度切れ時はリトライせず無音スキップ（吹き出し表示は維持）
          return false;
        }
        // ホスト接続不能時の fallback_play または bypassed の場合はリースなしで即再生
        if (turn.status === 'fallback_play' || turn.status === 'bypassed' || turn.fallback_play === true) {
          acquiredTurnForPipeline = true;
          return true;
        }
        if (turn.lease_id) {
          activeTtsLease = { leaseId: turn.lease_id, endpointUrl, engine, seq: mySeq };
          clearTtsLeaseHeartbeat();
          if (turn.lease_id !== '__FALLBACK_MUTEX__') {
            const boundLeaseId = turn.lease_id;
            let consecutiveRenewFailures = 0;

            // 第1層（speech_cpp）: GET /v1/playback/watch ロングポーリングでバージイン・失効を即時検知
            if (engine === 'speech_cpp') {
              (async () => {
                let consecutiveWatchErrors = 0;
                while (
                  mySeq === ttsRequestSeq &&
                  activeTtsLease &&
                  activeTtsLease.leaseId === boundLeaseId
                ) {
                  try {
                    const watchRes = await invoke('watch_tts_playback_turn', {
                      leaseId: boundLeaseId,
                      timeoutSec: 10,
                    });
                    if (
                      mySeq !== ttsRequestSeq ||
                      !activeTtsLease ||
                      activeTtsLease.leaseId !== boundLeaseId
                    ) {
                      return;
                    }
                    // 未対応モック等で有効な status を持たない応答が返った場合は renew 監視（第2層）へ委譲
                    if (!watchRes || typeof watchRes !== 'object' || typeof watchRes.status !== 'string') {
                      return;
                    }
                    consecutiveWatchErrors = 0;
                    if (
                      watchRes.preempted === true ||
                      watchRes.status === 'preempted' ||
                      watchRes.status === 'expired' ||
                      watchRes.status === 'released' ||
                      watchRes.status === 'shutdown'
                    ) {
                      console.info(
                        '[TTS] Playback lease ended via watch:',
                        watchRes.status,
                        'preempted=',
                        watchRes.preempted
                      );
                      stopTtsPlayback();
                      return;
                    }
                    if (watchRes.status !== 'active') {
                      return;
                    }
                  } catch (watchErr) {
                    if (
                      mySeq !== ttsRequestSeq ||
                      !activeTtsLease ||
                      activeTtsLease.leaseId !== boundLeaseId
                    ) {
                      return;
                    }
                    consecutiveWatchErrors++;
                    if (consecutiveWatchErrors === 1) {
                      console.warn(
                        '[TTS] Playback watch failed (continuing with renew failsafe):',
                        watchErr
                      );
                    }
                    await new Promise((resolve) => {
                      ttsLeaseWatchBackoffResolve = resolve;
                      ttsLeaseWatchBackoffTimer = setTimeout(() => {
                        ttsLeaseWatchBackoffTimer = null;
                        if (ttsLeaseWatchBackoffResolve === resolve) {
                          ttsLeaseWatchBackoffResolve = null;
                        }
                        resolve();
                      }, 500);
                    });
                  }
                }
              })();
            }

            // 第2層: 5秒ごとの renew ハートビート（watch 切断時のフェイルセーフ兼用）
            ttsLeaseRenewTimer = setInterval(async () => {
              if (mySeq !== ttsRequestSeq || !activeTtsLease || activeTtsLease.leaseId !== boundLeaseId) {
                clearTtsLeaseHeartbeat();
                return;
              }
              try {
                const renewArgs = {
                  endpointUrl,
                  leaseId: boundLeaseId,
                  extendSec: 12,
                };
                if (engine === 'speech_cpp') renewArgs.engine = 'speech_cpp';
                const ren = await invoke('renew_tts_playback_turn', renewArgs);
                // 飛行中の renew 応答が旧世代に属する場合は無視（世代番号ガード）
                if (mySeq !== ttsRequestSeq || !activeTtsLease || activeTtsLease.leaseId !== boundLeaseId) {
                  return;
                }
                consecutiveRenewFailures = 0;
                if (ren && (ren.preempted === true || ren.ok === false)) {
                  console.info('[TTS] Playback lease preempted by higher priority; stopping playback.');
                  stopTtsPlayback();
                }
              } catch (renewErr) {
                if (mySeq !== ttsRequestSeq || !activeTtsLease || activeTtsLease.leaseId !== boundLeaseId) {
                  return;
                }
                if (engine === 'speech_cpp') {
                  consecutiveRenewFailures++;
                  if (consecutiveRenewFailures >= 2) {
                    console.warn(
                      '[TTS] Playback lease renew failed consecutively; stopping playback as failsafe:',
                      renewErr
                    );
                    stopTtsPlayback();
                  }
                }
              }
            }, 5000);
          }
        }
        acquiredTurnForPipeline = true;
        return true;
      } catch (err) {
        if (priority === 'monologue') {
          return false;
        }
        console.warn('[TTS] Playback turn acquire threw; falling back to local play:', err);
        acquiredTurnForPipeline = true;
        return true;
      }
    })();
    return pendingTurnPromise;
  };

  const playChunkAudio = (dataUrl) =>
    new Promise((resolve) => {
      if (mySeq !== ttsRequestSeq || !pluginSettings.tts || pluginSettings.tts.enabled !== true) {
        resolve(false);
        return;
      }
      if (!dataUrl || typeof Audio === 'undefined') {
        resolve(false);
        return;
      }

      const audio = new Audio(dataUrl);
      currentTtsAudio = audio;
      attachLipsyncToAudio(audio, volumeRatio);
      setMascotTtsStatus('playing', '再生中', '音声を再生中（クリックで停止）');

      let settled = false;
      let playedOk = true;
      const finish = () => {
        if (settled) return;
        settled = true;
        if (currentTtsAudio === audio) {
          currentTtsAudio = null;
          detachLipsyncAudioAnalysis();
        }
        if (currentTtsAudioCancel === finish) {
          currentTtsAudioCancel = null;
        }
        resolve(playedOk);
      };
      currentTtsAudioCancel = finish;
      audio.addEventListener('ended', finish);
      audio.addEventListener('error', () => {
        playedOk = false;
        finish();
      });

      const playPromise = audio.play();
      if (playPromise && typeof playPromise.catch === 'function') {
        playPromise.catch((err) => {
          console.warn('[TTS] Audio play failed (fallback to silent):', err);
          playedOk = false;
          finish();
        });
      }
    });

  try {
    // Issue #118: 内蔵 speech.cpp かつ Web Audio ストリーミング利用可能時は PCM ストリーミング再生を実行
    if (engine === 'speech_cpp' && canUseSpeechPcmStreaming()) {
      const ctx = getAudioContext();
      if (ctx && ctx.state === 'suspended' && typeof ctx.resume === 'function') {
        try {
          await ctx.resume();
        } catch (_) {}
      }

      let currentStreamReqId = null;
      let sampleRate = 48000;
      let nextStartTime = 0;
      let hasStartedPlayback = false;
      let pendingBuffers = [];
      let pendingMs = 0;
      let turnAcquired = false;
      let turnAcquirePromise = null;
      let turnSkipped = false;
      let aborted = false;
      let seqBroken = false;
      let underrunCount = 0;
      let drainResolve = null;
      const activeSources = new Set();
      const scheduledEmotionTimers = new Set();

      const clearScheduledEmotionTimers = () => {
        for (const tid of scheduledEmotionTimers) {
          clearTimeout(tid);
        }
        scheduledEmotionTimers.clear();
      };

      const checkDrain = () => {
        if (drainResolve && activeSources.size === 0) {
          const r = drainResolve;
          drainResolve = null;
          r();
        }
      };

      const player = {
        stop() {
          aborted = true;
          clearScheduledEmotionTimers();
          pendingBuffers = [];
          pendingMs = 0;
          for (const src of activeSources) {
            try { src.onended = null; } catch (_) {}
            try { src.stop(); } catch (_) {}
            try { src.disconnect(); } catch (_) {}
          }
          activeSources.clear();
          if (outputGraph) {
            try { outputGraph.disconnect(); } catch (_) {}
          }
          checkDrain();
        },
      };

      const outputGraph = createStreamAudioOutput(
        ctx,
        volumeRatio,
        () => mySeq === ttsRequestSeq && activeTtsStreamPlayer === player && !aborted
      );
      activeTtsStreamPlayer = player;

      const scheduleFloat32 = (float32, sr, isSilence = false, chunkEmotion = null) => {
        if (aborted || mySeq !== ttsRequestSeq || !float32 || float32.length === 0) return;
        const safeSr = Number.isFinite(sr) && sr >= 8000 ? sr : 48000;
        // AudioBuffer 作成時に元 PCM の sampleRate を明示し、44.1kHz 等の環境ではブラウザ側リサンプルへ委譲
        const buf = ctx.createBuffer(1, float32.length, safeSr);
        if (typeof buf.getChannelData === 'function') {
          buf.getChannelData(0).set(float32);
        }
        const src = ctx.createBufferSource();
        src.buffer = buf;
        src.connect(outputGraph.input);

        const now = typeof ctx.currentTime === 'number' ? ctx.currentTime : 0;
        if (hasStartedPlayback && !isSilence && nextStartTime < now - 0.005) {
          underrunCount += 1;
        }
        const startAt = Math.max(nextStartTime, now + 0.02);
        const dur = typeof buf.duration === 'number' && buf.duration > 0 ? buf.duration : float32.length / safeSr;
        nextStartTime = startAt + dur;
        hasStartedPlayback = true;
        if (!isSilence) {
          playedAnyChunk = true;
          // Issue #130: 表情切替は合成開始時ではなく実再生開始時刻 (startAt) に同期する
          if (chunkEmotion) {
            const delayMs = Math.max(0, Math.round((startAt - now) * 1000));
            if (delayMs <= 25) {
              setActiveMascotEmotion(chunkEmotion);
            } else {
              const tid = setTimeout(() => {
                scheduledEmotionTimers.delete(tid);
                if (!aborted && mySeq === ttsRequestSeq) {
                  setActiveMascotEmotion(chunkEmotion);
                }
              }, delayMs);
              scheduledEmotionTimers.add(tid);
            }
          }
        }
        activeSources.add(src);
        src.onended = () => {
          activeSources.delete(src);
          checkDrain();
        };
        src.start(startAt);
      };

      const flushPendingBuffers = () => {
        if (!turnAcquired || aborted || mySeq !== ttsRequestSeq) return;
        const queued = pendingBuffers;
        pendingBuffers = [];
        pendingMs = 0;
        for (const item of queued) {
          scheduleFloat32(item.float32, item.sr, item.isSilence, item.chunkEmotion || null);
        }
      };

      const triggerTurnAcquireOnce = () => {
        if (turnAcquirePromise || turnAcquired || turnSkipped || aborted) return;
        turnAcquirePromise = ensurePlaybackTurn().then((canPlay) => {
          if (aborted || mySeq !== ttsRequestSeq) return false;
          if (!canPlay) {
            turnSkipped = true;
            aborted = true;
            clearScheduledEmotionTimers();
            pendingBuffers = [];
            pendingMs = 0;
            // Issue #118 & #119: skipped 時は worker 側の合成も即時キャンセルして VRAM/時間浪費を防ぐ
            const cancelArgs = currentStreamReqId ? { requestId: currentStreamReqId } : {};
            Promise.resolve(invoke('cancel_speech_tts', cancelArgs)).catch(() => {});
            return false;
          }
          turnAcquired = true;
          setMascotTtsStatus('playing', '再生中', '音声を再生中（クリックで停止）');
          flushPendingBuffers();
          return true;
        });
      };

      const enqueueFloat32 = (float32, sr, isSilence = false, chunkEmotion = null) => {
        if (aborted || mySeq !== ttsRequestSeq || !float32 || float32.length === 0) return;
        if (turnAcquired) {
          flushPendingBuffers();
          scheduleFloat32(float32, sr, isSilence, chunkEmotion);
          return;
        }
        pendingBuffers.push({ float32, sr, isSilence, chunkEmotion });
        if (!isSilence) {
          const safeSr = Number.isFinite(sr) && sr >= 8000 ? sr : 48000;
          pendingMs += (float32.length / safeSr) * 1000;
          if (pendingMs >= TTS_PCM_PREBUFFER_MS) {
            triggerTurnAcquireOnce();
          }
          // ターン待機中の蓄積上限（10秒分）を超えたら合成を中断して鮮度切れ競合・メモリ肥大を防ぐ
          if (pendingMs > TTS_PCM_MAX_PENDING_BUFFER_MS && !turnAcquired) {
            console.warn(
              `[TTS] Pending PCM buffer exceeded ${TTS_PCM_MAX_PENDING_BUFFER_MS}ms while waiting for turn; cancelling worker synthesis.`
            );
            aborted = true;
            turnSkipped = true;
            pendingBuffers = [];
            pendingMs = 0;
            const cancelArgs = currentStreamReqId ? { requestId: currentStreamReqId } : {};
            Promise.resolve(invoke('cancel_speech_tts', cancelArgs)).catch(() => {});
          }
        }
      };

      let fallbackFromChunkIndex = -1;
      for (let i = 0; i < chunks.length; i++) {
        if (aborted || turnSkipped || mySeq !== ttsRequestSeq || !pluginSettings.tts || pluginSettings.tts.enabled !== true) {
          break;
        }
        if (!hasStartedPlayback && mySeq === ttsRequestSeq) {
          setMascotTtsStatus('preparing', '準備中…', '音声を準備中（クリックで停止）');
        }

        const streamId = `pcm-${mySeq}-${i}-${Date.now()}`;
        const reqId = `stream-req-${mySeq}-${i}-${Date.now()}`;
        currentStreamReqId = reqId;
        const parsedChunk = parseMascotEmotionTags(chunks[i], {
          engine: 'speech_cpp',
          defaultDeliveryTag: typeof ttsCfg.default_delivery_tag === 'string' ? ttsCfg.default_delivery_tag : '',
        });
        if (!parsedChunk.ttsText) {
          continue;
        }
        let emotionAttachedForChunk = false;
        let expectedSeq = 0;
        let receivedChunkForText = false;

        ttsPcmStreamHandlers.set(streamId, (payload) => {
          if (aborted || mySeq !== ttsRequestSeq) return;
          const evType = payload.event_type;
          if (evType === 'meta') {
            if (typeof payload.sample_rate === 'number' && payload.sample_rate >= 8000) {
              sampleRate = payload.sample_rate;
            }
          } else if (evType === 'chunk') {
            if (typeof payload.sample_rate === 'number' && payload.sample_rate >= 8000) {
              sampleRate = payload.sample_rate;
            }
            if (typeof payload.seq === 'number' && payload.seq !== expectedSeq) {
              console.warn(
                `[TTS] PCM chunk seq mismatch (expected ${expectedSeq}, got ${payload.seq}); falling back to chunk WAV.`
              );
              seqBroken = true;
              aborted = true;
              Promise.resolve(invoke('cancel_speech_tts', { requestId: reqId })).catch(() => {});
              return;
            }
            expectedSeq += 1;
            const f32 = decodePcm16Base64ToFloat32(payload.pcm_b64);
            if (f32.length > 0) {
              receivedChunkForText = true;
              const chunkEmo = !emotionAttachedForChunk ? parsedChunk : null;
              emotionAttachedForChunk = true;
              enqueueFloat32(f32, sampleRate, false, chunkEmo);
            }
          } else if (evType === 'end') {
            // 200ms 未満の極短発話でも end 到着でターン取得＆再生開始させる
            if (receivedChunkForText && !turnAcquired && !turnAcquirePromise && pendingBuffers.length > 0) {
              triggerTurnAcquireOnce();
            }
          }
        });

        isTtsSynthesizing = true;
        try {
          const streamArgs = {
            streamId,
            requestId: reqId,
            text: parsedChunk.ttsText,
            priority,
            clientId,
            coordinationEnabled,
          };
          if (speechModel !== null) streamArgs.speechModel = speechModel;
          if (speechDevice !== null) streamArgs.speechDevice = speechDevice;
          if (voice !== null) streamArgs.voice = voice;
          if (caption !== null) streamArgs.caption = caption;

          const summary = await invoke('synthesize_tts_stream', streamArgs);
          if (mySeq === ttsRequestSeq) isTtsSynthesizing = false;

          if (seqBroken) {
            fallbackFromChunkIndex = i;
            break;
          }
          if (aborted || turnSkipped || mySeq !== ttsRequestSeq) {
            break;
          }
          if (summary && typeof summary === 'object') {
            if (summary.skipped) {
              continue;
            }
            recordPcmStreamingRtfx(summary.audio_duration_ms, summary.elapsed_ms);
          }

          // 極短文などでターン取得が未開始だった場合もここで確実に発火し、次チャンク前に結果を確認
          if (receivedChunkForText && !turnAcquired && !turnAcquirePromise && pendingBuffers.length > 0) {
            triggerTurnAcquireOnce();
          }
          if (turnAcquirePromise) {
            const ok = await turnAcquirePromise;
            if (!ok || aborted || mySeq !== ttsRequestSeq) break;
          }

          // 句点「。」・読点「、」の間をサンプル単位の無音バッファとして連結（最終チャンクは 0ms）
          const pauseMs = computeChunkTrailingPauseMs(chunks[i], i === chunks.length - 1);
          if (pauseMs > 0 && turnAcquired && !aborted) {
            const pauseSamples = Math.max(1, Math.round((sampleRate * pauseMs) / 1000));
            enqueueFloat32(new Float32Array(pauseSamples), sampleRate, true);
          }

          // RTFx 低下でセッションフォールバックが発動したら残りのチャンクは一括 WAV 経路へ切り替え
          if (ttsPcmStreamingDisabledForSession && i + 1 < chunks.length) {
            fallbackFromChunkIndex = i + 1;
            break;
          }
        } catch (err) {
          if (mySeq === ttsRequestSeq) isTtsSynthesizing = false;
          console.warn('[TTS] PCM streaming synthesis failed:', err);
          if (!playedAnyChunk) {
            lastErrorInfo = classifyTtsError(err);
          }
          break;
        } finally {
          ttsPcmStreamHandlers.delete(streamId);
        }
      }

      // 再生中ソースの完了を待機
      if (!aborted && mySeq === ttsRequestSeq && activeSources.size > 0) {
        await new Promise((resolve) => {
          drainResolve = resolve;
          checkDrain();
        });
      }

      if (underrunCount >= TTS_PCM_UNDERRUN_FALLBACK_LIMIT) {
        ttsPcmStreamingDisabledForSession = true;
        console.warn(
          `[TTS] PCM streaming underrun count (${underrunCount}) >= ${TTS_PCM_UNDERRUN_FALLBACK_LIMIT}; falling back to chunk WAV for this session.`
        );
      }

      clearScheduledEmotionTimers();
      if (activeTtsStreamPlayer === player) {
        activeTtsStreamPlayer = null;
      }
      try {
        outputGraph.disconnect();
      } catch (_) {}

      // seq 欠落やセッション中 RTFx フォールバック時は残りチャンクを一括 WAV 経路で継続再生
      if (fallbackFromChunkIndex >= 0 && mySeq === ttsRequestSeq && !turnSkipped) {
        let nextSynthPromise = requestChunk(chunks[fallbackFromChunkIndex]);
        for (let i = fallbackFromChunkIndex; i < chunks.length; i++) {
          const res = await nextSynthPromise;
          if (mySeq !== ttsRequestSeq || !pluginSettings.tts || pluginSettings.tts.enabled !== true) {
            return;
          }
          if (res && res.skipped) {
            nextSynthPromise = i + 1 < chunks.length ? requestChunk(chunks[i + 1]) : null;
            continue;
          }
          if (res && res.dataUrl) {
            const canPlay = await ensurePlaybackTurn();
            if (!canPlay || mySeq !== ttsRequestSeq) return;
            nextSynthPromise = i + 1 < chunks.length ? requestChunk(chunks[i + 1]) : null;
            if (res.emotion) setActiveMascotEmotion(res.emotion);
            const played = await playChunkAudio(res.dataUrl);
            if (played) playedAnyChunk = true;
            if (mySeq !== ttsRequestSeq) return;
          } else {
            if (res && res.error) lastErrorInfo = classifyTtsError(res.error);
            nextSynthPromise = i + 1 < chunks.length ? requestChunk(chunks[i + 1]) : null;
          }
        }
      }
      return;
    }

    // 1チャンク先読みパイプライン（同時リクエストは常に最大1本でローカルGPU競合を防止）
    // Issue #119: 再生ターン取得は先頭チャンク合成完了後・実再生直前に統一する（合成中リース空消費・競合を防止）
    let nextSynthPromise = requestChunk(chunks[0]);

    for (let i = 0; i < chunks.length; i++) {
      if (!currentTtsAudio && mySeq === ttsRequestSeq) {
        setMascotTtsStatus('preparing', '準備中…', '音声を準備中（クリックで停止）');
      }
      const res = await nextSynthPromise;
      if (mySeq !== ttsRequestSeq || !pluginSettings.tts || pluginSettings.tts.enabled !== true) {
        return;
      }

      // HTTP 204 スキップ時（空文・感情タグのみ・鮮度切れ破棄）は発話中ステータス・リップシンクを出さずこのチャンクを無音スキップ
      if (res && res.skipped) {
        if (i + 1 < chunks.length) {
          nextSynthPromise = requestChunk(chunks[i + 1]);
        } else {
          nextSynthPromise = null;
        }
        continue;
      }

      if (res && res.dataUrl) {
        const canPlay = await ensurePlaybackTurn();
        if (!canPlay || mySeq !== ttsRequestSeq) return;
        if (i + 1 < chunks.length) {
          nextSynthPromise = requestChunk(chunks[i + 1]);
        } else {
          nextSynthPromise = null;
        }
        if (res.emotion) setActiveMascotEmotion(res.emotion);
        const played = await playChunkAudio(res.dataUrl);
        if (played) playedAnyChunk = true;
        if (mySeq !== ttsRequestSeq) return;
      } else {
        if (res && res.error) {
          lastErrorInfo = classifyTtsError(res.error);
        }
        if (i + 1 < chunks.length) {
          nextSynthPromise = requestChunk(chunks[i + 1]);
        } else {
          nextSynthPromise = null;
        }
      }
    }
  } finally {
    if (mySeq === ttsRequestSeq) {
      if (activeTtsStreamPlayer) {
        const sp = activeTtsStreamPlayer;
        activeTtsStreamPlayer = null;
        try { sp.stop(); } catch (_) {}
      }
      releaseActiveTtsLease();
      isTtsPipelineActive = false;
      isTtsSynthesizing = false;
      deactivateLipsyncLayer(false);
      if (!playedAnyChunk && lastErrorInfo) {
        setMascotTtsStatus('error', lastErrorInfo.label, lastErrorInfo.title);
      } else {
        setMascotTtsStatus('idle');
      }
      scheduleDeferredAutoHideIfNeeded();
    }
  }
}

function speakBubbleText(text, kind = 'message', options = {}) {
  // 会話モード中は単体側の自動読み上げを抑止し、会話モード専用キューからの指示のみ再生する（Issue #110 Phase 2a）
  if (conversationModeActive && !(options && options.fromConversationQueue)) {
    return;
  }
  const ttsCfg = pluginSettings && pluginSettings.tts;
  if (!ttsCfg || ttsCfg.enabled !== true) {
    setMascotTtsStatus('idle');
    return;
  }

  const cleaned = cleanMascotMessageText(text);
  if (!cleaned || kind === 'update' || cleaned.startsWith('送信エラー:') || cleaned.endsWith('」を送信中…')) {
    setMascotTtsStatus('idle');
    return;
  }

  const engine = resolveTtsEngine(ttsCfg);
  const endpointUrl = typeof ttsCfg.endpoint_url === 'string' ? ttsCfg.endpoint_url.trim() : '';
  if (engine !== 'speech_cpp' && !endpointUrl) {
    setMascotTtsStatus('error', 'TTS未設定', 'TTS エンドポイント URL が未設定です');
    return;
  }

  const sanitized = sanitizeTextForTts(cleaned);
  if (!sanitized) {
    stopTtsPlayback();
    setMascotTtsStatus('skipped', '対象外', 'コード・URL のみのため読み上げ対象外です');
    return;
  }
  if (sanitized.length > TTS_MAX_CHARS) {
    stopTtsPlayback();
    setMascotTtsStatus('skipped', '対象外', `${TTS_MAX_CHARS}文字を超える長文のため読み上げ対象外です`);
    return;
  }

  const timeoutSec = Math.max(2, Math.min(60, Number(ttsCfg.timeout_sec) || 30));
  const volumeRatio = Math.max(0, Math.min(100, Number(ttsCfg.volume ?? 80))) / 100;

  // 割り込み: 再生中の音声を止め、古い非同期生成リクエストも世代番号で無効化
  stopTtsPlayback();
  if (volumeRatio <= 0) {
    setMascotTtsStatus('skipped', 'ミュート', 'TTS 音量が 0% のため無音です');
    return;
  }

  const mySeq = ttsRequestSeq;
  setMascotTtsStatus('preparing', '準備中…', '音声を準備中（クリックで停止）');

  // ひとりごと（quote）は全文確定済みのため即時送信
  if (kind === 'quote') {
    executeTtsSynthesis(sanitized, endpointUrl, timeoutSec, volumeRatio, mySeq, kind);
    return;
  }

  // Muse からの返信（message）の二重デバウンス解消（Issue #117 P1-1）:
  // - assistantCommitTimer（2.0 秒静止済み）で確定した場合は追加待ちなしで即時合成を開始する
  // - idle 早期確定時はストリーミング途中の瞬断による二重送信を防ぐため、最終テキスト更新から 1.2 秒の残り分のみ待機する
  const isStillGenerating = () =>
    latestMuseSyncedState === 'working' || latestMuseSyncedState === 'making_something';
  const committedByTimer = Boolean(options && options.committedByTimer);
  const elapsedSinceTextChange =
    lastAssistantTextChangedAt > 0 ? Math.max(0, Date.now() - lastAssistantTextChangedAt) : 1200;
  const initialDelayMs = committedByTimer
    ? (isStillGenerating() ? 500 : 0)
    : Math.max(isStillGenerating() ? 500 : 0, 1200 - elapsedSinceTextChange);

  if (initialDelayMs <= 0 && !isStillGenerating()) {
    executeTtsSynthesis(sanitized, endpointUrl, timeoutSec, volumeRatio, mySeq, kind);
    return;
  }

  let waitAttempts = 0;
  const maxWaitAttempts = 4;
  const scheduleAttempt = (delayMs) => {
    ttsDebounceTimer = setTimeout(() => {
      ttsDebounceTimer = null;
      if (mySeq !== ttsRequestSeq) return;
      if (waitAttempts < maxWaitAttempts && isStillGenerating()) {
        waitAttempts++;
        scheduleAttempt(500);
        return;
      }
      executeTtsSynthesis(sanitized, endpointUrl, timeoutSec, volumeRatio, mySeq, kind);
    }, delayMs);
  };
  scheduleAttempt(initialDelayMs);
}

async function runConversationSpeechRequest(speechId, text, overrideEnabled = false) {
  const reportDone = (status, detail = '') => {
    Promise.resolve(
      invoke('report_conversation_speech_done', { speechId, status, detail })
    ).catch(() => {});
  };
  const reportProgress = (stage) => {
    Promise.resolve(
      invoke('report_conversation_speech_progress', { speechId, stage })
    ).catch(() => {});
  };
  const ttsCfg = (pluginSettings && pluginSettings.tts) || {};
  const effectiveEnabled = overrideEnabled === true ? true : ttsCfg.enabled === true;
  if (!effectiveEnabled) {
    reportDone('skipped', 'tts_disabled');
    return;
  }
  const cleaned = cleanMascotMessageText(text);
  const sanitizedRaw = sanitizeTextForTts(cleaned);
  if (!sanitizedRaw) {
    reportDone('skipped', 'empty_sanitized');
    return;
  }
  const sanitized =
    sanitizedRaw.length > TTS_MAX_CHARS
      ? sanitizedRaw.slice(0, TTS_MAX_CHARS)
      : sanitizedRaw;
  const engine = resolveTtsEngine(ttsCfg);
  const endpointUrl = typeof ttsCfg.endpoint_url === 'string' ? ttsCfg.endpoint_url.trim() : '';
  if (engine !== 'speech_cpp' && !endpointUrl) {
    reportDone('skipped', 'endpoint_missing');
    return;
  }
  const timeoutSec = Math.max(2, Math.min(60, Number(ttsCfg.timeout_sec) || 30));
  const volumeRatio = Math.max(0, Math.min(100, Number(ttsCfg.volume ?? 80))) / 100;
  if (volumeRatio <= 0) {
    reportDone('skipped', 'muted');
    return;
  }
  stopTtsPlayback();
  const mySeq = ttsRequestSeq;
  const sessionObj = {
    speechId,
    mySeq,
    sentFirstAudio: false,
    lastAudioTime: -1,
    heartbeatTimer: null,
  };
  activeConversationSpeech = sessionObj;
  sessionObj.heartbeatTimer = setInterval(() => {
    if (activeConversationSpeech !== sessionObj || mySeq !== ttsRequestSeq) return;
    if (!sessionObj.sentFirstAudio) return;
    let progressing = false;
    if (currentTtsAudio && !currentTtsAudio.paused) {
      const curTime = Number(currentTtsAudio.currentTime || 0);
      if (curTime > sessionObj.lastAudioTime + 0.05) {
        sessionObj.lastAudioTime = curTime;
        progressing = true;
      }
    } else if (activeTtsStreamPlayer || isTtsPipelineActive) {
      progressing = true;
    }
    if (progressing) {
      reportProgress('playback_progress');
    }
  }, 3000);

  reportProgress('synth_started');
  try {
    await executeTtsSynthesis(sanitized, endpointUrl, timeoutSec, volumeRatio, mySeq, 'message');
    reportDone(mySeq === ttsRequestSeq ? 'completed' : 'cancelled', '');
  } catch (err) {
    reportDone('error', err && err.message ? String(err.message) : String(err || 'tts_error'));
  } finally {
    if (sessionObj.heartbeatTimer) {
      clearInterval(sessionObj.heartbeatTimer);
      sessionObj.heartbeatTimer = null;
    }
    if (activeConversationSpeech === sessionObj) {
      activeConversationSpeech = null;
    }
  }
}

let currentTypingTargetText = '';
let currentTypingIdx = 0;
let currentTypingOptions = [];

// 選択肢ボタンの描画 (Issue #32)
function renderMascotOptions(options) {
  if (!mascotBubbleOptions) return;
  mascotBubbleOptions.innerHTML = '';

  if (!options || options.length === 0) {
    mascotBubbleOptions.classList.add('hidden');
    return;
  }

  options.forEach(optText => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'mascot-option-btn';
    btn.textContent = optText;
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      await handleSelectOption(optText);
    });
    mascotBubbleOptions.appendChild(btn);
  });

  // セッション画面誘導ボタン (フォールバック)
  const footer = document.createElement('div');
  footer.className = 'mascot-option-footer';
  const sessionBtn = document.createElement('button');
  sessionBtn.type = 'button';
  sessionBtn.className = 'mascot-option-session-btn';
  sessionBtn.textContent = '🖥️ セッションで開く';
  sessionBtn.title = '公式チャット画面を開いて直接操作します';
  sessionBtn.addEventListener('click', async (e) => {
    e.stopPropagation();
    hideMascotBubble();
    if (liveQuotesPrevChatUrl) {
      isWakingForLiveQuotes = false;
      await restoreSessionUrlAfterWake();
    }
    await invoke('open_or_show_session');
  });
  footer.appendChild(sessionBtn);
  mascotBubbleOptions.appendChild(footer);

  mascotBubbleOptions.classList.remove('hidden');
  scrollMascotBubbleToBottom();
}

// アップデート通知アクションボタンの描画 (Issue #70)
function renderUpdateBubbleActions(version) {
  if (!mascotBubbleOptions) return;
  mascotBubbleOptions.innerHTML = '';

  const targetVersion = version || currentUpdateInfo?.latest_version || null;
  const actions = [
    {
      label: '🌐 配布ページを開く',
      className: 'mascot-update-action-open',
      action: 'open',
    },
    {
      label: '⏰ あとで（24時間）',
      className: 'mascot-update-action-snooze',
      action: 'snooze',
    },
    {
      label: '🙈 このバージョンは知らせない',
      className: 'mascot-update-action-skip',
      action: 'skip',
    },
  ];

  actions.forEach((item) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `mascot-option-btn ${item.className}`;
    btn.textContent = item.label;
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      hideMascotBubble();
      sendUpdateNotificationAction(item.action, targetVersion);
    });
    mascotBubbleOptions.appendChild(btn);
  });

  mascotBubbleOptions.classList.remove('hidden');
  scrollMascotBubbleToBottom();
  scheduleSyncMascotHitRects();
}

// 吹き出しスクロールコンテナ（.mascot-bubble-body）の最下部自動追従 (Issue #50)
function scrollMascotBubbleToBottom() {
  if (!mascotBubbleText) return;
  const scrollContainer = mascotBubbleText.parentElement;
  if (scrollContainer) {
    scrollContainer.scrollTop = scrollContainer.scrollHeight;
  }
  mascotBubbleText.scrollTop = mascotBubbleText.scrollHeight;
}

// 選択肢クリック時のワンクリック返信 (Issue #32)
async function handleSelectOption(optionText) {
  if (!optionText) return;
  // 回答前メッセージが未確定（2秒の確定待ち）のままだと、確定処理や定期同期が
  // そのメッセージを吹き出しに再生し直して選択肢が再表示されるため、クリック時点で確定済みにする
  if (assistantCommitTimer) {
    clearTimeout(assistantCommitTimer);
    assistantCommitTimer = null;
  }
  if (pendingAssistantText) {
    lastSeenAssistantText = pendingAssistantText;
    lastCommittedAssistantText = pendingAssistantText;
    pendingAssistantText = null;
  }
  hideMascotBubble();
  recordInteraction();
  setAvatarState('working');

  try {
    playLupinTyping(`「${optionText}」を送信中…`);
    if (liveQuotesPrevChatUrl) {
      isWakingForLiveQuotes = false;
      await restoreSessionUrlAfterWake();
    }
    markMascotOriginatedReplyPending();
    await invoke('send_chat_message', { text: optionText });
    startManualDeliveryMonitor();
  } catch (err) {
    clearMascotOriginatedReplyPending();
    console.error('Failed to send option:', err);
    playLupinTyping(`送信エラー: ${err?.message || err}`);
  }
}

function startTypingLoop(text) {
  const delay = Math.min(24, Math.max(10, Math.floor(1600 / Math.max(1, text.length))));

  typingTimer = setInterval(() => {
    if (currentTypingIdx < currentTypingTargetText.length) {
      const char = currentTypingTargetText[currentTypingIdx];
      mascotBubbleText.textContent += char;
      currentTypingIdx++;
      scrollMascotBubbleToBottom();
      // 空白・改行以外でカタカタタイピング音を再生
      if (char !== ' ' && char !== '\n' && char !== '\r' && char !== '\t' && char !== '　') {
        playTypingSound();
      }
    } else {
      clearInterval(typingTimer);
      typingTimer = null;
      // タイピング完了後、カーソルを少し待って非表示に
      setTimeout(() => {
        if (!typingTimer) mascotBubbleCursor.classList.add('hidden');
      }, 700);

      // タイピング完了時に選択肢ボタンまたはアップデート通知アクションを表示 (Issue #32, #70)
      if (currentBubbleKind === 'update') {
        renderUpdateBubbleActions(currentUpdateBubbleVersion);
      } else if (currentTypingOptions && currentTypingOptions.length > 0) {
        renderMascotOptions(currentTypingOptions);
      }

      // setting.json の bubble_display_duration_sec 秒後に自動的にフェードアウト
      // ※選択肢・アップデート操作ボタンがある場合は長めに保持 (最低180秒)
      const baseSec = Math.max(1, Number(pluginSettings.bubble_display_duration_sec) || 30);
      const hasInteractiveActions =
        currentBubbleKind === 'update' || (currentTypingOptions && currentTypingOptions.length > 0);
      const bubbleDurationMs = hasInteractiveActions
        ? Math.max(180, baseSec) * 1000
        : baseSec * 1000;
      autoHideTimer = setTimeout(() => {
        autoHideTimer = null;
        if (isTtsBusy()) {
          deferredAutoHidePending = true;
          return;
        }
        hideMascotBubble();
      }, bubbleDurationMs);
    }
  }, delay);
}

function normalizeChatTitleText(raw) {
  if (typeof raw !== 'string') return null;
  const cleaned = raw.replace(/\s+/g, ' ').trim();
  return cleaned.length > 0 ? cleaned : null;
}

/**
 * 吹き出しヘッダー（スナップショット固定）および入力バー上部（現在値リアルタイム追随）の
 * チャット名ラベル表示を同期する (Issue #94)
 */
function syncMascotChatNameDisplays() {
  const isSessionForeground = isSessionVisible && isSessionFocused;
  if (mascotBubbleChatNameEl) {
    const showBubbleChat =
      currentBubbleKind === 'message' &&
      !isSessionForeground &&
      Boolean(bubbleSnapshotChatTitle);
    if (showBubbleChat) {
      mascotBubbleChatNameEl.textContent = bubbleSnapshotChatTitle;
      mascotBubbleChatNameEl.title = bubbleSnapshotChatTitle;
      mascotBubbleChatNameEl.classList.remove('hidden');
    } else {
      mascotBubbleChatNameEl.textContent = '';
      mascotBubbleChatNameEl.removeAttribute('title');
      mascotBubbleChatNameEl.classList.add('hidden');
    }
  }

  if (mascotInputChatHeaderEl && mascotInputChatNameEl) {
    const wasHidden = mascotInputChatHeaderEl.classList.contains('hidden');
    const showInputChat = !isSessionForeground && Boolean(currentChatTitle);
    if (showInputChat) {
      mascotInputChatNameEl.textContent = currentChatTitle;
      mascotInputChatNameEl.title = currentChatTitle;
      mascotInputChatHeaderEl.classList.remove('hidden');
    } else {
      mascotInputChatNameEl.textContent = '';
      mascotInputChatNameEl.removeAttribute('title');
      mascotInputChatHeaderEl.classList.add('hidden');
    }
    const nowHidden = mascotInputChatHeaderEl.classList.contains('hidden');
    if (wasHidden !== nowHidden && mascotInputBar && !mascotInputBar.classList.contains('hidden')) {
      scheduleSyncMascotHitRects();
    }
  }

  if (avatarThreadBadgeEl) {
    const wasHidden = avatarThreadBadgeEl.classList.contains('hidden');
    const showThreadBadge = !isSessionForeground && Boolean(currentChatTitle);
    const avatarColumnEl = document.getElementById('avatar-column');
    if (showThreadBadge) {
      avatarThreadBadgeEl.textContent = currentChatTitle;
      avatarThreadBadgeEl.title = currentChatTitle;
      avatarThreadBadgeEl.classList.remove('hidden');
      if (avatarColumnEl) avatarColumnEl.classList.add('has-thread-badge');
    } else {
      avatarThreadBadgeEl.textContent = '';
      avatarThreadBadgeEl.removeAttribute('title');
      avatarThreadBadgeEl.classList.add('hidden');
      if (avatarColumnEl) avatarColumnEl.classList.remove('has-thread-badge');
      clearAvatarThreadBadgeHighlight();
      closeThreadPopover();
    }
    const nowHidden = avatarThreadBadgeEl.classList.contains('hidden');
    if (wasHidden !== nowHidden) {
      scheduleSyncMascotHitRects();
    }
  }
}

function setThreadPopoverStatus(message, isError = false) {
  if (!mascotThreadPopoverStatusEl) return;
  if (!message) {
    mascotThreadPopoverStatusEl.textContent = '';
    mascotThreadPopoverStatusEl.classList.add('hidden');
    mascotThreadPopoverStatusEl.classList.remove('is-error');
    return;
  }
  mascotThreadPopoverStatusEl.textContent = message;
  mascotThreadPopoverStatusEl.classList.toggle('is-error', Boolean(isError));
  mascotThreadPopoverStatusEl.classList.remove('hidden');
}

function closeThreadPopover() {
  if (!mascotThreadPopoverEl) return;
  const wasOpen = isThreadPopoverOpen || !mascotThreadPopoverEl.classList.contains('hidden');
  isThreadPopoverOpen = false;
  threadPopoverLoadSeq += 1;
  mascotThreadPopoverEl.classList.add('hidden');
  if (avatarThreadBadgeEl) {
    avatarThreadBadgeEl.setAttribute('aria-expanded', 'false');
  }
  if (wasOpen) {
    scheduleSyncMascotHitRects();
  }
}

function renderThreadPopoverItems(threads) {
  if (!mascotThreadPopoverListEl) return;
  mascotThreadPopoverListEl.textContent = '';
  for (const item of threads) {
    if (!item || typeof item.id !== 'string' || typeof item.title !== 'string') continue;
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'mascot-thread-item' + (item.isCurrent ? ' is-current' : '');
    btn.title = item.title;
    btn.disabled = isSwitchingThread;

    const mark = document.createElement('span');
    mark.className = 'mascot-thread-item-mark';
    mark.textContent = item.isCurrent ? '✓' : '';

    const label = document.createElement('span');
    label.className = 'mascot-thread-item-label';
    label.textContent = item.title;

    btn.appendChild(mark);
    btn.appendChild(label);

    btn.addEventListener('click', async () => {
      if (item.isCurrent) {
        closeThreadPopover();
        return;
      }
      if (isSwitchingThread) return;
      isSwitchingThread = true;
      setThreadPopoverStatus('スレッドを切り替え中…', false);
      Array.from(mascotThreadPopoverListEl.querySelectorAll('button')).forEach((b) => {
        b.disabled = true;
      });
      try {
        const prevBaselineText = lastSeenAssistantText;
        const res = await invoke('switch_session_thread', { id: item.id });
        if (res && res.success) {
          // 切替先スレッドの過去最新メッセージを新着返信と誤認して読み上げ・未読化しないようベースライン＆タイマーをリセット (Issue #136, #139)
          if (assistantCommitTimer) {
            clearTimeout(assistantCommitTimer);
            assistantCommitTimer = null;
          }
          lastSeenAssistantText = null;
          lastCommittedAssistantText = null;
          pendingAssistantText = null;
          consecutiveEmptyChatPollCount = 0;
          threadSwitchIgnorePrevText = prevBaselineText || null;
          threadSwitchIgnoreUntil = Date.now() + 8000;
          closeThreadPopover();
          if (res.title) {
            updateCurrentChatTitle(res.title);
          }
          setTimeout(() => {
            if (typeof syncAvatarStateWithMuse === 'function') {
              syncAvatarStateWithMuse().catch(() => {});
            }
          }, 300);
        } else {
          const reason = res && res.reason ? res.reason : 'error';
          const reasonMap = {
            has_draft: 'セッション入力欄に未送信の下書きがあるため切替を中止しました。',
            generating: '応答生成中のため切替できません。完了後にお試しください。',
            logged_out: '未ログイン状態です。セッション画面からログインしてください。',
            invalid_id: '無効なスレッド指定のため切替できませんでした。',
            not_found: '対象スレッドが見つかりませんでした。セッション画面から切り替えてください。',
          };
          setThreadPopoverStatus(reasonMap[reason] || 'スレッドの切り替えに失敗しました。', true);
        }
      } catch (_) {
        setThreadPopoverStatus('スレッドの切り替えに失敗しました。', true);
      } finally {
        isSwitchingThread = false;
        if (mascotThreadPopoverListEl) {
          Array.from(mascotThreadPopoverListEl.querySelectorAll('button')).forEach((b) => {
            b.disabled = false;
          });
        }
      }
    });

    mascotThreadPopoverListEl.appendChild(btn);
  }
}

async function openThreadPopover() {
  if (!mascotThreadPopoverEl || !mascotThreadPopoverListEl) return;
  if (isThreadPopoverOpen) {
    closeThreadPopover();
    return;
  }
  isThreadPopoverOpen = true;
  const loadSeq = ++threadPopoverLoadSeq;
  mascotThreadPopoverListEl.textContent = '';
  setThreadPopoverStatus('スレッド一覧を読み込み中…', false);
  mascotThreadPopoverEl.classList.remove('hidden');
  if (avatarThreadBadgeEl) {
    avatarThreadBadgeEl.setAttribute('aria-expanded', 'true');
  }
  scheduleSyncMascotHitRects();

  try {
    const res = await invoke('list_session_threads');
    if (!isThreadPopoverOpen || loadSeq !== threadPopoverLoadSeq) return;
    const status = res && typeof res.status === 'string' ? res.status : 'error';
    const threads = res && Array.isArray(res.threads) ? res.threads : [];
    const sidebarEmpty = Boolean(res && res.sidebarEmpty);
    if (status === 'logged_out') {
      setThreadPopoverStatus('未ログイン状態です。セッション画面からログインしてください。', true);
      return;
    }
    if (status === 'unsupported') {
      setThreadPopoverStatus('現在のセッションではスレッド一覧取得に対応していません。', true);
      return;
    }
    if (status === 'empty' || threads.length === 0) {
      setThreadPopoverStatus('スレッド一覧を取得できませんでした（サイドバーを開くと表示される場合があります）。', false);
      return;
    }
    if (sidebarEmpty) {
      setThreadPopoverStatus('他のスレッドはサイドバーを開くと表示される場合があります。', false);
    } else {
      setThreadPopoverStatus('', false);
    }
    renderThreadPopoverItems(threads);
    scheduleSyncMascotHitRects();
  } catch (_) {
    if (!isThreadPopoverOpen || loadSeq !== threadPopoverLoadSeq) return;
    setThreadPopoverStatus('スレッド一覧の取得に失敗しました。', true);
  }
}

if (avatarThreadBadgeEl) {
  avatarThreadBadgeEl.addEventListener('pointerdown', (e) => {
    threadBadgePointerDownPos = { x: e.clientX, y: e.clientY };
  });
  avatarThreadBadgeEl.addEventListener('click', (e) => {
    e.stopPropagation();
    if (threadBadgePointerDownPos) {
      const dx = Math.abs(e.clientX - threadBadgePointerDownPos.x);
      const dy = Math.abs(e.clientY - threadBadgePointerDownPos.y);
      threadBadgePointerDownPos = null;
      if (dx > 5 || dy > 5) return;
    }
    openThreadPopover();
  });
  avatarThreadBadgeEl.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      e.stopPropagation();
      openThreadPopover();
    }
  });
}

if (btnThreadPopoverClose) {
  btnThreadPopoverClose.addEventListener('click', (e) => {
    e.stopPropagation();
    closeThreadPopover();
  });
}

document.addEventListener('click', (e) => {
  if (!isThreadPopoverOpen || !mascotThreadPopoverEl) return;
  if (mascotThreadPopoverEl.contains(e.target)) return;
  if (avatarThreadBadgeEl && avatarThreadBadgeEl.contains(e.target)) return;
  closeThreadPopover();
});

window.addEventListener('keydown', (e) => {
  if (!isThreadPopoverOpen) return;
  if (e.isComposing || e.keyCode === 229) return;
  if (e.key === 'Escape') {
    e.preventDefault();
    e.stopPropagation();
    closeThreadPopover();
  }
});

window.addEventListener('blur', () => {
  if (isThreadPopoverOpen) {
    closeThreadPopover();
  }
});

function clearAvatarThreadBadgeHighlight() {
  if (threadBadgeHighlightTimer) {
    clearTimeout(threadBadgeHighlightTimer);
    threadBadgeHighlightTimer = null;
  }
  if (avatarThreadBadgeEl) {
    avatarThreadBadgeEl.classList.remove('is-highlighted');
  }
}

function triggerAvatarThreadBadgeHighlight() {
  if (!avatarThreadBadgeEl) return;
  clearAvatarThreadBadgeHighlight();
  void avatarThreadBadgeEl.offsetWidth;
  avatarThreadBadgeEl.classList.add('is-highlighted');
  threadBadgeHighlightTimer = setTimeout(() => {
    threadBadgeHighlightTimer = null;
    if (avatarThreadBadgeEl) {
      avatarThreadBadgeEl.classList.remove('is-highlighted');
    }
  }, THREAD_BADGE_HIGHLIGHT_MS);
}

function updateCurrentChatTitle(rawTitle) {
  const prevTitle = currentChatTitle;
  const nextTitle = normalizeChatTitleText(rawTitle);
  if (nextTitle === prevTitle) {
    syncMascotChatNameDisplays();
    return;
  }
  currentChatTitle = nextTitle;
  // 吹き出し側のスナップショット (bubbleSnapshotChatTitle) は上書きせず、入力バー側のみリアルタイム追随させる
  syncMascotChatNameDisplays();

  // 初回同期および null からの復帰、セッション前面時は光らせず、待機中に別の名前に変わった瞬間だけ約 1.2 秒ハイライト (Issue #136)
  const isSessionForeground = isSessionVisible && isSessionFocused;
  if (!isSessionForeground && prevTitle !== null && nextTitle !== null && prevTitle !== nextTitle) {
    triggerAvatarThreadBadgeHighlight();
  }
}

function applyMascotBubbleAppearance(kind) {
  const resolvedKind = (kind === 'quote' || kind === 'update') ? kind : 'message';
  currentBubbleKind = resolvedKind;
  if (mascotBubble) {
    mascotBubble.classList.toggle('is-quote', resolvedKind === 'quote');
    mascotBubble.classList.toggle('is-update', resolvedKind === 'update');
    mascotBubble.title = resolvedKind === 'update'
      ? 'クリックで配布ページを開く'
      : 'クリックで通常画面を開く';
  }
  if (mascotBubbleTitle) {
    if (resolvedKind === 'update') {
      mascotBubbleTitle.textContent = '🔔 アップデート';
    } else if (resolvedKind === 'quote') {
      mascotBubbleTitle.textContent = '💭 ひとりごと';
    } else {
      mascotBubbleTitle.textContent = getProviderDisplayName();
    }
  }
  syncMascotChatNameDisplays();
}

function playLupinTyping(text, options = [], meta = {}) {
  if (!mascotBubble || !mascotBubbleText) return;
  const rawCleanedText = cleanMascotMessageText(text);
  if (!rawCleanedText) return;
  // 吹き出し表示テキストからは [happy] 等の感情タグを除去し、TTS 経路へは生テキストを渡して解釈させる (Issue #100)
  const cleanedText = stripMascotEmotionTagsForDisplay(rawCleanedText) || rawCleanedText;

  const kind = (meta && meta.kind) ? meta.kind : 'message';
  if (kind === 'quote' && currentBubbleKind === 'update' && mascotBubble && !mascotBubble.classList.contains('hidden')) {
    return;
  }

  closeMascotInput();
  const prevKind = currentBubbleKind;
  applyMascotBubbleAppearance(kind);
  currentUpdateBubbleVersion = kind === 'update' ? (meta.updateVersion || null) : null;
  updateMascotBubbleDirection();

  // シームレス追記判定 (ストリーミング途中で更新された場合のチラつき・読み直し防止):
  // もし吹き出しが現在表示中（またはタイピング中）で、
  // 新しいテキストが現在のタイピング対象または表示中テキストの「続き（前方一致）」である場合は、
  // 吹き出しを消去・リセットせず、目標テキストを更新して後ろにそのままタイピングを継続する！
  const currentShown = mascotBubbleText.textContent || '';
  const isCurrentlyActive = !mascotBubble.classList.contains('hidden');

  if (kind !== 'quote' && isCurrentlyActive && prevKind === kind && (
    (currentTypingTargetText && cleanedText.startsWith(currentTypingTargetText) && cleanedText.length >= currentTypingTargetText.length) ||
    (currentShown && cleanedText.startsWith(currentShown) && cleanedText.length >= currentShown.length)
  )) {
    if (kind === 'message' && !bubbleSnapshotChatTitle && currentChatTitle) {
      bubbleSnapshotChatTitle = currentChatTitle;
      syncMascotChatNameDisplays();
    }
    currentTypingTargetText = cleanedText;
    currentTypingOptions = Array.isArray(options) ? options : [];

    // 確定時トリガー指定があれば短文返信を読み上げ (Issue #72)
    if (meta && meta.speakOnCommit) {
      speakBubbleText(rawCleanedText, kind, { committedByTimer: Boolean(meta.committedByTimer) });
    }

    // 前のタイピングが既に完了してフェードアウト待ちに入っていた場合はタイピングタイマーを再開
    if (!typingTimer && currentTypingIdx < cleanedText.length) {
      if (autoHideTimer) {
        clearTimeout(autoHideTimer);
        autoHideTimer = null;
      }
      mascotBubbleCursor.classList.remove('hidden');
      if (mascotBubbleOptions) mascotBubbleOptions.classList.add('hidden');
      startTypingLoop(cleanedText);
    }
    return;
  }

  // まったく新しい別メッセージの場合は初期化して開始
  bubbleSnapshotChatTitle = (kind === 'message') ? currentChatTitle : null;
  syncMascotChatNameDisplays();
  if (typingTimer) {
    clearInterval(typingTimer);
    typingTimer = null;
  }
  if (autoHideTimer) {
    clearTimeout(autoHideTimer);
    autoHideTimer = null;
  }
  deferredAutoHidePending = false;

  currentTypingTargetText = cleanedText;
  currentTypingIdx = 0;
  currentTypingOptions = Array.isArray(options) ? options : [];
  mascotBubbleText.textContent = '';
  if (mascotBubbleText.parentElement) {
    mascotBubbleText.parentElement.scrollTop = 0;
  }
  if (mascotBubbleOptions) {
    mascotBubbleOptions.innerHTML = '';
    mascotBubbleOptions.classList.add('hidden');
  }
  mascotBubbleCursor.classList.remove('hidden');
  mascotBubble.classList.remove('hidden');
  scheduleSyncMascotHitRects();

  // ひとりごと（quote）および明示的確定トリガー時は非同期でTTS読み上げ (Issue #72, #74)
  if (!(meta && meta.skipTts) && (kind === 'quote' || (meta && meta.speakOnCommit))) {
    speakBubbleText(rawCleanedText, kind, { committedByTimer: Boolean(meta && meta.committedByTimer) });
  } else if (meta && meta.skipTts && kind === 'message' && pluginSettings?.tts?.enabled === true) {
    setMascotTtsStatus('preparing', '準備中…', '返信の確定を待機中…');
  } else {
    setMascotTtsStatus('idle');
  }

  startTypingLoop(cleanedText);
}

function flushPendingUpdateBubble(delayMs = 300) {
  if (!pendingUpdateBubbleVersion) return;
  const nextVer = pendingUpdateBubbleVersion;
  pendingUpdateBubbleVersion = null;
  setTimeout(() => {
    if (currentUpdateInfo && currentUpdateInfo.notify_enabled === false) return;
    if (!document.body.classList.contains('mode-mascot') || isSessionVisible) {
      pendingUpdateBubbleVersion = nextVer;
      return;
    }
    if (mascotInputBar && !mascotInputBar.classList.contains('hidden')) {
      pendingUpdateBubbleVersion = nextVer;
      return;
    }
    if (mascotBubble && !mascotBubble.classList.contains('hidden')) {
      if (currentBubbleKind === 'message') {
        pendingUpdateBubbleVersion = nextVer;
      }
      return;
    }
    showUpdateNotificationBubble(nextVer);
  }, delayMs);
}

function hideMascotBubble() {
  stopTtsPlayback();
  if (typingTimer) {
    clearInterval(typingTimer);
    typingTimer = null;
  }
  if (autoHideTimer) {
    clearTimeout(autoHideTimer);
    autoHideTimer = null;
  }
  deferredAutoHidePending = false;
  currentBubbleKind = 'message';
  currentUpdateBubbleVersion = null;
  bubbleSnapshotChatTitle = null;
  if (mascotBubble) {
    mascotBubble.classList.add('hidden');
    mascotBubble.classList.remove('is-quote', 'is-update');
    mascotBubble.title = 'クリックで通常画面を開く';
  }
  if (mascotBubbleTitle) {
    mascotBubbleTitle.textContent = getProviderDisplayName();
  }
  syncMascotChatNameDisplays();
  if (mascotBubbleOptions) {
    mascotBubbleOptions.classList.add('hidden');
    mascotBubbleOptions.innerHTML = '';
  }
  currentTypingOptions = [];
  scheduleSyncMascotHitRects();
  flushPendingUpdateBubble(300);
}

// ==========================================
// アップデート通知制御 (Issue #70)
// ==========================================
function applyUpdateBadgeState(info) {
  if (!info || typeof info !== 'object') return;
  currentUpdateInfo = info;

  if (avatarUpdateBadgeEl) {
    if (info.show_badge && info.latest_version) {
      const ver = String(info.latest_version).replace(/^v/i, '');
      avatarUpdateBadgeEl.textContent = '↑';
      avatarUpdateBadgeEl.title = `新しいバージョン v${ver} があります（クリックで配布ページを開く）`;
      avatarUpdateBadgeEl.classList.remove('hidden');
    } else {
      avatarUpdateBadgeEl.classList.add('hidden');
    }
  }
  scheduleSyncMascotHitRects();
}

function sendUpdateNotificationAction(action, version) {
  return Promise.resolve(
    invoke('handle_update_notification_action', {
      action,
      version: version || null,
    })
  )
    .then((res) => {
      if (res && typeof res === 'object' && 'show_badge' in res) {
        applyUpdateBadgeState(res);
      }
      return res;
    })
    .catch(() => null);
}

function showUpdateNotificationBubble(version) {
  const ver = String(version || '').replace(/^v/i, '').trim();
  if (!ver) return;

  sendUpdateNotificationAction('shown', ver);

  playLupinTyping(`新しいバージョン v${ver} が出てるよ！`, [], {
    kind: 'update',
    updateVersion: ver,
  });
}

async function checkForAppUpdate(forceCheck = false) {
  if (isCheckingAppUpdate) return null;
  isCheckingAppUpdate = true;
  try {
    const info = await invoke('check_for_app_update', { forceCheck });
    if (!info || typeof info !== 'object') return null;

    applyUpdateBadgeState(info);

    if (info.show_bubble && info.latest_version) {
      const ver = String(info.latest_version).replace(/^v/i, '').trim();
      if (ver) {
        const isBubbleVisible = !!(mascotBubble && !mascotBubble.classList.contains('hidden'));
        if (isBubbleVisible && currentBubbleKind === 'update' && currentUpdateBubbleVersion === ver) {
          // 既に同一バージョンの通知吹き出しを表示中の場合は再描画しない
        } else if (isBubbleVisible && currentBubbleKind === 'message') {
          pendingUpdateBubbleVersion = ver;
        } else if (
          !document.body.classList.contains('mode-mascot') ||
          isSessionVisible ||
          (mascotInputBar && !mascotInputBar.classList.contains('hidden'))
        ) {
          pendingUpdateBubbleVersion = ver;
        } else {
          showUpdateNotificationBubble(ver);
        }
      }
    }
    return info;
  } catch (err) {
    console.warn('checkForAppUpdate error:', err);
    return null;
  } finally {
    isCheckingAppUpdate = false;
  }
}

// ==========================================
// マスコット クイック1行ミニ入力バー (Issue #27) ＋ おまかせショートカット (Issue #68, #102)
// ==========================================
const MASCOT_QUICK_SHORTCUTS_BY_PROVIDER = {
  muse: [
    {
      id: 'organize-memory',
      label: '物忘れが多いから改善して',
      tooltip: 'Museの覚えたことが古くなったり、思い違いが増えてきたと感じたら',
      prompt: '私のメモリ（MEMORY.md）を棚卸しして。重複や古くなった情報があれば整理して、圧縮できそうな項目があれば提案して。',
    },
    {
      id: 'reset-chat',
      label: '会話を仕切り直して',
      tooltip: '会話が長くなって重く感じたら。要約して新しいチャットへ引き継ぎます',
      prompt: 'この会話が長くなってきたので、ここまでの内容を要約して引き継ぎメモを作って。新しいチャットでも続けられる形にして。',
    },
    {
      id: 'how-to-use',
      label: '便利な使い方を教えて',
      tooltip: 'まだ知らない便利な使い方を教えてほしいときに',
      prompt: 'Muse の便利な使い方を、初心者向けに3つだけ教えて。私の使い方に合いそうなものから。',
    },
    {
      id: 'daily-summary',
      label: '今日のことをまとめて',
      tooltip: '一日の終わりに、今日のやりとりを振り返りたいときに',
      prompt: '今日、私がやったこと・話したことを振り返って、短くまとめて。',
    },
  ],
  gemini: [
    {
      id: 'organize-context',
      label: 'ここまでの前提を整理して',
      tooltip: '会話の前提や条件が散らかってきたと感じたら',
      prompt: 'ここまでの会話で決まった前提・ルール・決定事項を箇条書きで整理して、抜け漏れがあれば教えて。',
    },
    {
      id: 'reset-chat',
      label: '会話を仕切り直して',
      tooltip: '会話が長くなって重く感じたら。要約して新しいチャットへ引き継ぎます',
      prompt: 'この会話が長くなってきたので、ここまでの内容を要約して引き継ぎメモを作って。新しいチャットでも続けられる形にして。',
    },
    {
      id: 'how-to-use',
      label: '便利な使い方を教えて',
      tooltip: 'まだ知らない便利な使い方を教えてほしいときに',
      prompt: 'Gemini の便利な使い方を、初心者向けに3つだけ教えて。私の使い方に合いそうなものから。',
    },
    {
      id: 'thread-summary',
      label: 'この会話をまとめて',
      tooltip: 'ここまでのやりとりの要点を短く振り返りたいときに',
      prompt: 'この会話で話したこと・決まったことを、要点だけ短くまとめて。',
    },
  ],
};

function getActiveQuickShortcuts() {
  const key = (activeProviderInfo && activeProviderInfo.key) || 'muse';
  return MASCOT_QUICK_SHORTCUTS_BY_PROVIDER[key] || MASCOT_QUICK_SHORTCUTS_BY_PROVIDER.muse;
}

function getDefaultShortcutNote() {
  if (activeProviderInfo?.capabilities?.supports_usage_limit === false) {
    return '押すと入力欄に入ります（手動送信・Enter で送信）';
  }
  return '押すと入力欄に入ります（送信で1ターン消費）';
}

function getSelectedShortcutNote() {
  if (activeProviderInfo?.capabilities?.supports_usage_limit === false) {
    return '確認して Enter で送信できます（手動送信）';
  }
  return '確認して Enter で送信できます（1ターン消費）';
}

let activeShortcutPrompt = '';

function resetMascotShortcutSelection() {
  activeShortcutPrompt = '';
  if (mascotShortcutChips) {
    mascotShortcutChips.querySelectorAll('.mascot-shortcut-chip.active').forEach((btn) => {
      btn.classList.remove('active');
    });
  }
  if (mascotShortcutNote) {
    mascotShortcutNote.textContent = getDefaultShortcutNote();
    mascotShortcutNote.classList.remove('is-selected');
  }
}

function applyMascotShortcut(item, chipEl) {
  if (!mascotInputField) return;
  resetMascotShortcutSelection();
  activeShortcutPrompt = item.prompt;
  if (chipEl) {
    chipEl.classList.add('active');
  }
  mascotInputField.value = item.prompt;
  if (mascotShortcutNote) {
    mascotShortcutNote.textContent = getSelectedShortcutNote();
    mascotShortcutNote.classList.add('is-selected');
  }
  playTouchReactionSound();
  scheduleSyncMascotHitRects();
  mascotInputField.focus();
  try {
    const len = mascotInputField.value.length;
    mascotInputField.setSelectionRange(len, len);
  } catch (_) {}
}

function renderMascotShortcuts() {
  if (!mascotShortcutChips) return;
  mascotShortcutChips.innerHTML = '';
  getActiveQuickShortcuts().forEach((item) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'mascot-shortcut-chip';
    btn.dataset.shortcutId = item.id;
    btn.textContent = item.label;
    btn.title = item.tooltip || item.prompt;
    btn.addEventListener('pointerdown', (e) => e.stopPropagation());
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      applyMascotShortcut(item, btn);
    });
    mascotShortcutChips.appendChild(btn);
  });
  if (mascotShortcutNote && !activeShortcutPrompt) {
    mascotShortcutNote.textContent = getDefaultShortcutNote();
  }
}

function openMascotInput(options = {}) {
  if (!mascotInputBar || !mascotInputField) return;
  const initialText = typeof options?.initialText === 'string' ? options.initialText : '';
  getAudioContext();
  hideMascotBubble();
  updateMascotBubbleDirection();
  if (mascotShortcutChips && mascotShortcutChips.children.length === 0) {
    renderMascotShortcuts();
  }
  resetMascotShortcutSelection();
  clearMascotSttStatus();
  syncMascotSttMicVisibility();
  syncMascotChatNameDisplays();
  mascotInputBar.classList.remove('hidden');
  mascotInputField.value = initialText;
  mascotInputField.focus();
  if (typeof mascotInputField.setSelectionRange === 'function') {
    mascotInputField.setSelectionRange(initialText.length, initialText.length);
  }
  scheduleSyncMascotHitRects();
  playTouchReactionSound();
  // Issue #120: 入力バー展開時にセッション状態・最新チャット名を非同期で即時再同期
  Promise.resolve(updateSessionStatus()).catch(() => {});
  Promise.resolve(syncAvatarStateWithMuse()).catch(() => {});
  setTimeout(() => {
    if (!mascotInputBar || mascotInputBar.classList.contains('hidden')) return;
    const wasFocused = document.activeElement === mascotInputField;
    mascotInputField.focus();
    if (!wasFocused && typeof mascotInputField.setSelectionRange === 'function') {
      const len = mascotInputField.value.length;
      mascotInputField.setSelectionRange(len, len);
    }
  }, 60);
}

function closeMascotInput() {
  cancelMascotSttRecording();
  clearMascotSttStatus();
  if (mascotInputField) {
    mascotInputField.blur();
    mascotInputField.value = '';
  }
  resetMascotShortcutSelection();
  if (!mascotInputBar) return;
  mascotInputBar.classList.add('hidden');
  scheduleSyncMascotHitRects();
  try {
    window.focus();
  } catch (_) {}
  // Issue #120: 入力バー展開中に保留されたマスコット起点の返信があれば閉じた瞬間に即時表示＆TTS再生
  if (deferredMascotReply && canDisplayAssistantBubbleNow()) {
    const pending = deferredMascotReply;
    deferredMascotReply = null;
    lastSeenAssistantText = pending.text;
    lastCommittedAssistantText = pending.text;
    clearMascotOriginatedReplyPending();
    playLupinTyping(pending.text, [], {
      speakOnCommit: true,
      committedByTimer: pending.committedByTimer,
    });
    return;
  }
  flushPendingUpdateBubble(300);
}

// ==========================================
// 音声入力（外部 STT ブリッジ連携）制御 (Issue #84)
// ==========================================
function formatSttSeconds(sec) {
  const s = Math.max(0, Math.floor(Number(sec) || 0));
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return `${m}:${String(rem).padStart(2, '0')}`;
}

function setMascotSttStatus(text, kind = 'info', autoHideMs = 0) {
  if (sttStatusClearTimer) {
    clearTimeout(sttStatusClearTimer);
    sttStatusClearTimer = null;
  }
  if (!mascotSttStatus) return;
  if (!text) {
    mascotSttStatus.textContent = '';
    mascotSttStatus.className = 'mascot-stt-status hidden';
    scheduleSyncMascotHitRects();
    return;
  }
  mascotSttStatus.textContent = text;
  mascotSttStatus.className = `mascot-stt-status is-${kind}`;
  scheduleSyncMascotHitRects();
  if (autoHideMs > 0) {
    sttStatusClearTimer = setTimeout(() => {
      clearMascotSttStatus();
    }, autoHideMs);
  }
}

function clearMascotSttStatus() {
  setMascotSttStatus('', 'info', 0);
}

function getSttRecordingMode() {
  return pluginSettings?.stt?.recording_mode === 'ptt' ? 'ptt' : 'toggle';
}

function getSttPttKeyCode() {
  const sttAudio = window.MascotSttAudio;
  const raw = pluginSettings?.stt?.ptt_key;
  if (sttAudio && typeof sttAudio.isAllowedPttKeyCode === 'function') {
    return sttAudio.isAllowedPttKeyCode(raw) ? raw.trim() : sttAudio.DEFAULT_PTT_KEY;
  }
  return (typeof raw === 'string' && raw.trim()) ? raw.trim() : 'ControlRight';
}

function getSttPttKeyLabel() {
  const code = getSttPttKeyCode();
  const sttAudio = window.MascotSttAudio;
  if (sttAudio && typeof sttAudio.formatPttKeyLabel === 'function') {
    return sttAudio.formatPttKeyLabel(code);
  }
  return code;
}

function getSttRecordingHintText() {
  const isPtt = getSttRecordingMode() === 'ptt';
  const silenceAuto = pluginSettings?.stt?.silence_auto_stop === true;
  if (isPtt) {
    return silenceAuto ? '離す／無音で自動認識' : '離すと停止・認識';
  }
  return silenceAuto ? '無音で自動停止／押して停止' : 'もう一度押すと停止・認識';
}

function syncMascotSttMicVisibility() {
  if (!btnMascotInputMic) return;
  const enabled = !!(pluginSettings && pluginSettings.stt && pluginSettings.stt.enabled);
  if (enabled) {
    btnMascotInputMic.classList.remove('hidden');
    updateMascotMicButtonVisual();
  } else {
    cancelMascotSttRecording();
    clearMascotSttStatus();
    btnMascotInputMic.classList.add('hidden');
  }
  scheduleSyncMascotHitRects();
}

function updateMascotMicButtonVisual() {
  if (!btnMascotInputMic) return;
  const isPtt = getSttRecordingMode() === 'ptt';
  const pttLabel = getSttPttKeyLabel();
  const modeLabel = isPtt ? 'PTT' : 'トグル';
  btnMascotInputMic.classList.remove('is-recording', 'is-transcribing');
  btnMascotInputMic.classList.toggle('is-mode-ptt', isPtt);
  btnMascotInputMic.dataset.recordingMode = isPtt ? 'ptt' : 'toggle';
  if (mascotMicModeBadge) {
    mascotMicModeBadge.textContent = modeLabel;
  }
  const setMicGlyph = (glyph) => {
    if (mascotMicIcon) {
      mascotMicIcon.textContent = glyph;
    } else {
      btnMascotInputMic.textContent = glyph;
    }
  };
  if (isSttRecording) {
    btnMascotInputMic.classList.add('is-recording');
    setMicGlyph('⏹');
    btnMascotInputMic.title = isPtt
      ? `音声入力 [${modeLabel}]：離すと録音を停止して認識します`
      : `音声入力 [${modeLabel}]：クリックで録音を停止して認識する`;
    btnMascotInputMic.disabled = false;
  } else if (isSttTranscribing) {
    btnMascotInputMic.classList.add('is-transcribing');
    setMicGlyph('⏳');
    btnMascotInputMic.title = '音声を認識中...';
    btnMascotInputMic.disabled = true;
  } else {
    setMicGlyph('🎤');
    btnMascotInputMic.title = isPtt
      ? `音声入力 [${modeLabel}]（ボタン または ${pttLabel} を押している間だけ録音・右クリックでトグルへ切替）`
      : `音声入力 [${modeLabel}]（クリックで録音開始／停止・長押しまたは右クリックでPTTへ切替）`;
    btnMascotInputMic.disabled = false;
  }
}

function cleanupMicLongPress() {
  if (micLongPressTimer) {
    clearTimeout(micLongPressTimer);
    micLongPressTimer = null;
  }
  if (typeof micLongPressCleanup === 'function') {
    micLongPressCleanup();
    micLongPressCleanup = null;
  }
}

async function toggleSttRecordingMode() {
  if (!(pluginSettings?.stt?.enabled)) return false;
  if (isSttRecording || isSttStarting || isSttTranscribing || isSttModeSwitching) return false;

  isSttModeSwitching = true;
  const prevMode = getSttRecordingMode();
  const nextMode = prevMode === 'ptt' ? 'toggle' : 'ptt';
  const nextLabel = nextMode === 'ptt' ? 'PTT（押している間だけ録音）' : 'トグル（クリックで開始／停止）';

  if (!pluginSettings.stt) pluginSettings.stt = {};
  pluginSettings.stt.recording_mode = nextMode;
  updateMascotMicButtonVisual();

  try {
    let latestConfigs = null;
    try {
      latestConfigs = await invoke('get_plugin_configs');
    } catch (_) {}

    const baseSetting = (latestConfigs && latestConfigs.setting && typeof latestConfigs.setting === 'object')
      ? { ...latestConfigs.setting }
      : { ...(pluginSettings || {}) };
    const baseStt = (baseSetting.stt && typeof baseSetting.stt === 'object')
      ? { ...baseSetting.stt }
      : { ...(pluginSettings.stt || {}) };
    baseStt.recording_mode = nextMode;
    baseSetting.stt = baseStt;

    const latestQuotes = (latestConfigs && latestConfigs.quotes && typeof latestConfigs.quotes === 'object')
      ? latestConfigs.quotes
      : {};

    await invoke('save_plugin_configs', {
      setting: baseSetting,
      quotes: latestQuotes,
    });
    pluginSettings = baseSetting;
    updateMascotMicButtonVisual();
    setMascotSttStatus(`🎙️ 録音方式を「${nextLabel}」に切り替えました`, 'info', 2800);
    playTouchReactionSound();
    return true;
  } catch (err) {
    if (!pluginSettings.stt) pluginSettings.stt = {};
    pluginSettings.stt.recording_mode = prevMode;
    updateMascotMicButtonVisual();
    const msg = (err && err.message) ? err.message : String(err);
    setMascotSttStatus(`録音方式の保存に失敗しました: ${msg}`, 'error', 4000);
    return false;
  } finally {
    isSttModeSwitching = false;
  }
}

function cleanupPttListeners() {
  if (typeof pttReleaseCleanup === 'function') {
    pttReleaseCleanup();
    pttReleaseCleanup = null;
  }
}

function cancelMascotSttRecording() {
  cleanupMicLongPress();
  cleanupPttListeners();
  isKeyboardPttActive = false;
  isSttRecording = false;
  isSttStarting = false;
  isSttTranscribing = false;
  pttReleaseRequested = false;
  if (sttRecorder) {
    try { sttRecorder.cancel(); } catch (_) {}
  }
  Promise.resolve(invoke('release_stt_recording_lock')).catch(() => {});
  updateMascotMicButtonVisual();
}

async function startMascotSttRecording() {
  if (!(pluginSettings?.stt?.enabled)) return false;
  if (isSttRecording || isSttStarting || isSttTranscribing) return false;

  const sttAudio = window.MascotSttAudio;
  if (!sttAudio || typeof sttAudio.createMicRecorder !== 'function') {
    setMascotSttStatus('音声録音モジュールの読み込みに失敗しました', 'error', 5000);
    return false;
  }

  // Stage 2: マルチマスコット間の STT 録音排他（他マスコット録音中ならブロック通知）
  try {
    await invoke('acquire_stt_recording_lock');
  } catch (lockErr) {
    const lockMsg = (lockErr && lockErr.message) ? lockErr.message : String(lockErr);
    setMascotSttStatus(
      lockMsg || 'もう片方のマスコットが音声入力中です（終了後にもう一度お試しください）',
      'error',
      5000
    );
    return false;
  }

  const sttCfg = pluginSettings.stt || {};
  const silenceAutoStop = sttCfg.silence_auto_stop === true;
  sttRecorder = sttAudio.createMicRecorder({
    silenceAutoStop,
    silenceDurationMs: 1800,
    onAutoStop: () => {
      if (isSttRecording && !isSttTranscribing) {
        stopAndTranscribeMascotStt('silence');
      }
    },
    onTick: (sec) => {
      if (isSttRecording) {
        setMascotSttStatus(`● 録音中 ${formatSttSeconds(sec)}（${getSttRecordingHintText()}）`, 'recording', 0);
      }
    }
  });

  try {
    isSttStarting = true;
    isSttRecording = true;
    pttReleaseRequested = false;
    updateMascotMicButtonVisual();
    setMascotSttStatus(`● 録音中 0:00（${getSttRecordingHintText()}）`, 'recording', 0);
    await sttRecorder.start();
    isSttStarting = false;
    if (pttReleaseRequested && isSttRecording) {
      pttReleaseRequested = false;
      await stopAndTranscribeMascotStt('ptt_release');
    }
    return true;
  } catch (err) {
    isSttStarting = false;
    isSttRecording = false;
    pttReleaseRequested = false;
    cleanupPttListeners();
    Promise.resolve(invoke('release_stt_recording_lock')).catch(() => {});
    updateMascotMicButtonVisual();
    const msg = (err && err.message) ? err.message : String(err);
    setMascotSttStatus(`マイクを開始できませんでした: ${msg}`, 'error', 6000);
    return false;
  }
}

async function stopAndTranscribeMascotStt(triggerReason = 'manual') {
  cleanupPttListeners();
  if (isSttStarting) {
    pttReleaseRequested = true;
    return;
  }
  if (!isSttRecording || isSttTranscribing || !sttRecorder) return;

  isSttRecording = false;
  isSttTranscribing = true;
  updateMascotMicButtonVisual();
  const loadingText = triggerReason === 'silence'
    ? '⏳ 無音を検知し認識中...'
    : '⏳ 音声を認識中...';
  setMascotSttStatus(loadingText, 'transcribing', 0);

  try {
    const recorded = await sttRecorder.stop();
    const sttCfg = pluginSettings.stt || {};
    const res = await invoke('transcribe_stt_audio', {
      wavBase64: recorded.wavBase64,
      endpointUrl: sttCfg.endpoint_url || STT_DEFAULT_ENDPOINT_URL,
      timeoutSec: Number(sttCfg.timeout_sec) || 30
    });
    const recognizedText = (res && typeof res.text === 'string') ? res.text.trim() : '';
    if (!recognizedText) {
      setMascotSttStatus('音声を認識できませんでした。もう一度お試しください。', 'error', 5000);
      return;
    }
    if (mascotInputField) {
      const current = mascotInputField.value.trim();
      mascotInputField.value = current ? `${current} ${recognizedText}` : recognizedText;
      mascotInputField.focus();
    }
    if (sttCfg.auto_send === true) {
      clearMascotSttStatus();
      await sendMascotQuickMessage();
    } else {
      setMascotSttStatus('認識完了：内容を確認して Enter で送信できます', 'success', 4000);
    }
  } catch (err) {
    const msg = (err && err.message) ? err.message : String(err);
    if (getSttRecordingMode() === 'ptt' && msg.includes('音声データを取得できませんでした')) {
      setMascotSttStatus(
        `PTT モードです：ボタンまたは ${getSttPttKeyLabel()} を押したまま話して離してください`,
        'error',
        5000
      );
    } else {
      setMascotSttStatus(`音声認識エラー: ${msg}`, 'error', 6000);
    }
  } finally {
    isKeyboardPttActive = false;
    isSttTranscribing = false;
    Promise.resolve(invoke('release_stt_recording_lock')).catch(() => {});
    updateMascotMicButtonVisual();
  }
}

async function toggleMascotSttRecording() {
  if (!(pluginSettings?.stt?.enabled)) return;
  if (isSttTranscribing) return;
  if (!isSttRecording && !isSttStarting) {
    await startMascotSttRecording();
  } else {
    await stopAndTranscribeMascotStt('toggle');
  }
}

function toggleMascotInput() {
  if (!mascotInputBar) return;
  if (mascotInputBar.classList.contains('hidden')) {
    openMascotInput();
  } else {
    closeMascotInput();
  }
}

async function sendMascotQuickMessage() {
  if (isSendingMessage) return;
  if (!mascotInputField) return;
  const text = mascotInputField.value.trim();
  if (!text) return;

  isSendingMessage = true;
  closeMascotInput();
  recordInteraction();
  setAvatarState('working');

  // Issue #35: 送信時の「考え中…」ポップアップは非表示（返答受信まで非表示を維持）
  hideMascotBubble();

  try {
    if (liveQuotesPrevChatUrl) {
      isWakingForLiveQuotes = false;
      await restoreSessionUrlAfterWake();
    }
    // Issue #106 シグナル1: 新規チャット（履歴0件）からの1発目送信時は初回ロード済み扱いへ確定
    markEmptyChatBaselineIfUnset();
    markMascotOriginatedReplyPending();
    await invoke('send_chat_message', { text });
    startManualDeliveryMonitor();
  } catch (err) {
    clearMascotOriginatedReplyPending();
    console.error('sendMascotQuickMessage error:', err);
    playLupinTyping('送信エラー: ' + err);
    setAvatarState('idle');
  } finally {
    try {
      window.focus();
    } catch (_) {}
    setTimeout(() => { isSendingMessage = false; }, 800);
    // 返答受信のため、段階的に再取得
    setTimeout(loadChatMessages, 800);
    setTimeout(loadChatMessages, 1800);
    setTimeout(loadChatMessages, 3000);
    setTimeout(loadChatMessages, 4500);
    setTimeout(loadChatMessages, 6500);
    setTimeout(loadChatMessages, 9000);
    setTimeout(loadChatMessages, 12000);
  }
}

// 未読バッジ表示制御 (Issue #20)
function updateUnreadBadge() {
  if (!unreadBadgeEl) return;
  if (unreadCount > 0) {
    unreadBadgeEl.textContent = unreadCount > 9 ? '9+' : String(unreadCount);
    unreadBadgeEl.title = `未読メッセージが ${unreadCount} 件あります（クリックで開く）`;
    unreadBadgeEl.classList.remove('hidden');
    unreadBadgeEl.style.display = 'flex';
  } else {
    unreadBadgeEl.textContent = '';
    unreadBadgeEl.classList.add('hidden');
    unreadBadgeEl.style.display = 'none';
  }
}

function clearUnreadBadge() {
  unreadCount = 0;
  updateUnreadBadge();
}

// Muse のストリーミング返信がすべて完了した瞬間に確定表示するコミット関数
let lastCommittedAssistantText = null;

// ==========================================
// 手動送信（クイック入力・選択肢返信）の配信滞留・未確認監視 (Issue #113)
// ==========================================
const MANUAL_DELIVERY_EARLY_WARN_MS = 18000;
const MANUAL_DELIVERY_STALL_FAIL_MS = 60000;
const MANUAL_DELIVERY_POLL_INTERVAL_MS = 5000;
let manualDeliveryMonitorTimer = null;
let manualDeliveryMonitorState = null;

function isBusyAvatarStateValue(state) {
  return state === 'working' || state === 'making_something' || state === 'thinking' || state === 'waking';
}

/**
 * 手動送信後の配信滞留・未確認状態を判定する純粋関数 (Issue #113)
 * @returns {{ action: 'continue'|'stop'|'warn'|'fail', code?: string, message?: string }}
 */
function evaluateManualDeliveryState(monitorState, snapshot, nowMs) {
  if (!monitorState || !snapshot) return { action: 'continue' };

  const elapsedMs = Math.max(0, nowMs - monitorState.sentAt);
  const status = String(snapshot.delivery_status || 'ok').toLowerCase();
  const lastUserIdx = Number(snapshot.last_user_index ?? -1);
  const lastAsstIdx = Number(snapshot.last_assistant_index ?? -1);
  const avatarState = String(snapshot.avatar_state || 'idle');

  // 新着返信がすでに末尾へ到達した、またはベースライン本文が変化した -> 正常終了
  if (snapshot.assistant_changed) {
    return { action: 'stop' };
  }

  // 一度でも生成中を観測したら「生成未開始滞留」は発火させない（長考誤爆防止）
  if (isBusyAvatarStateValue(avatarState)) {
    monitorState.observedGenerating = true;
    return { action: 'continue' };
  }

  // 末尾がユーザーメッセージのときのみ配信ステータス・滞留を評価
  if (lastUserIdx > lastAsstIdx) {
    if (status === 'unconfirmed' || status === 'failed') {
      return {
        action: 'fail',
        code: 'DELIVERY_UNCONFIRMED',
        message: '送信の配信が確認できませんでした。セッション画面を確認してください。'
      };
    }

    if (!monitorState.observedGenerating) {
      if (elapsedMs >= MANUAL_DELIVERY_STALL_FAIL_MS) {
        return {
          action: 'fail',
          code: 'SEND_STALLED_IDLE',
          message: '送信後 60 秒経過しても応答が開始されませんでした。セッション画面をクリック・確認してください。'
        };
      }
      if (!monitorState.warned && elapsedMs >= MANUAL_DELIVERY_EARLY_WARN_MS) {
        monitorState.warned = true;
        return {
          action: 'warn',
          code: 'DELIVERY_STALL_WARNING',
          message: '送信中のまま止まっています（セッション画面をクリックすると進む場合があります）。'
        };
      }
    }
  } else if (lastAsstIdx > lastUserIdx && elapsedMs >= MANUAL_DELIVERY_EARLY_WARN_MS) {
    // すでにアシスタントが末尾にいるなら監視終了
    return { action: 'stop' };
  }

  if (elapsedMs >= MANUAL_DELIVERY_STALL_FAIL_MS + 10000) {
    return { action: 'stop' };
  }
  return { action: 'continue' };
}

function stopManualDeliveryMonitor() {
  if (manualDeliveryMonitorTimer) {
    clearInterval(manualDeliveryMonitorTimer);
    manualDeliveryMonitorTimer = null;
  }
  manualDeliveryMonitorState = null;
}

function showDeliveryStallNoticeBubble(message) {
  if (!message) return;
  const isInputActive = Boolean(mascotInputBar && !mascotInputBar.classList.contains('hidden'));
  if (document.body.classList.contains('mode-mascot') && !isInputActive) {
    playLupinTyping(`⚠️ ${message}`, [], { kind: 'notice', skipTts: true });
  }
}

function startManualDeliveryMonitor() {
  stopManualDeliveryMonitor();
  manualDeliveryMonitorState = {
    sentAt: Date.now(),
    baselineAssistantText: lastSeenAssistantText,
    warned: false,
    observedGenerating: false
  };

  manualDeliveryMonitorTimer = setInterval(async () => {
    const st = manualDeliveryMonitorState;
    if (!st) {
      stopManualDeliveryMonitor();
      return;
    }
    try {
      const meta = await invoke('get_delivery_status');
      if (!manualDeliveryMonitorState || manualDeliveryMonitorState !== st) return;
      const assistantChanged = Boolean(
        pendingAssistantText ||
        (lastSeenAssistantText !== null && lastSeenAssistantText !== st.baselineAssistantText)
      );
      const decision = evaluateManualDeliveryState(
        st,
        {
          ...(meta || {}),
          avatar_state: latestMuseSyncedState,
          assistant_changed: assistantChanged
        },
        Date.now()
      );
      if (decision.action === 'stop') {
        stopManualDeliveryMonitor();
      } else if (decision.action === 'warn') {
        showDeliveryStallNoticeBubble(decision.message);
      } else if (decision.action === 'fail') {
        showDeliveryStallNoticeBubble(decision.message);
        setAvatarState('idle');
        stopManualDeliveryMonitor();
      }
    } catch (_) {
      // 未ログイン・一時的なブリッジ失敗時は次回ポーリングへ委ねる
    }
  }, MANUAL_DELIVERY_POLL_INTERVAL_MS);
}

function commitPendingAssistantMessage({ committedByTimer = false } = {}) {
  stopManualDeliveryMonitor();
  if (assistantCommitTimer) {
    clearTimeout(assistantCommitTimer);
    assistantCommitTimer = null;
  }
  if (!pendingAssistantText || pendingAssistantText === lastSeenAssistantText) {
    return;
  }
  const textToPlay = pendingAssistantText;
  const isWakeMsg = isWakingForLiveQuotes || isLiveQuotesResponse(textToPlay);
  const isInputActive = Boolean(mascotInputBar && !mascotInputBar.classList.contains('hidden'));
  // Issue #120: マスコット起点の返信確定時に入力バーが開いていた場合は既読進行せず保留し、閉じた瞬間に表示する
  if (!isWakeMsg && isInputActive && isMascotOriginatedReplyPending()) {
    deferredMascotReply = { text: textToPlay, committedByTimer };
    pendingAssistantText = null;
    return;
  }
  const isExtension = !!(lastCommittedAssistantText && textToPlay.startsWith(lastCommittedAssistantText));
  lastSeenAssistantText = textToPlay;
  lastCommittedAssistantText = textToPlay;
  if (isWakeMsg) {
    pendingAssistantText = null;
    const count = extractAndStoreLiveQuotes(textToPlay);
    isWakingForLiveQuotes = false;
    restoreSessionUrlAfterWake();
    setTimeout(() => {
      loadUsageLimit(true);
    }, 4000);
    return;
  }
  pendingAssistantText = null;

  recordInteraction();
  // Issue #36: 回答完了時の歓喜ポーズを廃止し、直接通常の待機状態(idle)へ戻す
  setAvatarState('idle', { force: true });
  // 会話返答完了に伴い、セッション非表示時のみ最新の利用枠を自動再取得 (Issue #33, #49)
  setTimeout(() => {
    if (!isSessionVisible) {
      loadUsageLimit(true);
    }
  }, 2000);
  // セッション前面表示中やクイック入力バー展開中は抑止。ただし裏側セッション＋マスコット起点送信は表示する (Issue #29, #120)
  if (canDisplayAssistantBubbleNow()) {
    clearMascotOriginatedReplyPending();
    playLupinTyping(textToPlay, [], { speakOnCommit: true, committedByTimer });
  } else {
    logReplyDisplaySuppressed(isInputActive ? 'input_active' : 'session_visible');
  }

  // セッション画面が表に出ていない場合は未読バッジをカウントアップ (同一メッセージのストリーミング延長なら二重加算しない)
  if (!isSessionVisible && !isExtension) {
    unreadCount++;
    updateUnreadBadge();
    playNotificationSound();
  }
}

// ==========================================
// 0. §17 起動時・定期ヘルスチェック & 縮退運転制御
// ==========================================
function setHealthPill(el, label, ok, detail) {
  if (!el) return;
  el.textContent = ok ? `${label}✓` : `${label}⚠`;
  el.className = `health-pill ${ok ? 'ok' : 'degraded'}`;
  el.title = `${label}: ${ok ? '正常' : '未検出/縮退中'} (${detail || ''})`;
}

async function runHealthCheck() {
  if (isNavigatingForWake || isWakingForLiveQuotes) return;
  try {
    const h = await invoke('check_bridge_health');
    if (!h) return;
    if (h.avatar_name) {
      if (avatarNameTextEl) {
        avatarNameTextEl.textContent = h.avatar_name;
      } else if (avatarNameEl) {
        avatarNameEl.textContent = h.avatar_name;
      }
    }
    if ('chat_title' in h) {
      updateCurrentChatTitle(h.chat_title);
    }

    if (h.avatar_state) {
      if (h.avatar_state === 'working' || h.avatar_state === 'making_something') {
        recordInteraction();
        setAvatarState(h.avatar_state);
      } else if (h.avatar_state === 'milestone_level_up') {
        recordInteraction();
        setAvatarState('milestone_level_up', { durationMs: 4000 });
      }
    }

    const isAvatarPlaying = !!avatarVideoPack && (
      (!avatarVideoA?.classList.contains('hidden') && !!avatarVideoA?.src) ||
      (!avatarVideoB?.classList.contains('hidden') && !!avatarVideoB?.src)
    );
    const r1Ok = !!h.r1_avatar?.ok || isAvatarPlaying;
    const r1Detail = isAvatarPlaying ? 'video-pack' : (h.r1_avatar?.ok ? h.r1_avatar.selector : 'none');
    setHealthPill(healthR1, 'R1', r1Ok, r1Detail);
    setHealthPill(healthR2, 'R2', !!h.r2_messages?.ok, h.r2_messages?.selector);
    setHealthPill(healthR3, 'R3', !!h.r3_input?.ok, h.r3_input?.selector);
    setHealthPill(healthR5, 'R5', !!h.r5_limit?.ok, h.r5_limit?.selector);

    // §17.1 R3（入力欄）の縮退運転: セレクタが見つからない場合は誤送信を防ぎ明示する
    if (h.r3_input && !h.r3_input.ok) {
      chatInput.disabled = true;
      btnSendMessage.disabled = true;
      chatInput.placeholder = '⚠ 入力欄が未検出です（[🖥️] 公式画面をご利用ください）';
    } else {
      chatInput.disabled = false;
      btnSendMessage.disabled = false;
      chatInput.placeholder = `${getProviderDisplayName()} にメッセージを入力... (Enterで送信)`;
    }
  } catch (err) {
    console.warn('runHealthCheck error:', err);
  }
}

// ==========================================
// 1. アバター動画エンジン (500ms クロスフェード & ステートマシン)
// ==========================================
let avatarVideoPack = null;
let pluginItems = [];
let lastPickedPluginKey = null;
let currentAvatarState = 'idle';
let currentActiveSlot = 'a'; // 'a' or 'b'
let avatarTransitionSeq = 0; // スロット切り替え競合防止シーケンス (Issue #31)
let isSendingMessage = false; // 送信中連打・二重送信ロック (Issue #34)
let stateTimer = null;
let isSpecialActionLocked = false;
let specialActionTimer = null;
let lastUserInteractionTime = Date.now();
let lastPluginActionEndTime = 0;

// setting.json の設定値（ホットリロード対応）
let pluginSettings = {
  idle_threshold_sec: 180,
  action_interval_sec: 15,
  default_action_duration_sec: 30,
  touch_reaction_duration_sec: 8,
  bubble_display_duration_sec: 30,
  avoid_repeat_video: true,
  sound_enabled: true,
  sound_volume: 30,
  monologue_cooldown_enabled: true,
  tts: {
    enabled: false,
    engine: null,
    speech_model: 'irodori-tts-v5-mf:q8_0',
    speech_device: 'auto',
    endpoint_url: 'http://127.0.0.1:8080/tts',
    volume: 80,
    timeout_sec: 30,
    voice: null,
    caption: null,
    speaker: null,
    coordination_enabled: true
  },
  stt: {
    enabled: false,
    endpoint_url: 'http://127.0.0.1:8081',
    timeout_sec: 30,
    auto_send: false,
    recording_mode: 'toggle',
    silence_auto_stop: false,
    ptt_key: 'ControlRight'
  },
  live_quotes: {
    enabled: false,
    target_mode: 'main',
    custom_chat_url: '',
    batch_count: 4,
    min_interval_min: 60,
    daily_limit: 6,
    quiet_hours_start: '22:00',
    quiet_hours_end: '07:00'
  }
};

// quotes.json の動画別設定マップ（ホットリロード対応）
let videoQuotesConfigMap = {};

// ==========================================
// ライブつぶやき生成（ウェイク方式）プール管理 (Issue #37)
// ==========================================
const LIVE_QUOTES_FENCE = '\x60\x60\x60';
let liveQuotesPool = {
  items: [],
  updated_at: '',
  last_wake_at: 0,
  daily_wake_date: '',
  daily_wake_count: 0,
  recent_shown: []
};
let isWakingForLiveQuotes = false;
let isNavigatingForWake = false;
let liveQuotesPrevChatUrl = null;
let latestMuseSyncedState = 'idle';

async function restoreSessionUrlAfterWake() {
  if (!liveQuotesPrevChatUrl) return;
  const targetUrl = liveQuotesPrevChatUrl;
  liveQuotesPrevChatUrl = null;
  isNavigatingForWake = true;
  if (assistantCommitTimer) {
    clearTimeout(assistantCommitTimer);
    assistantCommitTimer = null;
  }
  pendingAssistantText = null;
  try {
    const navRes = await invoke('navigate_session', { url: targetUrl });
    if (navRes && typeof navRes === 'object' && 'latestAssistant' in navRes) {
      lastSeenAssistantText = navRes.latestAssistant || null;
      lastCommittedAssistantText = navRes.latestAssistant || null;
      pendingAssistantText = null;
    }
  } catch (e) {
    console.warn('Failed to restore session url after wake:', e);
  } finally {
    isNavigatingForWake = false;
    setTimeout(loadChatMessages, 1500);
  }
}

function getTodayDateString() {
  const d = new Date();
  const yyyy = d.getFullYear();
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return `${yyyy}-${mm}-${dd}`;
}

function pruneExpiredLiveQuotes() {
  if (!Array.isArray(liveQuotesPool.items)) {
    liveQuotesPool.items = [];
    return;
  }
  const now = Date.now();
  const maxAgeMs = 24 * 3600 * 1000;
  liveQuotesPool.items = liveQuotesPool.items.filter(item => {
    if (!item || typeof item.text !== 'string' || !item.text.trim()) return false;
    const createdAt = Number(item.created_at) || 0;
    return createdAt > 0 && (now - createdAt) <= maxAgeMs;
  });
}

async function loadLiveQuotesPool() {
  try {
    const data = await invoke('get_live_quotes');
    if (data && typeof data === 'object') {
      liveQuotesPool.items = Array.isArray(data.items) ? data.items : [];
      liveQuotesPool.updated_at = typeof data.updated_at === 'string' ? data.updated_at : '';
      liveQuotesPool.last_wake_at = Number(data.last_wake_at) || 0;
      liveQuotesPool.daily_wake_date = typeof data.daily_wake_date === 'string' ? data.daily_wake_date : '';
      liveQuotesPool.daily_wake_count = Number(data.daily_wake_count) || 0;
      liveQuotesPool.recent_shown = Array.isArray(data.recent_shown) ? data.recent_shown.slice(-10) : [];
    }
    const today = getTodayDateString();
    if (liveQuotesPool.daily_wake_date !== today) {
      liveQuotesPool.daily_wake_date = today;
      liveQuotesPool.daily_wake_count = 0;
    }
    pruneExpiredLiveQuotes();
  } catch (err) {
    console.warn('loadLiveQuotesPool error:', err);
  }
}

async function saveLiveQuotesPool() {
  try {
    liveQuotesPool.updated_at = new Date().toISOString();
    await invoke('save_live_quotes', { payload: liveQuotesPool });
  } catch (err) {
    console.warn('saveLiveQuotesPool error:', err);
  }
}

function consumeOneLiveQuote() {
  pruneExpiredLiveQuotes();
  if (!liveQuotesPool.items || liveQuotesPool.items.length === 0) {
    return null;
  }

  const slot = getCurrentTimeSlot();
  const recentSet = new Set(Array.isArray(liveQuotesPool.recent_shown) ? liveQuotesPool.recent_shown : []);

  // 1. 現在の時間帯に一致し、直近表示していないものを最優先
  let chosenIdx = liveQuotesPool.items.findIndex(item => item.time_slot === slot && !recentSet.has(item.text));
  // 2. 現在の時間帯に一致するもの
  if (chosenIdx === -1) {
    chosenIdx = liveQuotesPool.items.findIndex(item => item.time_slot === slot);
  }
  // 3. 直近表示していない任意のもの
  if (chosenIdx === -1) {
    chosenIdx = liveQuotesPool.items.findIndex(item => !recentSet.has(item.text));
  }
  // 4. 先頭要素
  if (chosenIdx === -1) {
    chosenIdx = 0;
  }

  const [chosen] = liveQuotesPool.items.splice(chosenIdx, 1);
  if (!chosen || !chosen.text) return null;

  if (!Array.isArray(liveQuotesPool.recent_shown)) {
    liveQuotesPool.recent_shown = [];
  }
  liveQuotesPool.recent_shown.push(chosen.text);
  if (liveQuotesPool.recent_shown.length > 10) {
    liveQuotesPool.recent_shown = liveQuotesPool.recent_shown.slice(-10);
  }

  saveLiveQuotesPool();
  return chosen.text;
}

function isLiveQuotesResponse(text) {
  if (!text || typeof text !== 'string') return false;
  return /mascot-quotes/i.test(text);
}

function extractAndStoreLiveQuotes(text) {
  if (!text || typeof text !== 'string') return 0;
  if (!/mascot-quotes/i.test(text)) return 0;
  pruneExpiredLiveQuotes();

  let bodyText = '';
  const fenceRegex = new RegExp(LIVE_QUOTES_FENCE + 'mascot-quotes\\s*([\\s\\S]*?)' + LIVE_QUOTES_FENCE, 'i');
  const fenceMatch = text.match(fenceRegex);
  if (fenceMatch && fenceMatch[1]) {
    bodyText = fenceMatch[1];
  } else {
    bodyText = text.replace(/^[\s\S]*?mascot-quotes\s*/i, '').replace(new RegExp(LIVE_QUOTES_FENCE + '[\\s\\S]*$'), '');
  }

  const rawLines = bodyText.split(/\r?\n/);
  const existingTexts = new Set(liveQuotesPool.items.map(i => i.text));
  const recentTexts = new Set(Array.isArray(liveQuotesPool.recent_shown) ? liveQuotesPool.recent_shown : []);
  const slot = getCurrentTimeSlot();
  const now = Date.now();
  let addedCount = 0;

  for (let line of rawLines) {
    line = line
      .trim()
      .replace(/^[-*・•]\s*/, '')
      .replace(/^\d+[.)．、]\s*/, '')
      .replace(/^「(.*)」$/, '$1')
      .trim();

    if (!line) continue;
    if (/^mascot-quotes$/i.test(line)) continue;
    if (line.includes(LIVE_QUOTES_FENCE)) continue;
    if (line.includes('ここに1行ずつ')) continue;
    if (line.length > 40) continue;
    if (existingTexts.has(line) || recentTexts.has(line)) continue;

    liveQuotesPool.items.push({
      text: line,
      time_slot: slot,
      created_at: now
    });
    existingTexts.add(line);
    addedCount++;
  }

  if (addedCount > 0) {
    saveLiveQuotesPool();
  }
  return addedCount;
}

function buildLiveQuotesWakePrompt(batchCount, timeSlot) {
  const n = Math.max(1, Math.min(10, Number(batchCount) || 4));
  const slot = timeSlot || getCurrentTimeSlot();
  return [
    `あなたの普段の口調で、デスクトップマスコットの吹き出し用に短い一言を ${n} つ考えて、`,
    '次の形式のコードブロックに1行ずつ入れて返してください。本文はそれ以外書かないでください。',
    `条件：1行40文字以内、時間帯（${slot}）に合った内容、直近の会話や予定に触れてもよい。`,
    '',
    LIVE_QUOTES_FENCE + 'mascot-quotes',
    '（ここに1行ずつ）',
    LIVE_QUOTES_FENCE
  ].join('\n');
}

async function maybeTriggerLiveQuotesWake() {
  // プロバイダ capability で無効化されている場合（Gemini 等）は裏タイマー・自動ウェイクを一切起動しない
  if (activeProviderInfo?.capabilities?.supports_live_quotes === false) return;
  const lq = pluginSettings.live_quotes;
  // 1. 機能が有効である
  if (!lq || lq.enabled !== true) return;

  // 2. target_mode === "custom" の場合、有効なURLが設定されている
  const targetMode = lq.target_mode === 'custom' ? 'custom' : 'main';
  const customUrl = (lq.custom_chat_url || '').trim();
  if (targetMode === 'custom' && !customUrl.startsWith('https://')) {
    return;
  }

  // 3. Muse本体の状態が IDLE であり、かつアイドル継続時間が idle_threshold_sec 以上経過
  if (
    currentAvatarState !== 'idle' ||
    isSpecialActionLocked ||
    isSendingMessage ||
    isWakingForLiveQuotes ||
    latestMuseSyncedState !== 'idle'
  ) {
    return;
  }
  const now = Date.now();
  const idleSec = (now - lastUserInteractionTime) / 1000;
  const thresholdSec = Math.max(1, Number(pluginSettings.idle_threshold_sec) || 180);
  if (idleSec < thresholdSec) return;

  // 4. セッションウィンドウが非表示かつマスコットモード表示中
  if (isSessionVisible || !document.body.classList.contains('mode-mascot')) {
    return;
  }

  // 5. 前回のウェイク実行時刻から min_interval_min 分以上経過
  const minIntervalMs = Math.max(1, Number(lq.min_interval_min) || 60) * 60 * 1000;
  const lastWakeAt = Number(liveQuotesPool.last_wake_at) || 0;
  if (now - lastWakeAt < minIntervalMs) {
    return;
  }

  // 6. 当日のウェイク実行回数が daily_limit 未満
  const today = getTodayDateString();
  if (liveQuotesPool.daily_wake_date !== today) {
    liveQuotesPool.daily_wake_date = today;
    liveQuotesPool.daily_wake_count = 0;
  }
  const dailyLimit = Math.max(1, Number(lq.daily_limit) || 6);
  if (liveQuotesPool.daily_wake_count >= dailyLimit) {
    return;
  }

  // 7. 現在時刻がおやすみ時間帯（quiet_hours_start 〜 quiet_hours_end）に含まれない
  const qStart = (lq.quiet_hours_start || '22:00').trim() || '22:00';
  const qEnd = (lq.quiet_hours_end || '07:00').trim() || '07:00';
  if (isWithinTimeRanges([`${qStart}-${qEnd}`])) {
    return;
  }

  // 8. ライブプール内の有効残数が 1件以下
  pruneExpiredLiveQuotes();
  if (liveQuotesPool.items.length > 1) {
    return;
  }

  // 全ガード条件成立 -> バックグラウンドウェイク実行
  isWakingForLiveQuotes = true;
  isNavigatingForWake = true;
  liveQuotesPool.last_wake_at = now;
  liveQuotesPool.daily_wake_count += 1;
  await saveLiveQuotesPool();

  const prompt = buildLiveQuotesWakePrompt(lq.batch_count, getCurrentTimeSlot());
  const chatUrl = targetMode === 'custom' ? customUrl : null;

  if (chatUrl) {
    try {
      const status = await invoke('get_session_status');
      if (status && status.url && typeof status.url === 'string' && status.url.startsWith('https://')) {
        const normStatus = status.url.trim().split('?')[0].split('#')[0].replace(/\/+$/, '').toLowerCase();
        const normChat = chatUrl.trim().split('?')[0].split('#')[0].replace(/\/+$/, '').toLowerCase();
        if (normStatus !== normChat) {
          liveQuotesPrevChatUrl = status.url.trim();
        } else {
          liveQuotesPrevChatUrl = 'https://muse.ai/?__pwa=1';
        }
      } else {
        liveQuotesPrevChatUrl = 'https://muse.ai/?__pwa=1';
      }
    } catch (e) {
      console.warn('Failed to record prev session url:', e);
      liveQuotesPrevChatUrl = 'https://muse.ai/?__pwa=1';
    }
  }

  try {
    const wakeRes = await invoke('send_live_quotes_wake', { text: prompt, chatUrl });
    if (wakeRes && typeof wakeRes === 'object' && 'preWakeAssistant' in wakeRes) {
      lastSeenAssistantText = wakeRes.preWakeAssistant || '';
      lastCommittedAssistantText = wakeRes.preWakeAssistant || '';
      pendingAssistantText = null;
    }
    isNavigatingForWake = false;
    setTimeout(loadChatMessages, 2500);
    setTimeout(loadChatMessages, 5000);
    setTimeout(loadChatMessages, 8500);
    setTimeout(loadChatMessages, 12500);
  } catch (err) {
    console.warn('maybeTriggerLiveQuotesWake error:', err);
    isNavigatingForWake = false;
    isWakingForLiveQuotes = false;
    await restoreSessionUrlAfterWake();
  }

  setTimeout(() => {
    if (isWakingForLiveQuotes) {
      isWakingForLiveQuotes = false;
      restoreSessionUrlAfterWake();
    }
  }, 45000);
}

// 放置（アイドル）時のデフォルト気まぐれつぶやき（quotes.json で上書き可能）
let defaultIdleQuotesList = [
  "いつでも呼んでね！",
  "今日もいい天気だね〜",
  "お茶でも飲んで一息つこう！",
  "何か手伝えることがあったら言ってね！"
];

// タッチ（クリック）時のリアクションつぶやき（quotes.json で上書き可能）
let touchReactionsList = [
  "はーい！呼んだ？",
  "なになに〜？",
  "ここにいるよ！",
  "がんばろうね！",
  "何か聞きたいことある？",
  "えへへ、よろしくね！"
];

// 時間帯に応じたつぶやき（朝・昼・夕方・深夜）（quotes.json で上書き可能）
let timeSpecificQuotesMap = {
  morning: [
    "おはよう！今日も一日がんばろうね！",
    "朝の空気、気持ちいいね！深呼吸してみて！",
    "朝ごはんは食べた？しっかりエネルギー補給しよう！"
  ],
  afternoon: [
    "こんにちは！お昼からもファイトだよ！",
    "少し休憩してお茶でも飲まない？",
    "集中しててすごい！でもたまには肩の力を抜いてね。"
  ],
  evening: [
    "今日も一日お疲れさま！よくがんばったね！",
    "そろそろ夕暮れ時だね〜。今日の予定はひと段落ついた？",
    "暗くなってきたね。目を休めながら進めよう！"
  ],
  night: [
    "夜更かししすぎないようにね！",
    "もう遅い時間だから、無理せず休んでね。",
    "今日もたくさん進んだね！おやすみなさい…zzz"
  ]
};

function getCurrentTimeSlot() {
  const hour = new Date().getHours();
  if (hour >= 5 && hour < 11) return 'morning';
  if (hour >= 11 && hour < 17) return 'afternoon';
  if (hour >= 17 && hour < 22) return 'evening';
  return 'night';
}

function pickRandomIdleQuote(candidateQuotes = null) {
  const hasSpecificVideoQuotes = candidateQuotes && candidateQuotes.length > 0 && candidateQuotes !== defaultIdleQuotesList;
  const slot = getCurrentTimeSlot();
  const timeQuotes = timeSpecificQuotesMap[slot] || [];

  // A. 再生中の動画に専用セリフがあるとき (Issue #38): ライブ 50% / 動画専用 50% で抽選
  if (hasSpecificVideoQuotes) {
    if (Math.random() < 0.5) {
      const liveQuote = consumeOneLiveQuote();
      if (liveQuote) {
        return liveQuote;
      }
    }
    // 残り 50%、またはライブプールが空の場合は動画専用セリフ（一部時間帯セリフ）
    if (timeQuotes.length > 0 && Math.random() < 0.3) {
      return timeQuotes[Math.floor(Math.random() * timeQuotes.length)];
    }
    return candidateQuotes[Math.floor(Math.random() * candidateQuotes.length)];
  }

  // B. 専用セリフのない動画や通常アクション: 従来通りライブセリフ最優先 (Issue #37)
  const liveQuote = consumeOneLiveQuote();
  if (liveQuote) {
    return liveQuote;
  }

  // デフォルトまたは候補なしの場合:
  // 現在の時間帯セリフがあれば 70% の確率で時間帯セリフ、30% の確率で通常の放置セリフ
  if (timeQuotes.length > 0 && (defaultIdleQuotesList.length === 0 || Math.random() < 0.7)) {
    return timeQuotes[Math.floor(Math.random() * timeQuotes.length)];
  }
  if (defaultIdleQuotesList.length > 0) {
    return defaultIdleQuotesList[Math.floor(Math.random() * defaultIdleQuotesList.length)];
  }
  if (timeQuotes.length > 0) {
    return timeQuotes[Math.floor(Math.random() * timeQuotes.length)];
  }
  return '';
}

function applyPluginConfigs(setting, quotes) {
  if (setting && typeof setting === 'object') {
    if (setting.idle_threshold_sec !== undefined) {
      pluginSettings.idle_threshold_sec = Math.max(1, Number(setting.idle_threshold_sec) || 180);
    }
    if (setting.action_interval_sec !== undefined) {
      pluginSettings.action_interval_sec = Math.max(1, Number(setting.action_interval_sec) || 15);
    }
    if (setting.default_action_duration_sec !== undefined) {
      pluginSettings.default_action_duration_sec = Math.max(1, Number(setting.default_action_duration_sec) || 30);
    }
    if (setting.touch_reaction_duration_sec !== undefined) {
      pluginSettings.touch_reaction_duration_sec = Math.max(1, Number(setting.touch_reaction_duration_sec) || 8);
    }
    if (setting.bubble_display_duration_sec !== undefined) {
      pluginSettings.bubble_display_duration_sec = Math.max(1, Number(setting.bubble_display_duration_sec) || 30);
    }
    if (setting.avoid_repeat_video !== undefined) {
      pluginSettings.avoid_repeat_video = Boolean(setting.avoid_repeat_video);
    }
    if (setting.sound_enabled !== undefined) {
      pluginSettings.sound_enabled = Boolean(setting.sound_enabled);
    }
    if (setting.sound_volume !== undefined) {
      pluginSettings.sound_volume = Math.max(0, Math.min(100, Number(setting.sound_volume) || 30));
    }
    if (setting.monologue_cooldown_enabled !== undefined) {
      pluginSettings.monologue_cooldown_enabled = setting.monologue_cooldown_enabled !== false;
    }
    if (setting.tts && typeof setting.tts === 'object') {
      const t = setting.tts;
      const rawUrl = typeof t.endpoint_url === 'string' ? t.endpoint_url.trim() : '';
      const rawVol = Number(t.volume);
      const rawTimeout = Number(t.timeout_sec);
      const rawVoice = typeof t.voice === 'string' && t.voice.trim() !== '' ? t.voice.trim() : null;
      const rawCaption = typeof t.caption === 'string' && t.caption.trim() !== '' ? t.caption.trim() : null;
      const rawSpeaker =
        t.speaker !== null && t.speaker !== undefined && t.speaker !== '' && Number.isInteger(Number(t.speaker))
          ? Number(t.speaker)
          : null;
      const rawEngine = t.engine === 'speech_cpp' || t.engine === 'external_bridge' ? t.engine : null;
      const rawSpeechModel =
        typeof t.speech_model === 'string' && t.speech_model.trim() !== ''
          ? t.speech_model.trim()
          : 'irodori-tts-v5-mf:q8_0';
      const rawSpeechDevice =
        typeof t.speech_device === 'string' && t.speech_device.trim() !== ''
          ? t.speech_device.trim()
          : 'auto';
      const rawEmoInt = Number(t.emotion_expression_intensity);
      const rawDefaultTag = typeof t.default_delivery_tag === 'string' ? t.default_delivery_tag.trim() : '';
      pluginSettings.tts = {
        enabled: t.enabled === true,
        engine: rawEngine,
        speech_model: rawSpeechModel,
        speech_device: rawSpeechDevice,
        endpoint_url: rawUrl || TTS_DEFAULT_ENDPOINT_URL,
        volume: Number.isFinite(rawVol) ? Math.max(0, Math.min(100, rawVol)) : 80,
        timeout_sec: Number.isFinite(rawTimeout) ? Math.max(2, Math.min(60, rawTimeout)) : 30,
        voice: rawVoice,
        caption: rawCaption,
        speaker: rawSpeaker,
        coordination_enabled: t.coordination_enabled !== false,
        emotion_expression_intensity: Number.isFinite(rawEmoInt)
          ? Math.max(0, Math.min(100, Math.round(rawEmoInt)))
          : undefined,
        default_delivery_tag: rawDefaultTag,
      };
      if (resolveEmotionExpressionIntensity() <= 0) {
        clearAvatarEmotionRimStyle();
      }
    }
    if (setting.stt && typeof setting.stt === 'object') {
      const s = setting.stt;
      const rawSttUrl = typeof s.endpoint_url === 'string' ? s.endpoint_url.trim() : '';
      const rawSttTimeout = Number(s.timeout_sec);
      const sttAudio = window.MascotSttAudio;
      const rawPttKey = typeof s.ptt_key === 'string' ? s.ptt_key.trim() : '';
      const validPttKey = (sttAudio && typeof sttAudio.isAllowedPttKeyCode === 'function')
        ? (sttAudio.isAllowedPttKeyCode(rawPttKey) ? rawPttKey : sttAudio.DEFAULT_PTT_KEY)
        : (rawPttKey || 'ControlRight');
      pluginSettings.stt = {
        enabled: s.enabled === true,
        endpoint_url: rawSttUrl || STT_DEFAULT_ENDPOINT_URL,
        timeout_sec: Number.isFinite(rawSttTimeout) ? Math.max(5, Math.min(120, rawSttTimeout)) : 30,
        auto_send: s.auto_send === true,
        recording_mode: s.recording_mode === 'ptt' ? 'ptt' : 'toggle',
        silence_auto_stop: s.silence_auto_stop === true,
        ptt_key: validPttKey
      };
    }
    syncMascotSttMicVisibility();
    if (setting.live_quotes && typeof setting.live_quotes === 'object') {
      const lq = setting.live_quotes;
      pluginSettings.live_quotes = {
        enabled: lq.enabled === true,
        target_mode: lq.target_mode === 'custom' ? 'custom' : 'main',
        custom_chat_url: typeof lq.custom_chat_url === 'string' ? lq.custom_chat_url.trim() : '',
        batch_count: Math.max(1, Math.min(10, Number(lq.batch_count) || 4)),
        min_interval_min: Math.max(1, Number(lq.min_interval_min) || 60),
        daily_limit: Math.max(1, Number(lq.daily_limit) || 6),
        quiet_hours_start: typeof lq.quiet_hours_start === 'string' && lq.quiet_hours_start.trim() ? lq.quiet_hours_start.trim() : '22:00',
        quiet_hours_end: typeof lq.quiet_hours_end === 'string' && lq.quiet_hours_end.trim() ? lq.quiet_hours_end.trim() : '07:00'
      };
    }
  }

  if (quotes && typeof quotes === 'object') {
    if (Array.isArray(quotes.touch_reactions) && quotes.touch_reactions.length > 0) {
      touchReactionsList = quotes.touch_reactions;
    }
    if (Array.isArray(quotes.default_idle_quotes) && quotes.default_idle_quotes.length > 0) {
      defaultIdleQuotesList = quotes.default_idle_quotes;
    }
    if (quotes.time_specific_quotes && typeof quotes.time_specific_quotes === 'object') {
      timeSpecificQuotesMap = {
        morning: Array.isArray(quotes.time_specific_quotes.morning) ? quotes.time_specific_quotes.morning : [],
        afternoon: Array.isArray(quotes.time_specific_quotes.afternoon) ? quotes.time_specific_quotes.afternoon : [],
        evening: Array.isArray(quotes.time_specific_quotes.evening) ? quotes.time_specific_quotes.evening : [],
        night: Array.isArray(quotes.time_specific_quotes.night) ? quotes.time_specific_quotes.night : []
      };
    }
    if (quotes.videos && typeof quotes.videos === 'object') {
      videoQuotesConfigMap = quotes.videos;
    }
  }
}

async function refreshPluginConfigs() {
  try {
    const res = await invoke('get_plugin_configs');
    if (res) {
      applyPluginConfigs(res.setting, res.quotes);
    }
  } catch (_) {}
}

function getVideoConfig(fileName) {
  const stem = fileName.replace(/\.mp4$/i, '');
  const raw = videoQuotesConfigMap[fileName] || videoQuotesConfigMap[stem];
  const defaultDuration = pluginSettings.default_action_duration_sec || 30;

  if (!raw) {
    return {
      enabled: true,
      min_idle_sec: 0,
      max_idle_sec: null,
      time_ranges: ['00:00-23:59'],
      duration_sec: defaultDuration,
      weight: 1,
      quote_probability: 1.0,
      quotes: defaultIdleQuotesList
    };
  }

  // 配列形式で直接セリフリストだけが書かれている場合の後方互換
  if (Array.isArray(raw)) {
    return {
      enabled: true,
      min_idle_sec: 0,
      max_idle_sec: null,
      time_ranges: ['00:00-23:59'],
      duration_sec: defaultDuration,
      weight: 1,
      quote_probability: 1.0,
      quotes: raw.length > 0 ? raw : defaultIdleQuotesList
    };
  }

  return {
    enabled: raw.enabled !== false,
    min_idle_sec: Number(raw.min_idle_sec) || 0,
    max_idle_sec: raw.max_idle_sec != null ? Number(raw.max_idle_sec) : null,
    time_ranges: Array.isArray(raw.time_ranges) && raw.time_ranges.length > 0 ? raw.time_ranges : ['00:00-23:59'],
    duration_sec: Number(raw.duration_sec) || defaultDuration,
    weight: Math.max(0, Number(raw.weight !== undefined ? raw.weight : 1)),
    quote_probability: raw.quote_probability !== undefined ? Number(raw.quote_probability) : 1.0,
    quotes: Array.isArray(raw.quotes) && raw.quotes.length > 0 ? raw.quotes : defaultIdleQuotesList
  };
}

function isWithinTimeRanges(timeRanges) {
  if (!Array.isArray(timeRanges) || timeRanges.length === 0) return true;
  const now = new Date();
  const curMin = now.getHours() * 60 + now.getMinutes();

  for (const rangeStr of timeRanges) {
    if (typeof rangeStr !== 'string') continue;
    const m = rangeStr.trim().match(/^(\d{1,2}):(\d{2})\s*-\s*(\d{1,2}):(\d{2})$/);
    if (!m) continue;
    const startMin = parseInt(m[1], 10) * 60 + parseInt(m[2], 10);
    const endMin = parseInt(m[3], 10) * 60 + parseInt(m[4], 10);
    if (startMin <= endMin) {
      if (curMin >= startMin && curMin <= endMin) return true;
    } else {
      // 日跨ぎ (例: "22:00-07:00")
      if (curMin >= startMin || curMin <= endMin) return true;
    }
  }
  return false;
}

function recordInteraction() {
  lastUserInteractionTime = Date.now();
  lastPluginActionEndTime = 0;
}

function dataUrlToBlobUrl(dataUrl) {
  try {
    if (!dataUrl || !dataUrl.startsWith('data:')) return dataUrl;
    const parts = dataUrl.split(',');
    const mimeMatch = parts[0].match(/:(.*?);/);
    const mime = mimeMatch ? mimeMatch[1] : 'video/mp4';
    const bstr = atob(parts[1]);
    let n = bstr.length;
    const u8arr = new Uint8Array(n);
    while (n--) {
      u8arr[n] = bstr.charCodeAt(n);
    }
    const blob = new Blob([u8arr], { type: mime });
    return URL.createObjectURL(blob);
  } catch (_) {
    return dataUrl;
  }
}

async function loadAvatar(forceRefresh = false) {
  if (avatarVideoPack && !forceRefresh) {
    return true;
  }
  try {
    const pack = await invoke('get_avatar_video_pack');
    if (pack) {
      applyPluginConfigs(pack.setting, pack.quotes);
    }

    let idleDataUrl = pack && pack.idle ? pack.idle : '';
    // もし avatars/idle.mp4 が未配置（git clone 直後など）かつリモート動画取得対応プロバイダの場合のみセッションからフォールバック
    const supportsRemoteVideo = activeProviderInfo?.capabilities?.supports_remote_avatar_video !== false;
    if (!idleDataUrl && supportsRemoteVideo) {
      try {
        idleDataUrl = await invoke('get_avatar_data_url', { forceRefresh });
      } catch (_) {}
    }

    if (idleDataUrl) {
      const idleBlobUrl = dataUrlToBlobUrl(idleDataUrl);
      const nextPack = {
        idle: idleBlobUrl,
        waking: pack && pack.waking ? dataUrlToBlobUrl(pack.waking) : idleBlobUrl,
        working: pack && pack.working ? dataUrlToBlobUrl(pack.working) : idleBlobUrl,
        making_something: pack && pack.making_something ? dataUrlToBlobUrl(pack.making_something) : idleBlobUrl,
        milestone_level_up: pack && pack.milestone_level_up ? dataUrlToBlobUrl(pack.milestone_level_up) : idleBlobUrl
      };

      const loadedPlugins = [];
      if (Array.isArray(pack.plugins)) {
        for (const item of pack.plugins) {
          if (item && item.name && item.data_url) {
            const stateKey = `plugin:${item.name}`;
            nextPack[stateKey] = dataUrlToBlobUrl(item.data_url);
            loadedPlugins.push({
              stateKey,
              name: item.name
            });
          }
        }
      }

      avatarVideoPack = nextPack;
      pluginItems = loadedPlugins;
      currentAvatarState = 'idle';
      currentActiveSlot = 'a';
      if (avatarVideoA) {
        avatarVideoA.src = avatarVideoPack.idle;
        avatarVideoA.classList.add('active');
        avatarVideoA.classList.remove('hidden');
        avatarVideoA.play().catch(() => {});
      }
      if (avatarVideoB) {
        avatarVideoB.classList.remove('active');
      }
      if (avatarFallback) avatarFallback.style.display = 'none';
      return true;
    }
  } catch (err) {
    console.warn('loadAvatar error:', err);
  }
  if (avatarFallback) avatarFallback.style.display = 'flex';
  return false;
}

function setAvatarState(targetState, options = {}) {
  const { durationMs = 0, force = false, lockDuration = false } = options;
  if (!avatarVideoPack) return;
  const newSrc = avatarVideoPack[targetState];
  if (!newSrc) return;

  // 特殊アクション（タッチや3分放置アクション）ロック中は、強制指定以外の上書きを抑制
  if (isSpecialActionLocked && !force) {
    return;
  }

  // ロック時間の更新
  if (lockDuration && durationMs > 0) {
    isSpecialActionLocked = true;
    if (specialActionTimer) clearTimeout(specialActionTimer);
    specialActionTimer = setTimeout(() => {
      isSpecialActionLocked = false;
      specialActionTimer = null;
    }, durationMs);
  } else if (force && !lockDuration) {
    isSpecialActionLocked = false;
    if (specialActionTimer) {
      clearTimeout(specialActionTimer);
      specialActionTimer = null;
    }
  }

  // 自動復帰タイマーの更新
  if (stateTimer) {
    clearTimeout(stateTimer);
    stateTimer = null;
  }
  if (durationMs > 0 && targetState !== 'idle') {
    stateTimer = setTimeout(() => {
      isSpecialActionLocked = false;
      if (specialActionTimer) {
        clearTimeout(specialActionTimer);
        specialActionTimer = null;
      }
      lastPluginActionEndTime = Date.now();
      setAvatarState('idle', { force: true });
    }, durationMs);
  }

  // すでに同じステートの動画を再生中の場合は、絶対に <video> スロット切替・再読込を行わない（ちらつき防止）
  if (currentAvatarState === targetState) {
    return;
  }

  currentAvatarState = targetState;

  // スロット切り替え（A <-> B）500ms クロスフェード (Issue #31 競合・黒画面対策)
  const nextSlotId = currentActiveSlot === 'a' ? 'b' : 'a';
  const incomingSlot = nextSlotId === 'b' ? avatarVideoB : avatarVideoA;
  const outgoingSlot = nextSlotId === 'b' ? avatarVideoA : avatarVideoB;

  currentActiveSlot = nextSlotId;
  const thisSeq = ++avatarTransitionSeq;

  if (incomingSlot) {
    if (incomingSlot.src !== newSrc) {
      incomingSlot.src = newSrc;
      incomingSlot.currentTime = 0;
    }
    incomingSlot.classList.remove('hidden');

    const finalizeCrossFade = () => {
      // 最新の切り替え要求でない場合は何もしない（古い完了コールバックによる誤消去を防止）
      if (thisSeq !== avatarTransitionSeq) return;

      incomingSlot.classList.add('active');
      if (outgoingSlot && outgoingSlot !== incomingSlot) {
        outgoingSlot.classList.remove('active');
      }
      ensureActiveAvatarSlot();
    };

    incomingSlot.play()
      .then(() => {
        // 再生が開始されたらフェードイン・アウト実行
        finalizeCrossFade();
      })
      .catch((err) => {
        console.warn('incomingSlot.play error:', err);
        // 再生失敗時、もし最新リクエストならフェールセーフ実行
        if (thisSeq === avatarTransitionSeq) {
          finalizeCrossFade();
        }
      });
  } else {
    ensureActiveAvatarSlot();
  }
}

// 万一スロットA・Bの両方から .active が外れて真っ黒になるのを防ぐ自己修復ガード (Issue #31)
function ensureActiveAvatarSlot() {
  if (!avatarVideoA || !avatarVideoB) return;
  const aActive = avatarVideoA.classList.contains('active');
  const bActive = avatarVideoB.classList.contains('active');

  // 両方とも active が外れている（画面が真っ黒になっている）場合
  if (!aActive && !bActive) {
    console.warn('ensureActiveAvatarSlot: Both slots inactive! Restoring active slot...');
    const targetSlot = currentActiveSlot === 'b' ? avatarVideoB : avatarVideoA;
    targetSlot.classList.add('active');
    targetSlot.classList.remove('hidden');
    targetSlot.play().catch(() => {});
  } else if (aActive && bActive) {
    // 両方 active のまま残っている場合は古い方を安全にフェードアウト
    const staleSlot = currentActiveSlot === 'a' ? avatarVideoB : avatarVideoA;
    staleSlot.classList.remove('active');
  }
}

// 放置時間・時間帯に応じた「気まぐれアクション（plugin フォルダ内動画の条件付きランダムピックアップ）」
function checkIdleAction() {
  if (isSessionVisible || currentAvatarState !== 'idle' || isSpecialActionLocked) {
    return;
  }

  const now = Date.now();
  const totalInactiveSec = (now - lastUserInteractionTime) / 1000;
  const thresholdSec = Math.max(1, Number(pluginSettings.idle_threshold_sec) || 15);

  // まだ IDLE 突入時間（idle_threshold_sec）に達していない場合は何もしない
  if (totalInactiveSec < thresholdSec) {
    return;
  }

  // 前回のプラグイン動画再生終了から action_interval_sec 秒経過しているか確認
  if (lastPluginActionEndTime > 0) {
    const sinceLastEndSec = (now - lastPluginActionEndTime) / 1000;
    const intervalSec = Math.max(1, Number(pluginSettings.action_interval_sec) || thresholdSec);
    if (sinceLastEndSec < intervalSec) {
      return;
    }
  }

  // IDLE に入ってからの経過時間（秒）
  const idleElapsedSec = Math.max(0, totalInactiveSec - thresholdSec);

  if (pluginItems.length > 0) {
    // 1. quotes.json の動画別条件（enabled, min_idle_sec, max_idle_sec, time_ranges, weight）でフィルタリング
    let eligible = pluginItems
      .map(item => ({ item, cfg: getVideoConfig(item.name) }))
      .filter(({ cfg }) => {
        if (!cfg.enabled || cfg.weight <= 0) return false;
        if (idleElapsedSec < cfg.min_idle_sec) return false;
        if (cfg.max_idle_sec !== null && idleElapsedSec > cfg.max_idle_sec) return false;
        if (!isWithinTimeRanges(cfg.time_ranges)) return false;
        return true;
      });

    if (eligible.length === 0) {
      return;
    }

    // 2. 連続再生回避設定（avoid_repeat_video）が true で候補が 2 件以上ある場合は前回動画を除外
    if (pluginSettings.avoid_repeat_video && eligible.length > 1 && lastPickedPluginKey) {
      eligible = eligible.filter(e => e.item.stateKey !== lastPickedPluginKey);
    }

    // 3. weight（重み）に基づくランダム抽選
    const totalWeight = eligible.reduce((sum, e) => sum + e.cfg.weight, 0);
    let r = Math.random() * totalWeight;
    let selected = eligible[eligible.length - 1];
    for (const entry of eligible) {
      r -= entry.cfg.weight;
      if (r <= 0) {
        selected = entry;
        break;
      }
    }

    lastPickedPluginKey = selected.item.stateKey;
    const durationMs = Math.max(1, selected.cfg.duration_sec) * 1000;

    setAvatarState(selected.item.stateKey, { durationMs, lockDuration: true, force: true });

    // 4. セリフ表示（quote_probability に応じて表示＋マルチマスコット 45 秒共有クールダウン間引き）
    if (document.body.classList.contains('mode-mascot') && Math.random() <= selected.cfg.quote_probability) {
      const quote = pickRandomIdleQuote(selected.cfg.quotes);
      if (quote) {
        claimMonologueAndShow(quote, durationMs);
      }
    }
  } else {
    const durationMs = Math.max(1, pluginSettings.default_action_duration_sec || 30) * 1000;
    const randomAction = Math.random() < 0.5 ? 'waking' : 'working';
    setAvatarState(randomAction, { durationMs, lockDuration: true, force: true });
    if (document.body.classList.contains('mode-mascot')) {
      const quote = pickRandomIdleQuote();
      if (quote) {
        claimMonologueAndShow(quote, durationMs);
      }
    }
  }
}

// 独り言吹き出しの共有クールダウン仕様 (Stage 2):
// クールダウンは「吹き出し表示時」に消費する。後続の TTS 合成が HTTP 204（無音スキップ）となった場合でも、
// 吹き出しテキスト自体はデスクトップに表示されるため、クールダウン消費済みとして扱う。
function claimMonologueAndShow(quote, durationMs) {
  const cooldownEnabled = pluginSettings?.monologue_cooldown_enabled !== false;
  if (!cooldownEnabled) {
    playLupinTyping(quote, [], { kind: 'quote' });
    return;
  }
  const displayMs = Math.max(3000, Number(pluginSettings?.bubble_display_duration_sec || 30) * 1000);
  Promise.resolve(
    invoke('try_claim_monologue_bubble_turn', {
      displayMs,
      cooldownMs: 45000,
      enabled: true,
    })
  )
    .then((allowed) => {
      // 未モック環境 (undefined) は互換のため許可、明示的 false のときのみ間引きスキップ
      if (allowed === false) return;
      playLupinTyping(quote, [], { kind: 'quote' });
    })
    .catch(() => {
      // 通信失敗時は安全側（間引きスキップ）
    });
}

function applyChallengeState(state) {
  activeChallengeState = state && typeof state === 'object' ? state : null;
  const blocked = Boolean(activeChallengeState && activeChallengeState.blocked);
  const isAutomationWarn = isAutomationChallengeWarning(activeChallengeState);
  const wasAutomationWarn = isAutomationChallengeWarningActive;
  isChallengeBlocked = blocked;
  isAutomationChallengeWarningActive = isAutomationWarn;

  // Stage 3 (#97) / #98 整合:
  // automation 由来の停止時のみ赤枠・要確認バッジ・停止警告吹き出しを最優先表示する。
  // manual_login 由来の一時 2FA 中はユーザーが手動ログイン中のため警告を重ねず、通常の未ログイン表示（要ログイン赤枠）へ委ねる。
  if (isAutomationWarn) {
    if (avatarContainer) {
      avatarContainer.classList.remove('limit-safe', 'limit-warn', 'limit-neutral');
      avatarContainer.classList.add('limit-danger');
    }
    if (avatarLimitBadgeEl) {
      avatarLimitBadgeEl.textContent = '要確認';
      avatarLimitBadgeEl.className = 'avatar-limit-badge limit-danger';
      avatarLimitBadgeEl.title = `確認画面検知のため自動連携停止中（${activeChallengeState.reason || ''}）`;
    }
    if (!wasAutomationWarn && document.body.classList.contains('mode-mascot')) {
      const reason = activeChallengeState.reason || '確認画面（CAPTCHA / 本人確認等）を検知しました';
      playLupinTyping(
        `⚠️ ${reason}。アカウント保護のため自動連携を停止しました。セッション画面で手動対応後、トレイメニューの「確認完了・連携を再開」を押してください。`,
        [],
        { kind: 'notice', skipTts: true }
      );
    }
  } else if (wasAutomationWarn) {
    loadUsageLimit(false);
    if (document.body.classList.contains('mode-mascot')) {
      playLupinTyping('確認完了を確認しました。自動連携を再開します。', [], { kind: 'notice', skipTts: true });
    }
  }
}

function applyProviderModelStatusDisplay({ modelName = null, sessionState = 'ready' } = {}) {
  const cleanModel = (typeof modelName === 'string' && modelName.trim()) ? modelName.trim() : null;
  if (cleanModel) {
    lastKnownModelName = cleanModel;
  }
  const effectiveModel = cleanModel || lastKnownModelName;
  const displayModel = effectiveModel || '---';

  const normalizedState =
    sessionState === 'logged_out' ? 'logged_out'
      : (sessionState === 'generating' ? 'generating' : 'ready');

  // Issue #98: Gemini 平常時（待機・ログイン維持）は灰色（limit-neutral: 状態表示なしの明示）
  // 生成中は黄（limit-warn）、未ログイン・automation 要確認は赤（limit-danger）
  const levelClass =
    normalizedState === 'logged_out' ? 'limit-danger'
      : (normalizedState === 'generating' ? 'limit-warn' : 'limit-neutral');
  const statusLabel =
    normalizedState === 'logged_out' ? 'セッション切れ'
      : (normalizedState === 'generating' ? '生成中...' : '待機中');
  const barWidth =
    normalizedState === 'logged_out' ? '0%'
      : (normalizedState === 'generating' ? '60%' : '100%');
  const statusColor =
    normalizedState === 'logged_out' ? 'var(--color-danger)'
      : (normalizedState === 'generating' ? 'var(--color-warn)' : 'var(--color-neutral)');

  if (planBadge) {
    planBadge.textContent = effectiveModel || activeProviderInfo.display_name || 'Gemini';
  }
  if (limitPercentText) {
    limitPercentText.textContent = statusLabel;
    limitPercentText.style.color = statusColor;
  }
  if (limitProgressBar) {
    limitProgressBar.style.width = barWidth;
    limitProgressBar.className = 'progress-bar';
    if (normalizedState === 'generating') {
      limitProgressBar.classList.add('warn');
    } else if (normalizedState === 'logged_out') {
      limitProgressBar.classList.add('danger');
    } else {
      limitProgressBar.classList.add('neutral');
    }
  }
  if (limitResetText) {
    limitResetText.textContent =
      normalizedState === 'logged_out'
        ? 'セッション画面でログインしてください（エラー時は通常ブラウザでアカウント状態を確認）'
        : (effectiveModel ? `モデル: ${effectiveModel}` : 'モデル情報を取得中...');
  }

  // automation 由来チャレンジ停止中は「要確認」の赤枠表示を上書きしない
  if (!isAutomationChallengeWarningActive) {
    if (avatarContainer) {
      avatarContainer.classList.remove('limit-safe', 'limit-warn', 'limit-danger', 'limit-neutral');
      avatarContainer.classList.add(levelClass);
    }
    if (avatarLimitBadgeEl) {
      avatarLimitBadgeEl.textContent = normalizedState === 'logged_out' ? '要ログイン' : displayModel;
      avatarLimitBadgeEl.className = `avatar-limit-badge ${levelClass}`;
      avatarLimitBadgeEl.title = `モデル: ${displayModel} / 状態: ${statusLabel}`;
    }
  }
}

// セッション本体のリアルタイム動作状態同期 (Issue #35, Stage 3 capability 駆動)
async function syncAvatarStateWithMuse() {
  if (isNavigatingForWake) return;
  try {
    const res = await invoke('get_avatar_state');
    if (res) {
      const state = res.state || 'idle';
      const statusText = (res.statusText || '').trim();
      if ('chat_title' in res) {
        updateCurrentChatTitle(res.chat_title);
      }
      if (activeProviderInfo?.capabilities?.supports_model_name_badge === true) {
        const derivedSessionState =
          res.session_state ||
          ((state === 'working' || state === 'making_something' || state === 'waking') ? 'generating' : 'ready');
        applyProviderModelStatusDisplay({
          modelName: res.model_name || null,
          sessionState: derivedSessionState
        });
      }

      // ステータスピル更新: 「リンク済み」「待機中」等の待機テキストやアバター名そのものは表示しない (Issue #35, #57)
      if (avatarStatusPillEl && avatarStatusTextEl) {
        const nameSourceEl = (avatarNameTextEl && avatarNameEl && avatarNameEl.contains(avatarNameTextEl))
          ? avatarNameTextEl
          : avatarNameEl;
        const currentAvatarName = (nameSourceEl?.textContent || '').trim().toLowerCase();
        const normalizedStatus = statusText.replace(/^(\p{Emoji}|[\u2600-\u27BF]|\s)+/gu, '').trim().toLowerCase();
        const isAvatarNameOnly = Boolean(currentAvatarName) && normalizedStatus === currentAvatarName;
        const effectiveStatusText = isAvatarNameOnly ? '' : statusText;
        const isIdleText = effectiveStatusText && /リンク|オンライン|待機|接続|ready|idle|online|connected/i.test(effectiveStatusText);
        if (state === 'idle' || isIdleText) {
          avatarStatusPillEl.classList.add('hidden');
        } else {
          const fallbackByState = {
            working: '作業中',
            making_something: '作成中',
            waking: '起動中',
            milestone_level_up: 'レベルアップ',
          };
          let formattedText = effectiveStatusText || fallbackByState[state] || '';
          if (!formattedText) {
            avatarStatusPillEl.classList.add('hidden');
          } else {
            // Muse側のアイコン(SVG)とテキストが分離しているため、絵文字がない場合は 🛠️ を付与
            const hasEmoji = /^(\p{Emoji}|[\u2600-\u27BF])/u.test(formattedText);
            if (!hasEmoji) {
              formattedText = `🛠️ ${formattedText}`;
            }
            avatarStatusTextEl.textContent = formattedText;
            avatarStatusPillEl.classList.remove('hidden');
          }
        }
      }

      latestMuseSyncedState = state;
      if (isWakingForLiveQuotes && state !== 'idle') {
        return;
      }
      if (state === 'working' || state === 'making_something' || state === 'waking') {
        recordInteraction();
        setAvatarState(state, { force: true });
      } else if (state === 'milestone_level_up') {
        recordInteraction();
        setAvatarState('milestone_level_up', { durationMs: 6000, lockDuration: true, force: true });
      } else if (state === 'idle') {
        // Muse本体の作業が完了して idle に戻った場合、もし保留中の返信メッセージがあれば即座に全文表示
        if (pendingAssistantText && pendingAssistantText !== lastSeenAssistantText) {
          commitPendingAssistantMessage();
        }
        // タッチリアクション中や3分放置アクション中は idle で上書きしない
        if (!isSpecialActionLocked) {
          // Issue #36: 作業完了時の歓喜ポーズを廃止し、直接通常の待機状態(idle)へ戻す
          if (currentAvatarState !== 'idle') {
            setAvatarState('idle');
          }
        }
      }
    }
  } catch (_) {}
}

// ==========================================
// 2. チャットスレッド (R2)
// ==========================================
async function loadChatMessages() {
  if (isNavigatingForWake || isSwitchingThread) return;
  chatSyncIndicator.classList.add('syncing');
  try {
    const messages = await invoke('get_chat_messages', { limit: currentLimit });
    if (isNavigatingForWake || isSwitchingThread) return;
    if (!isWakingForLiveQuotes) {
      renderMessages(messages);
    }

    // 新着アシスタントメッセージの検知 & 会話連動のアバター状態同期 (Issue #106)
    if (Array.isArray(messages)) {
      const inThreadSwitchWindow = Date.now() < threadSwitchIgnoreUntil;
      if (messages.length === 0) {
        if (lastSeenAssistantText === null && !inThreadSwitchWindow) {
          // SPA ロード直後の一瞬の空配列（Muse 起動時）で過去ログを誤爆させないため、
          // 連続2回エラーなく空チャットを観測した時点で「初期履歴0件」と確定する（高速返信レース対策）
          consecutiveEmptyChatPollCount += 1;
          if (consecutiveEmptyChatPollCount >= 2) {
            markEmptyChatBaselineIfUnset();
          }
        }
      } else {
        consecutiveEmptyChatPollCount = 0;
        const userMsgs = messages.filter(m => m.role === 'user');
        const assistantMsgs = messages.filter(m => m.role === 'assistant');
        const latestAssistantObj = assistantMsgs.length > 0 ? assistantMsgs[assistantMsgs.length - 1] : null;
        const latestAssistant = latestAssistantObj ? latestAssistantObj.text : null;
        const latestOptions = latestAssistantObj ? (latestAssistantObj.options || []) : [];

        // Issue #106 シグナル2: user 発話あり・assistant 0 件なら新規チャット1発目の応答待ちと確定
        // （ただしスレッド切替直後の遷移ウィンドウ中は過去回答 DOM の遅延描画待ちのため確定しない）
        if (assistantMsgs.length === 0 && userMsgs.length > 0 && lastSeenAssistantText === null && !inThreadSwitchWindow) {
          markEmptyChatBaselineIfUnset();
        }

        if (latestAssistant) {
          if (lastSeenAssistantText === null) {
            // スレッド切替直後に旧スレッドの最新文が一瞬残っている場合はスキップし、新スレッド側をベースライン化 (Issue #136)
            if (
              threadSwitchIgnorePrevText &&
              inThreadSwitchWindow &&
              latestAssistant === threadSwitchIgnorePrevText
            ) {
              // 切替完了待ち
            } else {
              // 初回起動時 / スレッド切替直後: 過去の最新メッセージを記録するのみ（過去ログをタイピング・読み上げ・未読化しない）
              lastSeenAssistantText = latestAssistant;
              lastCommittedAssistantText = latestAssistant;
            }
          } else if (latestAssistant !== lastSeenAssistantText) {
            const isGeneratingNow =
              latestMuseSyncedState === 'working' ||
              latestMuseSyncedState === 'making_something' ||
              latestMuseSyncedState === 'waking';
            if (inThreadSwitchWindow && !isGeneratingNow) {
              // スレッド切替直後の遅延レンダリング（コードブロック・装飾等の後から描画）による微変化も静かに吸収 (Issue #139)
              if (assistantCommitTimer) {
                clearTimeout(assistantCommitTimer);
                assistantCommitTimer = null;
              }
              lastSeenAssistantText = latestAssistant;
              lastCommittedAssistantText = latestAssistant;
              pendingAssistantText = null;
            } else {
              const textActuallyChanged = latestAssistant !== pendingAssistantText;
              // 新着、またはストリーミング途中のメッセージを受信！
              stopManualDeliveryMonitor();
            if (textActuallyChanged) {
              cancelPendingTtsDebounce();
              lastAssistantTextChangedAt = Date.now();
            }
            pendingAssistantText = latestAssistant;
            const isWakeMsg = isWakingForLiveQuotes || isLiveQuotesResponse(latestAssistant);
            if (!isWakeMsg && textActuallyChanged) recordInteraction();

            // マスコットモード時は即座に吹き出しに最新返答テキストを表示（「考え中…」から最新回答へ即座に更新・シームレス追記）
            // ただしセッション画面前面表示中・クイック入力バー展開中・ウェイク中は吹き出し再生を抑止 (Issue #29, #46, #106, #120)
            if (textActuallyChanged && canDisplayAssistantBubbleNow()) {
              if (!isWakeMsg) playLupinTyping(latestAssistant, latestOptions, { skipTts: true });
            }

            if (textActuallyChanged || !assistantCommitTimer) {
              if (assistantCommitTimer) {
                clearTimeout(assistantCommitTimer);
                assistantCommitTimer = null;
              }

              // テキストの増加・更新が止まって 2.0 秒経過したら「生成完了」とみなして完了リアクションを実行
              assistantCommitTimer = setTimeout(() => {
                commitPendingAssistantMessage({ committedByTimer: true });
              }, 2000);
            }
            }
          } else if (latestOptions.length > 0 && (!currentTypingOptions || currentTypingOptions.length === 0)) {
            // 本文表示後に選択肢ボタンが遅れて描画された場合の追加反映 (Issue #32)
            // 吹き出しが「このメッセージ自体」を表示しているときだけ反映する。
            // （選択肢クリック後の「送信中…」表示中に、回答前メッセージの選択肢が再表示されるのを防ぐ）
            const isShowingThisMessage = currentTypingTargetText === cleanMascotMessageText(latestAssistant);
            if (isShowingThisMessage && !mascotBubble.classList.contains('hidden') && !typingTimer) {
              currentTypingOptions = latestOptions;
              renderMascotOptions(latestOptions);
            }
          }
        }
      }
    }

    const now = new Date();
    footerSyncTime.textContent = `${now.getHours().toString().padStart(2, '0')}:${now.getMinutes().toString().padStart(2, '0')} 同期`;
    statusDot.className = 'status-dot active';
  } catch (err) {
    console.warn('loadChatMessages error:', err);
    consecutiveEmptyChatPollCount = 0;
    // メッセージがまだないか未ログイン
    if (chatMessagesContainer.children.length === 0 || chatMessagesContainer.querySelector('.chat-placeholder')) {
      showEmptyPlaceholder(`${getProviderDisplayName()} のメッセージが見つかりません。セッション画面でログインしてください。`);
      statusDot.className = 'status-dot warning';
    }
  } finally {
    chatSyncIndicator.classList.remove('syncing');
  }
}

function renderMessages(messages) {
  if (!Array.isArray(messages) || messages.length === 0) {
    showEmptyPlaceholder('メッセージはまだありません。');
    return;
  }

  chatMessagesContainer.innerHTML = '';
  messages.forEach(msg => {
    const row = document.createElement('div');
    row.className = `chat-bubble-row ${msg.role === 'user' ? 'user' : 'assistant'}`;

    const bubble = document.createElement('div');
    bubble.className = `chat-bubble ${msg.role === 'user' ? 'user' : 'assistant'}`;
    bubble.textContent = msg.text;

    row.appendChild(bubble);
    chatMessagesContainer.appendChild(row);
  });

  // 最下部へスクロール
  chatMessagesContainer.scrollTop = chatMessagesContainer.scrollHeight;
}

function showEmptyPlaceholder(msg) {
  chatMessagesContainer.innerHTML = `
    <div class="chat-placeholder">
      <p class="placeholder-main">${msg}</p>
      <p class="placeholder-sub">※ ログイン後に [↻] を押すと同期されます</p>
      <button class="btn-login-open" id="btn-open-session-placeholder">🖥️ セッション画面を開く</button>
    </div>
  `;
  const pBtn = document.getElementById('btn-open-session-placeholder');
  if (pBtn) {
    pBtn.addEventListener('click', toggleSessionWindow);
  }
}

// ==========================================
// 3. メッセージ送信 (R3)
// ==========================================
async function handleSendMessage() {
  const text = chatInput.value.trim();
  if (!text) return;

  chatInput.disabled = true;
  btnSendMessage.disabled = true;
  recordInteraction();
  setAvatarState('working');

  // ウェイク待機中などで専用チャットが開かれていた場合、最優先で直前のチャットへ復帰
  if (liveQuotesPrevChatUrl) {
    isWakingForLiveQuotes = false;
    await restoreSessionUrlAfterWake();
  }

  try {
    // 直前の自分メッセージを即時反映（楽観的UI）
    const row = document.createElement('div');
    row.className = 'chat-bubble-row user';
    const bubble = document.createElement('div');
    bubble.className = 'chat-bubble user';
    bubble.textContent = text;
    row.appendChild(bubble);
    chatMessagesContainer.appendChild(row);
    chatMessagesContainer.scrollTop = chatMessagesContainer.scrollHeight;

    chatInput.value = '';
    adjustTextareaHeight();

    // Issue #106 シグナル1: 新規チャット（履歴0件）からの1発目送信時は初回ロード済み扱いへ確定
    markEmptyChatBaselineIfUnset();
    await invoke('send_chat_message', { text });
    startManualDeliveryMonitor();

    // Muse の返信反映のため、1.5 秒後と 4 秒後に再取得
    setTimeout(loadChatMessages, 1500);
    setTimeout(loadChatMessages, 4000);
  } catch (err) {
    console.error('handleSendMessage error:', err);
    alert('メッセージの送信に失敗しました: ' + err);
  } finally {
    chatInput.disabled = false;
    btnSendMessage.disabled = false;
    chatInput.focus();
  }
}

function adjustTextareaHeight() {
  chatInput.style.height = 'auto';
  chatInput.style.height = Math.min(chatInput.scrollHeight, 80) + 'px';
}

// ==========================================
// 4. 利用枠（ウィンドウリミット）＆ セッション自動リカバリ (R5, Issue #52)
// ==========================================
const SLEEP_RESUME_THRESHOLD_MS = 3 * 60 * 1000;
const USAGE_LIMIT_FAILURE_THRESHOLD = 2;

let lastHeartbeatAt = Date.now();
let consecutiveUsageLimitFailures = 0;
let hasAttemptedFallbackReloadInEpisode = false;
let isReloadingSession = false;

async function checkAutoReloadGuards() {
  if (isReloadingSession) {
    return { allowed: false, reason: 'already_reloading' };
  }
  if (isSessionVisible) {
    return { allowed: false, reason: 'session_visible' };
  }
  if (isWakingForLiveQuotes || isNavigatingForWake) {
    return { allowed: false, reason: 'wake_in_progress' };
  }
  if (
    isSendingMessage ||
    latestMuseSyncedState === 'working' ||
    latestMuseSyncedState === 'making_something'
  ) {
    return { allowed: false, reason: 'generating_or_sending' };
  }

  const mainDraft = (chatInput?.value || '').trim();
  const miniDraft = (mascotInputField?.value || '').trim();
  if (mainDraft.length > 0 || miniDraft.length > 0) {
    return { allowed: false, reason: 'mascot_draft_present' };
  }

  try {
    const status = await invoke('get_session_status');
    if (status && status.visible) {
      return { allowed: false, reason: 'session_visible' };
    }
    const safety = await invoke('inspect_session_reload_safety');
    if (safety && safety.isGenerating) {
      return { allowed: false, reason: 'session_generating' };
    }
    if (safety && safety.hasDraft) {
      return { allowed: false, reason: 'session_draft_present' };
    }
  } catch (err) {
    console.warn('[SessionRecovery] safety inspection error:', err);
    return { allowed: false, reason: 'safety_check_error' };
  }

  return { allowed: true, reason: null };
}

async function recoverSessionAndRefetchLimit(triggerReason, options = {}) {
  const isForce = options.force === true;
  if (isReloadingSession) {
    console.info('[SessionRecovery] skipped (already_reloading)', { triggerReason });
    invoke('log_session_recovery_event', {
      event: 'reload_skipped',
      detail: `reason=${triggerReason}, guard=already_reloading`
    }).catch(() => {});
    return { executed: false, skippedReason: 'already_reloading' };
  }

  if (!isForce && triggerReason === 'usage_limit_consecutive_failure' && hasAttemptedFallbackReloadInEpisode) {
    console.info('[SessionRecovery] skipped (episode_limit_reached)', { triggerReason });
    invoke('log_session_recovery_event', {
      event: 'reload_skipped',
      detail: `reason=${triggerReason}, guard=episode_limit_reached`
    }).catch(() => {});
    return { executed: false, skippedReason: 'episode_limit_reached' };
  }

  if (!isForce) {
    const guard = await checkAutoReloadGuards();
    if (!guard.allowed) {
      console.info('[SessionRecovery] skipped by guard', { triggerReason, guardReason: guard.reason });
      invoke('log_session_recovery_event', {
        event: 'reload_skipped',
        detail: `reason=${triggerReason}, guard=${guard.reason}`
      }).catch(() => {});
      return { executed: false, skippedReason: guard.reason };
    }
  }

  if (!isForce && triggerReason === 'usage_limit_consecutive_failure') {
    hasAttemptedFallbackReloadInEpisode = true;
  }

  isReloadingSession = true;
  try {
    console.info('[SessionRecovery] starting session reload', { triggerReason, force: isForce });
    const res = await invoke('reload_session', { reason: triggerReason, force: isForce });
    if (!res || !res.executed) {
      console.info('[SessionRecovery] reload skipped by backend', { triggerReason, res });
      return res || { executed: false, skippedReason: 'backend_skipped' };
    }

    if (!res.url_matched) {
      console.warn('[SessionRecovery] chat URL changed across reload', {
        triggerReason,
        beforeUrl: res.before_url,
        afterUrl: res.after_url
      });
    }

    if (res.ready) {
      console.info('[SessionRecovery] reload ready; refetching usage limit', {
        triggerReason,
        urlMatched: res.url_matched,
        afterUrl: res.after_url
      });
      await loadUsageLimit(true, { skipFallbackReload: true, allowDuringReload: true });
    } else {
      console.warn('[SessionRecovery] reload finished without chat ready', { triggerReason, res });
    }
    return res;
  } catch (err) {
    console.warn('[SessionRecovery] reload error:', err);
    invoke('log_session_recovery_event', {
      event: 'reload_error',
      detail: `reason=${triggerReason}, error=${err?.message || String(err)}`
    }).catch(() => {});
    return { executed: false, success: false, error: String(err) };
  } finally {
    isReloadingSession = false;
  }
}

async function loadUsageLimit(forceRefresh = false, options = {}) {
  if (isReloadingSession && !options.allowDuringReload) return;

  // 利用枠ゲージ非対応・モデル名バッジ対応プロバイダ（Gemini 等）はモデル名＆3状態枠表示へ委譲
  if (activeProviderInfo?.capabilities?.supports_usage_limit === false) {
    try {
      const st = await invoke('get_avatar_state');
      if (st && typeof st === 'object') {
        const s = st.state || 'idle';
        const sessionState =
          st.session_state ||
          ((s === 'working' || s === 'making_something' || s === 'waking') ? 'generating' : 'ready');
        applyProviderModelStatusDisplay({
          modelName: st.model_name || null,
          sessionState
        });
      }
    } catch (err) {
      console.warn('loadUsageLimit(model badge mode) error:', err);
    }
    return;
  }

  let fetchedValid = false;
  try {
    const limit = await invoke('get_usage_limit', { forceRefresh });
    if (limit) {
      planBadge.textContent = limit.plan_name || '無料プラン';

      if (limit.remaining_percent !== null && limit.remaining_percent !== undefined) {
        fetchedValid = true;
        const pct = limit.remaining_percent;
        limitPercentText.textContent = `残 ${pct}%`;
        limitProgressBar.style.width = `${pct}%`;

        limitProgressBar.className = 'progress-bar';
        let limitLevel = 'safe';
        if (pct >= 80) {
          limitLevel = 'safe';
          limitPercentText.style.color = 'var(--color-safe)';
        } else if (pct >= 30) {
          limitLevel = 'warn';
          limitProgressBar.classList.add('warn');
          limitPercentText.style.color = 'var(--color-warn)';
        } else {
          limitLevel = 'danger';
          limitProgressBar.classList.add('danger');
          limitPercentText.style.color = 'var(--color-danger)';
        }

        // マスコットのアバター外枠色とグロー効果を連動 (Issue #19)
        // automation 由来チャレンジ停止中は「要確認」の赤枠表示を上書きしない (Issue #95, #98)
        if (!isAutomationChallengeWarningActive) {
          if (avatarContainer) {
            avatarContainer.classList.remove('limit-safe', 'limit-warn', 'limit-danger', 'limit-neutral');
            avatarContainer.classList.add(`limit-${limitLevel}`);
          }

          // ネームプレート内の % バッジを更新 (Issue #19)
          if (avatarLimitBadgeEl) {
            avatarLimitBadgeEl.textContent = `${pct}%`;
            avatarLimitBadgeEl.className = `avatar-limit-badge limit-${limitLevel}`;
            avatarLimitBadgeEl.title = `利用可能枠: 残り ${pct}% (${limit.reset_text || ''})`;
          }
        }
      } else {
        if (limit.used_percent !== null && limit.used_percent !== undefined) {
          fetchedValid = true;
        }
        // すでに有効なパーセントが表示されている場合は '--%' で消さず維持
        const curBadge = avatarLimitBadgeEl ? avatarLimitBadgeEl.textContent.trim() : '';
        if (!curBadge || curBadge === '--%') {
          limitPercentText.textContent = '--%';
          limitProgressBar.style.width = '0%';
          if (avatarContainer && !isAutomationChallengeWarningActive) {
            avatarContainer.classList.remove('limit-safe', 'limit-warn', 'limit-danger', 'limit-neutral');
          }
          if (avatarLimitBadgeEl && !isAutomationChallengeWarningActive) {
            avatarLimitBadgeEl.textContent = '--%';
            avatarLimitBadgeEl.className = 'avatar-limit-badge';
          }
        }
      }

      limitResetText.textContent = limit.reset_text || '利用枠情報未取得';
    }
  } catch (err) {
    console.warn('loadUsageLimit error:', err);
  }

  if (fetchedValid) {
    if (consecutiveUsageLimitFailures > 0 || options.allowDuringReload) {
      invoke('log_session_recovery_event', {
        event: 'usage_limit_refetch_ok',
        detail: `after_failures=${consecutiveUsageLimitFailures}`
      }).catch(() => {});
    }
    consecutiveUsageLimitFailures = 0;
    hasAttemptedFallbackReloadInEpisode = false;
  } else if (forceRefresh && !isSessionVisible) {
    consecutiveUsageLimitFailures += 1;
    console.warn('[SessionRecovery] forced usage limit fetch failed', {
      consecutiveUsageLimitFailures,
      hasAttemptedFallbackReloadInEpisode
    });
    invoke('log_session_recovery_event', {
      event: 'usage_limit_fetch_failed',
      detail: `consecutive=${consecutiveUsageLimitFailures}, fallback_used=${hasAttemptedFallbackReloadInEpisode}`
    }).catch(() => {});

    if (
      !options.skipFallbackReload &&
      !hasAttemptedFallbackReloadInEpisode &&
      consecutiveUsageLimitFailures >= USAGE_LIMIT_FAILURE_THRESHOLD
    ) {
      await recoverSessionAndRefetchLimit('usage_limit_consecutive_failure');
    }
  }

  checkForAppUpdate(false);
}

// ==========================================
// 5. ウィンドウ・セッション・サイズ制御 (R4, R6, R7)
// ==========================================
async function toggleSessionWindow() {
  try {
    if (isSessionVisible) {
      await invoke('hide_session');
      isSessionVisible = false;
      setTimeout(() => loadUsageLimit(true), 300);
    } else {
      if (liveQuotesPrevChatUrl) {
        isWakingForLiveQuotes = false;
        await restoreSessionUrlAfterWake();
      }
      hideMascotBubble();
      await invoke('open_or_show_session');
      isSessionVisible = true;
    setTimeout(() => loadUsageLimit(false), 800);
    }
    updateSessionStatus();
  } catch (err) {
    console.error('toggleSessionWindow error:', err);
  }
}

async function updateSessionStatus() {
  try {
    const status = await invoke('get_session_status');
    isSessionVisible = Boolean(status && status.visible);
    isSessionFocused = typeof status?.focused === 'boolean'
      ? status.focused
      : isSessionVisible;
    if (isSessionFocused) {
      clearMascotOriginatedReplyPending();
    }
    syncMascotChatNameDisplays();
    if (isSessionVisible) {
      clearUnreadBadge();
    }
  } catch (err) {
    console.warn('updateSessionStatus error:', err);
  }
}

async function toggleSizeMode() {
  try {
    const newMode = await invoke('toggle_size_mode');
    applySizeMode(newMode);
  } catch (err) {
    console.error('toggleSizeMode error:', err);
  }
}

async function enterMascotMode() {
  try {
    const newMode = await invoke('enter_mascot_mode');
    applySizeMode(newMode);
    recordInteraction();
    setAvatarState('waking', { durationMs: 3500 });
  } catch (err) {
    console.error('enterMascotMode error:', err);
  }
}

/**
 * WebView2 でウィンドウ非表示時に :hover 相当の状態が残留するのを防ぐため、
 * JS 管理のホバークラス (.is-hovered) を明示的にリセットする (Issue #61)
 */
function clearMascotHoverState() {
  [avatarColumn, avatarContainer, mascotRestoreBtn, btnMascotQuickInput].forEach((el) => {
    if (el) el.classList.remove('is-hovered');
  });
}

async function restoreFromMascot() {
  try {
    clearMascotHoverState();
    hideMascotBubble();
    clearUnreadBadge();
    if (liveQuotesPrevChatUrl) {
      isWakingForLiveQuotes = false;
      await restoreSessionUrlAfterWake();
    }
    isSessionVisible = true;
    // 中・小画面の代わりにセッションウィンドウ（公式画面）を前面表示
    await invoke('open_or_show_session');
  } catch (err) {
    console.error('restoreFromMascot to session error:', err);
  }
}

// （温存）旧ガジェット中・小画面への復元処理
async function restoreToLegacyGadget() {
  try {
    const newMode = await invoke('restore_from_mascot');
    applySizeMode(newMode);
  } catch (err) {
    console.error('restoreToLegacyGadget error:', err);
  }
}

function applySizeMode(mode) {
  document.body.classList.remove('mode-small', 'mode-large', 'mode-mascot');
  if (mode === 'mascot') {
    document.body.classList.add('mode-mascot');
    scheduleSyncMascotHitRects();
    flushPendingUpdateBubble(300);
  } else if (mode === 'large') {
    document.body.classList.add('mode-large');
    hideMascotBubble();
    closeMascotInput();
  } else {
    document.body.classList.add('mode-small');
    hideMascotBubble();
    closeMascotInput();
  }
}

function applyMascotScale(scale) {
  document.body.classList.remove('scale-small', 'scale-standard', 'scale-large');
  const validScale = (scale === 'large' || scale === 'small') ? scale : 'standard';
  document.body.classList.add(`scale-${validScale}`);
  scheduleSyncMascotHitRects();
}

// ==========================================
// 初期化 & イベントリスナー
// ==========================================
window.addEventListener('DOMContentLoaded', async () => {
  // ウィンドウドラッグ（通常ヘッダー）
  dragHeader.addEventListener('mousedown', (e) => {
    if (e.target.closest('.header-controls') || e.target.closest('.avatar-wrapper')) return;
    invoke('drag_window').catch(console.error);
  });

  // マスコットモード時のアバタードラッグ＆クリック分離制御
  let isPointerDownOnAvatar = false;
  let isDraggingAvatar = false;
  let avatarDownX = 0;
  let avatarDownY = 0;

  // ネームプレート（ラッキー 50%）: ドラッグとクリックを分離して手動即時リフレッシュを確実に発火
  if (avatarNameEl) {
    let nameMouseDownPos = null;
    avatarNameEl.addEventListener('pointerdown', (e) => {
      if (e.target && e.target.closest && e.target.closest('#avatar-update-badge')) return;
      if (e.button !== 0) return;
      nameMouseDownPos = { x: e.screenX, y: e.screenY, time: Date.now() };
    });

    avatarNameEl.addEventListener('pointermove', (e) => {
      if (!nameMouseDownPos) return;
      const dist = Math.hypot(e.screenX - nameMouseDownPos.x, e.screenY - nameMouseDownPos.y);
      if (dist > 5) {
        nameMouseDownPos = null;
        if (document.body.classList.contains('mode-mascot')) {
          invoke('drag_window').then(() => {
            setTimeout(updateMascotBubbleDirection, 40);
          }).catch(console.error);
        }
      }
    });

    avatarNameEl.addEventListener('pointerup', (e) => {
      if (e.target && e.target.closest && e.target.closest('#avatar-update-badge')) return;
      if (!nameMouseDownPos) return;
      const dist = Math.hypot(e.screenX - nameMouseDownPos.x, e.screenY - nameMouseDownPos.y);
      const elapsed = Date.now() - nameMouseDownPos.time;
      nameMouseDownPos = null;
      // 5px 以内の移動かつ 500ms 以内の押下なら「クリック」と判定して手動即時リフレッシュを実行！
      if (dist <= 5 && elapsed < 500) {
        avatarNameEl.classList.remove('refreshing');
        void avatarNameEl.offsetWidth; // リフロー
        avatarNameEl.classList.add('refreshing');
        setTimeout(() => avatarNameEl.classList.remove('refreshing'), 600);
        loadUsageLimit(true);
      }
    });
  }

  // アップデート通知バッジクリック（配布ページを開く）(Issue #70)
  if (avatarUpdateBadgeEl) {
    avatarUpdateBadgeEl.addEventListener('pointerdown', (e) => {
      e.stopPropagation();
    });
    avatarUpdateBadgeEl.addEventListener('pointerup', (e) => {
      e.stopPropagation();
    });
    avatarUpdateBadgeEl.addEventListener('click', (e) => {
      e.stopPropagation();
      invoke('open_release_page').catch(console.error);
    });
  }

  // アバター本体（avatarContainer）: 押下開始
  avatarContainer.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    if (e.target.closest('#mascot-restore-btn') || e.target.closest('#btn-fetch-avatar')) return;
    isPointerDownOnAvatar = true;
    isDraggingAvatar = false;
    avatarDownX = e.screenX;
    avatarDownY = e.screenY;
  });

  window.addEventListener('mousemove', (e) => {
    if (!isPointerDownOnAvatar || isDraggingAvatar) return;
    const dx = e.screenX - avatarDownX;
    const dy = e.screenY - avatarDownY;
    if (Math.hypot(dx, dy) > 6) {
      isDraggingAvatar = true;
      if (document.body.classList.contains('mode-mascot')) {
        invoke('drag_window').then(() => {
          isPointerDownOnAvatar = false;
          isDraggingAvatar = false;
          // ドラッグ終了時にカーソルがアバター上に残っている場合はホバー表示を復元 (Issue #62)
          [avatarColumn, avatarContainer, mascotRestoreBtn, btnMascotQuickInput].forEach((el) => {
            if (el && typeof el.matches === 'function' && el.matches(':hover')) {
              el.classList.add('is-hovered');
            }
          });
          setTimeout(updateMascotBubbleDirection, 40);
        }).catch(console.error);
      }
    }
  });

  // ドラッグ終了またはクリック判定
  window.addEventListener('mouseup', () => {
    if (isPointerDownOnAvatar) {
      const wasDragging = isDraggingAvatar;
      isPointerDownOnAvatar = false;
      isDraggingAvatar = false;

      // 6px 未満の移動で離した場合はクリックとして実行
      if (!wasDragging) {
        handleAvatarClickAction();
      } else if (document.body.classList.contains('mode-mascot')) {
        setTimeout(updateMascotBubbleDirection, 40);
      }
    }
  });

  // フォーカス喪失時・マウス離脱時にドラッグ状態を確実に完全リセット
  window.addEventListener('blur', () => {
    isPointerDownOnAvatar = false;
    isDraggingAvatar = false;
  });

  // F12 キーで開発者ツールを開くショートカット
  window.addEventListener('keydown', (e) => {
    if (e.key === 'F12') {
      invoke('open_mascot_devtools').catch(() => {});
    }
  });

  // 最小化ボタン（マスコットモードへ移行）
  btnMinimize.addEventListener('click', enterMascotMode);

  // マスコット復元ボタン
  if (mascotRestoreBtn) {
    mascotRestoreBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      restoreFromMascot();
    });
  }

  // ホバー状態管理 (Issue #61: ウィンドウ非表示時の :hover 残留防止 / Issue #62: ドラッグ後の復帰)
  [avatarColumn, avatarContainer, mascotRestoreBtn, btnMascotQuickInput].forEach((el) => {
    if (!el) return;
    el.addEventListener('pointerenter', () => {
      if (!isDraggingAvatar) el.classList.add('is-hovered');
    });
    el.addEventListener('pointermove', () => {
      if (!isDraggingAvatar && !el.classList.contains('is-hovered')) {
        el.classList.add('is-hovered');
      }
    });
    el.addEventListener('pointerleave', () => el.classList.remove('is-hovered'));
  });
  window.addEventListener('blur', clearMascotHoverState);
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) clearMascotHoverState();
  });

  // 吹き出しクリック（アップデート通知時は配布ページを開く、通常時は通常画面へ復帰）
  if (mascotBubble) {
    mascotBubble.addEventListener('click', (e) => {
      if (
        e.target?.closest?.('#btn-bubble-close') ||
        e.target?.closest?.('#mascot-bubble-options') ||
        e.target?.closest?.('#mascot-tts-status')
      ) return;
      if (currentBubbleKind === 'update') {
        const ver = currentUpdateBubbleVersion || currentUpdateInfo?.latest_version || null;
        hideMascotBubble();
        sendUpdateNotificationAction('open', ver);
        return;
      }
      restoreFromMascot();
    });
  }

  // TTS ステータスバッジクリック（準備中・再生中なら吹き出しを残したまま音声のみ停止）(Issue #74)
  if (mascotTtsStatusEl) {
    mascotTtsStatusEl.addEventListener('click', (e) => {
      e.stopPropagation();
      const st = mascotTtsStatusEl.dataset.ttsState;
      if (st === 'preparing' || st === 'playing') {
        stopTtsPlayback();
      }
    });
  }

  // 吹き出し閉じるボタン
  if (btnBubbleClose) {
    btnBubbleClose.addEventListener('click', (e) => {
      e.stopPropagation();
      if (currentBubbleKind === 'update') {
        const ver = currentUpdateBubbleVersion || currentUpdateInfo?.latest_version || null;
        sendUpdateNotificationAction('dismiss', ver);
      }
      hideMascotBubble();
    });
  }

  // 閉じる
  btnClose.addEventListener('click', () => invoke('close_window'));

  // ブラウザで開く (R6)
  btnOpenBrowser.addEventListener('click', () => invoke('open_in_browser'));

  // セッション表示 / 非表示トグル
  btnToggleSession.addEventListener('click', toggleSessionWindow);

  // サイズ切替 (R7)
  btnToggleSize.addEventListener('click', toggleSizeMode);

  // すべて即時同期（直列実行で確実に取得）
  btnRefreshAll.addEventListener('click', async () => {
    btnRefreshAll.style.transform = 'rotate(180deg)';
    setTimeout(() => { btnRefreshAll.style.transform = ''; }, 300);
    await runHealthCheck();
    await loadChatMessages();
    await loadAvatar(false);
    await loadUsageLimit(true);
  });

  // アバタークリック制御（シングルクリック: つついて喜ぶリアクション / ダブルクリック: 画面復元）
  let avatarClickTimer = null;
  let avatarClickCount = 0;

  function handleAvatarClickAction() {
    recordInteraction();
    avatarClickCount++;
    if (avatarClickCount === 1) {
      avatarClickTimer = setTimeout(() => {
        avatarClickCount = 0;
        // シングルクリック: つついて反応（setting.json の touch_reaction_duration_sec 秒間維持 + つぶやき）
        const touchDurationMs = Math.max(1, Number(pluginSettings.touch_reaction_duration_sec) || 8) * 1000;
        setAvatarState('milestone_level_up', { durationMs: touchDurationMs, lockDuration: true, force: true });
        playTouchReactionSound();
        if (document.body.classList.contains('mode-mascot') && touchReactionsList.length > 0) {
          const reaction = touchReactionsList[Math.floor(Math.random() * touchReactionsList.length)];
          playLupinTyping(reaction, [], { kind: 'quote' });
        }
      }, 260);
    } else if (avatarClickCount >= 2) {
      clearTimeout(avatarClickTimer);
      avatarClickCount = 0;
      // ダブルクリック: 通常画面（またはセッション）へ復元
      if (document.body.classList.contains('mode-mascot')) {
        restoreFromMascot();
      } else {
        openOrShowSession();
      }
    }
  }

  // 全画面で標準のブラウザコンテキストメニュー（再読み込み等）を抑止
  window.addEventListener('contextmenu', (e) => {
    e.preventDefault();
  });

  // マスコットモード時の右クリック: クイック入力バーのトグル (Issue #27)
  const handleMascotContextMenu = (e) => {
    recordInteraction();
    if (document.body.classList.contains('mode-mascot')) {
      e.preventDefault();
      e.stopPropagation();
      toggleMascotInput();
    }
  };
  avatarContainer.addEventListener('contextmenu', handleMascotContextMenu);
  if (mascotBubble) {
    mascotBubble.addEventListener('contextmenu', handleMascotContextMenu);
  }

  // クイックミニ入力バー イベント登録 (Issue #27)
  if (btnMascotQuickInput) {
    btnMascotQuickInput.addEventListener('mousedown', (e) => {
      e.stopPropagation();
    });
    btnMascotQuickInput.addEventListener('click', (e) => {
      e.stopPropagation();
      e.preventDefault();
      toggleMascotInput();
    });
  }
  if (btnMascotInputMic) {
    btnMascotInputMic.addEventListener('mousedown', (e) => {
      e.stopPropagation();
    });
    btnMascotInputMic.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      e.stopPropagation();
      cleanupMicLongPress();
      suppressNextMicClick = false;
      if (isSttRecording || isSttStarting || isSttTranscribing) return;
      toggleSttRecordingMode();
    });
    btnMascotInputMic.addEventListener('pointerdown', (e) => {
      if (e.button !== 0 && e.pointerType === 'mouse') return;
      e.stopPropagation();
      suppressNextMicClick = false;
      if (getSttRecordingMode() === 'ptt') {
        e.preventDefault();
        if (isSttRecording || isSttStarting || isSttTranscribing) return;
        cleanupPttListeners();
        const onRelease = () => {
          cleanupPttListeners();
          stopAndTranscribeMascotStt('ptt_release');
        };
        window.addEventListener('pointerup', onRelease, { once: true });
        window.addEventListener('pointercancel', onRelease, { once: true });
        pttReleaseCleanup = () => {
          window.removeEventListener('pointerup', onRelease);
          window.removeEventListener('pointercancel', onRelease);
        };
        startMascotSttRecording();
        return;
      }

      // トグルモード時は長押し (MIC_MODE_LONG_PRESS_MS) で PTT へ切替（録音中は無視）
      if (isSttRecording || isSttStarting || isSttTranscribing || isSttModeSwitching) return;
      cleanupMicLongPress();
      let longPressFired = false;
      const onPressEnd = () => {
        if (!longPressFired) {
          cleanupMicLongPress();
        } else {
          // ポインタがボタン外に出て click が発生しないケースでも残留フラグをリセット
          setTimeout(() => {
            suppressNextMicClick = false;
          }, 50);
        }
      };
      const onLeave = () => {
        if (!longPressFired) {
          cleanupMicLongPress();
        }
      };
      micLongPressTimer = setTimeout(() => {
        micLongPressTimer = null;
        longPressFired = true;
        suppressNextMicClick = true;
        cleanupMicLongPress();
        window.addEventListener(
          'pointerup',
          () => {
            setTimeout(() => {
              suppressNextMicClick = false;
            }, 50);
          },
          { once: true }
        );
        toggleSttRecordingMode();
      }, MIC_MODE_LONG_PRESS_MS);
      window.addEventListener('pointerup', onPressEnd, { once: true });
      window.addEventListener('pointercancel', onPressEnd, { once: true });
      btnMascotInputMic.addEventListener('pointerleave', onLeave, { once: true });
      micLongPressCleanup = () => {
        window.removeEventListener('pointerup', onPressEnd);
        window.removeEventListener('pointercancel', onPressEnd);
        btnMascotInputMic.removeEventListener('pointerleave', onLeave);
      };
    });
    btnMascotInputMic.addEventListener('click', (e) => {
      e.stopPropagation();
      e.preventDefault();
      if (suppressNextMicClick) {
        suppressNextMicClick = false;
        return;
      }
      if (getSttRecordingMode() === 'ptt') return;
      toggleMascotSttRecording();
    });
  }

  // 吹き出し表示中のキー判定・クイック入力起動およびキーボード PTT 制御 (Issue #84 / 吹き出しクイック起動)
  const NON_CHAR_MODIFIER_OR_CONTROL_KEYS = new Set([
    'Shift', 'Control', 'Alt', 'Meta', 'OS', 'AltGraph',
    'CapsLock', 'NumLock', 'ScrollLock', 'Fn', 'FnLock',
    'Super', 'Hyper', 'Symbol', 'SymbolLock', 'Dead', 'Unidentified',
  ]);
  const classifyBubbleQuickOpenKey = (e, options = {}) => {
    const key = typeof e?.key === 'string' ? e.key : '';
    if (key === 'Escape') {
      return { action: 'close_bubble' };
    }
    if (options.isPttKey) {
      return { action: 'open_ptt' };
    }
    if (e?.ctrlKey || e?.altKey || e?.metaKey) {
      return { action: 'ignore' };
    }
    if (NON_CHAR_MODIFIER_OR_CONTROL_KEYS.has(key)) {
      return { action: 'ignore' };
    }
    if (key === 'Process' || e?.isComposing) {
      return { action: 'open_ime' };
    }
    const activeTag = options.activeTag || '';
    if (activeTag === 'BUTTON' && (key === 'Enter' || key === ' ')) {
      return { action: 'ignore' };
    }
    if ([...key].length === 1) {
      const cp = key.codePointAt(0) ?? 0;
      if (cp >= 0x20 && cp !== 0x7f) {
        return { action: 'open_char', text: key };
      }
    }
    if (key === 'Enter') {
      return { action: 'open_empty' };
    }
    return { action: 'ignore' };
  };

  if (typeof window.__MASCOT_PTT_KEY_LISTENERS_CLEANUP__ === 'function') {
    window.__MASCOT_PTT_KEY_LISTENERS_CLEANUP__();
  }
  const handlePttKeyDown = (e) => {
    if (e.key === 'Escape' && (isSttRecording || isSttStarting)) {
      e.preventDefault();
      cancelMascotSttRecording();
      clearMascotSttStatus();
      return;
    }

    const isInputBarHidden = !mascotInputBar || mascotInputBar.classList.contains('hidden');
    const isBubbleVisible = Boolean(
      document.body.classList.contains('mode-mascot')
      && !isSessionVisible
      && mascotBubble
      && !mascotBubble.classList.contains('hidden')
      && isInputBarHidden
    );
    const activeEl = document.activeElement;
    const activeTag = activeEl && typeof activeEl.tagName === 'string' ? activeEl.tagName.toUpperCase() : '';
    const isEditableFocus = Boolean(
      activeEl && (activeTag === 'INPUT' || activeTag === 'TEXTAREA' || activeTag === 'SELECT' || activeEl.isContentEditable)
    );
    const isPttConfiguredKey = Boolean(
      pluginSettings?.stt?.enabled === true
      && getSttRecordingMode() === 'ptt'
      && !e.isComposing
      && e.code === getSttPttKeyCode()
    );

    if (isBubbleVisible && !isEditableFocus) {
      const decision = classifyBubbleQuickOpenKey(e, {
        isPttKey: isPttConfiguredKey,
        activeTag,
      });
      if (decision.action === 'close_bubble') {
        e.preventDefault();
        hideMascotBubble();
        return;
      }
      if (decision.action === 'open_ptt') {
        if (e.repeat || isSttRecording || isSttStarting || isSttTranscribing) return;
        e.preventDefault();
        openMascotInput();
        isKeyboardPttActive = true;
        startMascotSttRecording();
        return;
      }
      if (decision.action === 'open_char') {
        if (e.repeat) return;
        e.preventDefault();
        openMascotInput({ initialText: decision.text });
        return;
      }
      if (decision.action === 'open_ime') {
        if (e.repeat) return;
        openMascotInput();
        return;
      }
      if (decision.action === 'open_empty') {
        if (e.repeat) return;
        e.preventDefault();
        openMascotInput();
        return;
      }
      return;
    }

    if (pluginSettings?.stt?.enabled !== true) return;
    if (getSttRecordingMode() !== 'ptt') return;
    if (isInputBarHidden) return;
    if (e.isComposing || e.repeat) return;
    if (e.code !== getSttPttKeyCode()) return;
    if (isSttRecording || isSttStarting || isSttTranscribing) return;

    e.preventDefault();
    isKeyboardPttActive = true;
    startMascotSttRecording();
  };
  const handlePttKeyUp = (e) => {
    if (!isKeyboardPttActive) return;
    if (e.code !== getSttPttKeyCode()) return;
    e.preventDefault();
    isKeyboardPttActive = false;
    stopAndTranscribeMascotStt('ptt_release');
  };
  const handlePttWindowBlur = () => {
    if (isKeyboardPttActive) {
      isKeyboardPttActive = false;
      cancelMascotSttRecording();
      clearMascotSttStatus();
    }
  };
  window.addEventListener('keydown', handlePttKeyDown);
  window.addEventListener('keyup', handlePttKeyUp);
  window.addEventListener('blur', handlePttWindowBlur);
  window.__MASCOT_PTT_KEY_LISTENERS_CLEANUP__ = () => {
    window.removeEventListener('keydown', handlePttKeyDown);
    window.removeEventListener('keyup', handlePttKeyUp);
    window.removeEventListener('blur', handlePttWindowBlur);
  };
  if (btnMascotInputSend) {
    btnMascotInputSend.addEventListener('click', (e) => {
      e.stopPropagation();
      sendMascotQuickMessage();
    });
  }
  if (btnMascotInputClose) {
    btnMascotInputClose.addEventListener('click', (e) => {
      e.stopPropagation();
      closeMascotInput();
    });
  }
  if (mascotInputField) {
    // 日本語IME入力および通常文字入力で確実にカタカタ打鍵音を再生
    mascotInputField.addEventListener('input', () => {
      playTypingSound();
      if (activeShortcutPrompt && mascotInputField.value !== activeShortcutPrompt) {
        resetMascotShortcutSelection();
      }
    });
    mascotInputField.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        if (e.isComposing) return;
        e.preventDefault();
        sendMascotQuickMessage();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        closeMascotInput();
      } else if (e.key === 'Backspace' || e.key === 'Delete' || (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey)) {
        playTypingSound();
      }
    });
  }
  if (btnFetchAvatar) {
    btnFetchAvatar.addEventListener('click', (e) => {
      e.stopPropagation();
      loadAvatar(true);
    });
  }

  // 未読バッジクリック時: 既読クリアしてセッション画面を開く (Issue #20)
  if (unreadBadgeEl) {
    unreadBadgeEl.addEventListener('click', (e) => {
      e.stopPropagation();
      clearUnreadBadge();
      restoreFromMascot();
    });
  }

  // セッション画面が前面化・開かれた際の未読クリアイベントを受信 (Issue #20, Issue #29)
  if (window.__TAURI__ && window.__TAURI__.event && typeof window.__TAURI__.event.listen === 'function') {
    window.__TAURI__.event.listen('clear-unread', () => {
      isSessionVisible = true;
      isSessionFocused = true;
      clearMascotOriginatedReplyPending();
      clearMascotHoverState();
      hideMascotBubble();
      clearUnreadBadge();
    });
    window.__TAURI__.event.listen('session-visibility-changed', (event) => {
      isSessionVisible = !!event.payload;
      isSessionFocused = isSessionVisible;
      if (isSessionFocused) {
        clearMascotOriginatedReplyPending();
      }
      clearMascotHoverState();
      syncMascotChatNameDisplays();
      if (isSessionVisible) {
        hideMascotBubble();
        clearUnreadBadge();
      } else {
        // セッション画面からマスコット画面に戻った瞬間、最新のチャット名・状態と利用枠を自動同期 (Issue #33, #94)
        syncAvatarStateWithMuse();
        loadUsageLimit(true);
        flushPendingUpdateBubble(300);
      }
    });
    // GUI設定画面で設定が保存された際のホットリロード即時反映 (Issue #13, #80)
    window.__TAURI__.event.listen('settings-updated', () => {
      refreshPluginConfigs();
      loadLipsyncPack();
    });
    // マスコットのスケール変更イベントを受信 (Issue #25)
    window.__TAURI__.event.listen('mascot-scale-changed', (event) => {
      applyMascotScale(event.payload);
    });
    // セッション画面リロード完了イベントを受信（手動トレイ操作・スリープ復帰等）(Issue #52, Stage 2)
    window.__TAURI__.event.listen('session-reloaded', (event) => {
      const payload = event?.payload || {};
      console.info('[SessionRecovery] session-reloaded event', payload);
      // スリープ復帰やリロード時は期限切れになり得る古い TTS リースを確実に破棄
      if (payload.reason === 'sleep_resume' || payload.reason === 'os_power_resume') {
        stopTtsPlayback();
      }
      if (!isReloadingSession && !isChallengeBlocked && payload.executed && payload.ready) {
        loadUsageLimit(true, { skipFallbackReload: true });
      }
    });
    // チャレンジ停止ゲート状態変更イベント (Stage 2)
    window.__TAURI__.event.listen('challenge-state-changed', (event) => {
      applyChallengeState(event?.payload);
    });
    // アダプタ12メソッド欠落警告イベント (Stage 2)
    window.__TAURI__.event.listen('bridge-contract-warning', (event) => {
      const missing = event?.payload?.missing || [];
      if (Array.isArray(missing) && missing.length > 0 && document.body.classList.contains('mode-mascot')) {
        playLupinTyping(
          `⚠️ セッションブリッジの初期化が不完全です（欠落: ${missing.join(', ')}）。トレイから「セッションを再読み込み」をお試しください。`,
          [],
          { kind: 'notice', skipTts: true }
        );
      }
    });
    // レート制限永続ファイル破損時の安全復旧通知 (Stage 2)
    window.__TAURI__.event.listen('rate-limiter-corrupted', (event) => {
      const msg = event?.payload?.message;
      if (msg && document.body.classList.contains('mode-mascot')) {
        playLupinTyping(`⚠️ ${msg}`, [], { kind: 'notice', skipTts: true });
      }
    });
    // 起動時縮退運転警告（MCP ポート競合・ホットキー登録失敗等）(Stage 3)
    window.__TAURI__.event.listen('startup-warning', (event) => {
      const msg = event?.payload?.message;
      if (msg && document.body.classList.contains('mode-mascot')) {
        playLupinTyping(`⚠️ ${msg}`, [], { kind: 'notice', skipTts: true });
      }
    });
    // MCP 送信の「送信中」滞留・配信未確認通知 (Issue #113)
    window.__TAURI__.event.listen('delivery-stall-notice', (event) => {
      const msg = event?.payload?.message;
      if (msg) {
        showDeliveryStallNoticeBubble(msg);
      }
    });
    // 手動アバター名変更イベント（Gemini 等）(Stage 3)
    window.__TAURI__.event.listen('avatar-name-changed', (event) => {
      const fallbackName = activeProviderInfo?.default_avatar_name || 'Gemini';
      const nextName = (typeof event?.payload === 'string' && event.payload.trim())
        ? event.payload.trim()
        : fallbackName;
      if (avatarNameTextEl) {
        avatarNameTextEl.textContent = nextName;
      } else if (avatarNameEl) {
        avatarNameEl.textContent = nextName;
      }
    });
    // アップデート通知設定変更イベントを受信 (Issue #70)
    window.__TAURI__.event.listen('update-notify-config-changed', (event) => {
      const payload = event?.payload;
      if (payload && typeof payload === 'object') {
        applyUpdateBadgeState(payload);
        if (!payload.notify_enabled) {
          pendingUpdateBubbleVersion = null;
          if (currentBubbleKind === 'update') {
            hideMascotBubble();
          }
        }
      }
    });
    // speech.cpp PCM ストリーミングチャンク受信 (Issue #118)
    window.__TAURI__.event.listen('tts-pcm-chunk', (event) => {
      const payload = event?.payload;
      if (!payload || typeof payload !== 'object' || !payload.stream_id) return;
      const handler = ttsPcmStreamHandlers.get(payload.stream_id);
      if (handler) {
        handler(payload);
      }
    });
    // 案 4 Phase 1a: 設定画面からの純粋な感情表示プレビュー受信（TTS/吹き出しなし） (Issue #128)
    window.__TAURI__.event.listen('preview-emotion-expression', (event) => {
      const payload = event?.payload;
      if (payload && typeof payload === 'object') {
        startEmotionExpressionPreview(payload);
      }
    });
    // 会話モード Phase 2a: 非破壊フック（自動読み上げ＆単体効果音抑止・専用キュー 1 レス再生・即キャンセル） (Issue #110)
    window.__TAURI__.event.listen('conversation-mode-changed', (event) => {
      const active = Boolean(event?.payload?.active);
      conversationModeActive = active;
      if (active && typingTimer) {
        clearInterval(typingTimer);
        typingTimer = null;
      }
      stopTtsPlayback();
    });
    window.__TAURI__.event.listen('conversation-speak-request', (event) => {
      const payload = event?.payload;
      if (!payload || typeof payload !== 'object' || !payload.speech_id) return;
      runConversationSpeechRequest(
        String(payload.speech_id),
        String(payload.text || ''),
        Boolean(payload.override_enabled)
      );
    });
    window.__TAURI__.event.listen('conversation-cancel-speech', () => {
      stopTtsPlayback();
    });
  }

  // 初期起動時は確実に未読バッジを非表示 (Issue #20)
  clearUnreadBadge();

  // 利用枠再取得
  btnRefreshLimit.addEventListener('click', () => loadUsageLimit(true));

  // 表示件数変更
  msgLimitSelect.addEventListener('change', () => {
    currentLimit = parseInt(msgLimitSelect.value, 10) || 5;
    loadChatMessages();
  });

  // メッセージ送信
  btnSendMessage.addEventListener('click', handleSendMessage);

  chatInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey) {
      if (e.isComposing) return;
      e.preventDefault();
      handleSendMessage();
    }
  });

  chatInput.addEventListener('input', adjustTextareaHeight);

  // Stage 2 / Stage 3: プロバイダ情報とチャレンジ停止状態の初期同期
  try {
    const pInfo = await invoke('get_provider_info');
    if (pInfo && pInfo.key) {
      activeProviderInfo = {
        ...activeProviderInfo,
        ...pInfo,
        capabilities: {
          ...activeProviderInfo.capabilities,
          ...(pInfo.capabilities || {})
        }
      };
      if (activeProviderInfo.window_title) {
        document.title = activeProviderInfo.window_title;
      }
      applyProviderBrandingUI();
      renderMascotShortcuts();
    }
  } catch (_) {}
  try {
    const chState = await invoke('get_challenge_status');
    if (chState && chState.blocked) {
      applyChallengeState(chState);
    }
  } catch (_) {}

  // 初期設定ロード
  try {
    const config = await invoke('get_gadget_config');
    if (config) {
      applyMascotBubbleDirectionClass(config.mascot_bubble_on_left !== false);
      applySizeMode(config.size_mode || 'small');
      applyMascotScale(config.mascot_scale || 'standard');
      if (config.message_limit) {
        currentLimit = config.message_limit;
        msgLimitSelect.value = String(currentLimit);
      }
      if (config.avatar_name) {
        if (avatarNameTextEl) {
          avatarNameTextEl.textContent = config.avatar_name;
        } else if (avatarNameEl) {
          avatarNameEl.textContent = config.avatar_name;
        }
      }
    }
  } catch (e) {
    console.warn('Config load error:', e);
  }

  // 初期データ取得（直列実行＋セッションWebViewのロード待ちリトライ）
  const syncAllSequential = async (forceLimit = false) => {
    await updateSessionStatus();
    await loadAvatar(false);
    await loadUsageLimit(forceLimit);
    await loadChatMessages();
    await runHealthCheck();
  };

  // キャッシュ済みのアバターと利用枠を即時表示
  if (activeProviderInfo?.capabilities?.supports_live_quotes !== false) {
    loadLiveQuotesPool();
  }
  loadAvatar(false);
  loadLipsyncPack();
  loadUsageLimit(false);

  // ネームプレートクリックで利用枠を手動再取得＆最新化
  if (avatarNameEl) {
    avatarNameEl.addEventListener('click', (e) => {
      if (e.target && e.target.closest && e.target.closest('#avatar-update-badge')) return;
      e.stopPropagation();
      loadUsageLimit(true);
    });
  }

  // セッションWebViewのロード完了に合わせて段階的にチャット、ヘルスチェック、利用枠を同期
  setTimeout(() => syncAllSequential(false), 1800);
  setTimeout(async () => {
    await syncAllSequential(false);
    if (!isSessionVisible) {
      loadUsageLimit(true);
    }
  }, 4500);
  setTimeout(async () => {
    await syncAllSequential(false);
    const curBadge = avatarLimitBadgeEl ? avatarLimitBadgeEl.textContent.trim() : '';
    if (!isSessionVisible && (!curBadge || curBadge === '--%')) {
      loadUsageLimit(true);
    }
  }, 9000);
  setTimeout(async () => {
    await syncAllSequential(false);
    const curBadge = avatarLimitBadgeEl ? avatarLimitBadgeEl.textContent.trim() : '';
    if (!isSessionVisible && (!curBadge || curBadge === '--%')) {
      loadUsageLimit(true);
    }
  }, 16000);

  // 3秒ごとのリアルタイム動作状態・チャット同期 ＆ 設定ホットリロード・放置監視・スリープ復帰検知
  setInterval(async () => {
    const nowTick = Date.now();
    const tickElapsedMs = nowTick - lastHeartbeatAt;
    lastHeartbeatAt = nowTick;

    if (tickElapsedMs >= SLEEP_RESUME_THRESHOLD_MS) {
      console.info('[SessionRecovery] sleep resume detected', { tickElapsedMs });
      // スリープ復帰時は古い TTS リース・再生状態を確実に解放
      stopTtsPlayback();
      invoke('log_session_recovery_event', {
        event: 'sleep_resume_detected',
        detail: `elapsed_ms=${tickElapsedMs}`
      }).catch(() => {});
      // OS 電源イベントを取りこぼした環境でも次回の入力バー／MCP 送信前に安全リカバリを回収する (Issue #93)
      invoke('mark_pending_post_resume_recovery', {
        reason: 'frontend_heartbeat_sleep_resume'
      }).catch(() => {});
      if (!isChallengeBlocked) {
        await recoverSessionAndRefetchLimit('sleep_resume');
      }
    }

    if (!isReloadingSession && !isChallengeBlocked) {
      await refreshPluginConfigs();
      await updateSessionStatus(); // セッション開閉状態の同期
      await loadChatMessages();
      await syncAvatarStateWithMuse();
      checkIdleAction();
      if (activeProviderInfo?.capabilities?.supports_live_quotes !== false) {
        maybeTriggerLiveQuotesWake();
      }
      // Issue #124: 利用枠非対応プロバイダ（Gemini等）は直上の syncAvatarStateWithMuse() で既にモデル名・状態を更新済みのため重複 get_avatar_state 呼び出しを抑止
      if (activeProviderInfo?.capabilities?.supports_usage_limit !== false) {
        loadUsageLimit(false);
      }
      ensureActiveAvatarSlot(); // 定期自己修復チェック (Issue #31)
    }
  }, 3000);

  // 12 秒ごとの自動バックグラウンド同期（チャット＆ヘルスチェック）
  setInterval(async () => {
    if (isChallengeBlocked) return;
    await updateSessionStatus();
    await runHealthCheck();
    await loadChatMessages();
  }, 12000);

  // §16 5 分ごとの利用枠定期自動取得（ガードレール①: セッション画面が非表示のときのみ実行, Issue #49）
  setInterval(async () => {
    if (isChallengeBlocked) return;
    await updateSessionStatus();
    invoke('log_session_recovery_event', {
      event: 'usage_limit_timer_5m',
      detail: `isSessionVisible=${isSessionVisible}`
    }).catch(() => {});
    if (!isSessionVisible) {
      await loadUsageLimit(true);
    }
  }, 300000);

  // おまかせショートカット初期化 (Issue #68)
  renderMascotShortcuts();

  // マスコットモード時のインタラクティブ矩形監視 (Issue #60)
  const hitTargets = ['avatar-column', 'mascot-bubble', 'mascot-input-bar']
    .map((id) => document.getElementById(id))
    .filter(Boolean);
  if (typeof ResizeObserver === 'function' && hitTargets.length > 0) {
    const ro = new ResizeObserver(() => scheduleSyncMascotHitRects());
    hitTargets.forEach((el) => ro.observe(el));
  }
  if (typeof MutationObserver === 'function' && hitTargets.length > 0) {
    const mo = new MutationObserver(() => scheduleSyncMascotHitRects());
    hitTargets.forEach((el) => mo.observe(el, { attributes: true, attributeFilter: ['class', 'style'] }));
  }
  scheduleSyncMascotHitRects();
});
