/**
 * Desktop Mascot Stage 3 (Issue #100):
 * Irodori-TTS v5 感情タグ解釈層 & 6 感情プロファイル定義（案 3 枠と光 ＋ 案 1 下地 ＋ 案 4 スロット予約）
 *
 * - ブラウザ（`<script src="emotion_tags.js">`）および Node/Vitest（CommonJS）両対応。
 * - `speech_cpp`（Irodori-TTS v5）では自由タグ・範囲タグ・未知タグをそのまま音声合成へ渡し、
 *   タグなし時の既定 delivery タグと表情カテゴリを同期する。
 * - 外部ブリッジ／旧モデル（VOICEVOX / LocalTTSBridge 等）ではすべての感情タグを確実にストリップし、
 *   タグ文字の誤読み上げを 100% 防止する。
 */
(function initMascotEmotionTags(root) {
  'use strict';

  const EMOTION_CATEGORIES = ['neutral', 'happy', 'gentle', 'surprised', 'sad', 'serious'];

  const EMOTION_PROFILES = Object.freeze({
    neutral: Object.freeze({
      category: 'neutral',
      hex: '#38bdf8',
      rgb: Object.freeze([56, 189, 248]),
      mouthGain: 1.0,
      tiltDeg: 0.0,
      yOffsetPx: 0.0,
      eyeHalfBias: 0.0,
      blinkIntervalMs: Object.freeze([3200, 5600]),
      eyeBlinkPolicy: 'normal',
      blushAlpha: 0.0,
      markType: null,
    }),
    happy: Object.freeze({
      category: 'happy',
      hex: '#fb923c', // 生成中の黄枠 (#f59e0b) と区別するウォームコーラルオレンジ
      rgb: Object.freeze([251, 146, 60]),
      mouthGain: 1.22,
      tiltDeg: 2.5,
      yOffsetPx: -1.8,
      eyeHalfBias: 0.0,
      blinkIntervalMs: Object.freeze([2400, 4200]),
      eyeBlinkPolicy: 'suppress_blink',
      blushAlpha: 0.35,
      markType: 'note',
    }),
    gentle: Object.freeze({
      category: 'gentle',
      hex: '#f4a8cc',
      rgb: Object.freeze([244, 168, 204]),
      mouthGain: 0.72,
      tiltDeg: 2.0,
      yOffsetPx: 0.4,
      eyeHalfBias: 0.38,
      blinkIntervalMs: Object.freeze([3800, 6200]),
      eyeBlinkPolicy: 'blink_override',
      blushAlpha: 0.75,
      markType: null,
    }),
    surprised: Object.freeze({
      category: 'surprised',
      hex: '#38bdf8',
      rgb: Object.freeze([56, 189, 248]),
      mouthGain: 1.32,
      tiltDeg: -1.4,
      yOffsetPx: -3.2,
      eyeHalfBias: 0.0,
      blinkIntervalMs: Object.freeze([5500, 8000]),
      eyeBlinkPolicy: 'blink_override',
      blushAlpha: 0.12,
      markType: 'bang',
    }),
    sad: Object.freeze({
      category: 'sad',
      hex: '#3b82f6', // Gemini 平常灰枠 (#94a3b8) と区別する落ち着いたブルー
      rgb: Object.freeze([59, 130, 246]),
      mouthGain: 0.75,
      tiltDeg: -2.4,
      yOffsetPx: 3.4,
      eyeHalfBias: 0.55,
      blinkIntervalMs: Object.freeze([4500, 7200]),
      eyeBlinkPolicy: 'blink_override',
      blushAlpha: 0.0,
      markType: 'sweat',
    }),
    serious: Object.freeze({
      category: 'serious',
      hex: '#818cf8', // エラー／チャレンジ停止の赤枠 (#ef4444) と完全分離するディープインディゴ
      rgb: Object.freeze([129, 140, 248]),
      mouthGain: 1.15,
      tiltDeg: 0.4,
      yOffsetPx: -0.8,
      eyeHalfBias: 0.08,
      blinkIntervalMs: Object.freeze([4800, 7500]),
      eyeBlinkPolicy: 'blink_override',
      blushAlpha: 0.0,
      markType: 'focus',
    }),
  });

  const TAG_TO_CATEGORY = Object.freeze({
    neutral: 'neutral',
    calm: 'neutral',
    normal: 'neutral',
    happy: 'happy',
    smile: 'happy',
    laugh: 'happy',
    chuckle: 'happy',
    giggle: 'happy',
    excited: 'happy',
    joy: 'happy',
    cheerful: 'happy',
    whisper: 'gentle',
    soft: 'gentle',
    gentle: 'gentle',
    warm: 'gentle',
    tender: 'gentle',
    soothing: 'gentle',
    surprised: 'surprised',
    surprise: 'surprised',
    gasp: 'surprised',
    shocked: 'surprised',
    amazed: 'surprised',
    sad: 'sad',
    sigh: 'sad',
    tired: 'sad',
    apologetic: 'sad',
    melancholic: 'sad',
    sorrow: 'sad',
    angry: 'serious',
    serious: 'serious',
    firm: 'serious',
    focused: 'serious',
    determined: 'serious',
    stern: 'serious',
  });

  // ASCII 開始・終了タグ（例: [happy], [/happy], [soft_whisper]）のみを対象とし、
  // 日本語括弧（【重要】）や番号記法（[1]）は誤除去しない。
  const EMOTION_TAG_TOKEN_RE = /\[(\/)?([a-zA-Z][a-zA-Z0-9_-]{0,31})\]/g;

  function stripEmotionTags(rawText) {
    const text = String(rawText || '');
    return text
      .replace(EMOTION_TAG_TOKEN_RE, ' ')
      .replace(/[ \t]{2,}/g, ' ')
      .replace(/\s+([。、！？!?」』）])/g, '$1')
      .trim();
  }

  function normalizeDeliveryTag(rawTag) {
    const trimmed = String(rawTag || '').trim();
    if (!trimmed) return '';
    const inner = trimmed.replace(/^\[|\]$/g, '').trim();
    if (!/^[a-zA-Z][a-zA-Z0-9_-]{0,31}$/.test(inner)) return '';
    return `[${inner.toLowerCase()}]`;
  }

  function buildEmotionSlot(category) {
    const cat = EMOTION_PROFILES[category] ? category : 'neutral';
    const prof = EMOTION_PROFILES[cat] || EMOTION_PROFILES.neutral;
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

  /**
   * 感情タグを解釈し、TTS 送信文字列とアバター表情プロファイルへ分離出力する。
   *
   * @param {string} rawText 入力テキスト（自由タグ・範囲タグ混在可）
   * @param {object} [options]
   * @param {string} [options.engine='speech_cpp'] 'speech_cpp' | 'external'
   * @param {string} [options.defaultDeliveryTag=''] タグなし時に v5 へ付与する既定 delivery タグ
   */
  function parseEmotionTags(rawText, options = {}) {
    const text = String(rawText || '').trim();
    // フェイルセーフ: 明示的に 'speech_cpp' (Irodori-TTS v5) のときのみタグ通過を許可し、
    // 'external_bridge' / 'external' / 未指定などそれ以外はすべて全ストリップする。
    const isSpeechCpp = Boolean(options && options.engine === 'speech_cpp');
    const defaultDeliveryTag = normalizeDeliveryTag(options && options.defaultDeliveryTag);

    const openTags = [];
    EMOTION_TAG_TOKEN_RE.lastIndex = 0;
    let m;
    while ((m = EMOTION_TAG_TOKEN_RE.exec(text)) !== null) {
      const isClosing = Boolean(m[1]);
      const name = String(m[2] || '').toLowerCase();
      if (!isClosing && name) {
        openTags.push(name);
      }
    }

    const strippedText = stripEmotionTags(text);
    const hasAnyTag = openTags.length > 0;

    let category = 'neutral';
    let appliedTag = null;

    if (hasAnyTag) {
      for (const t of openTags) {
        if (TAG_TO_CATEGORY[t]) {
          category = TAG_TO_CATEGORY[t];
          appliedTag = `[${t}]`;
          break;
        }
      }
      if (!appliedTag) {
        // 未知タグは v5 へそのまま通しつつ、表情は安全に neutral へフォールバック
        appliedTag = `[${openTags[0]}]`;
        category = 'neutral';
      }
    } else if (defaultDeliveryTag) {
      const inner = defaultDeliveryTag.slice(1, -1);
      appliedTag = defaultDeliveryTag;
      category = TAG_TO_CATEGORY[inner] || 'neutral';
    }

    let ttsText;
    if (isSpeechCpp) {
      if (hasAnyTag) {
        ttsText = text;
      } else if (defaultDeliveryTag && strippedText) {
        ttsText = `${defaultDeliveryTag} ${strippedText}`;
      } else {
        ttsText = strippedText;
      }
    } else {
      // 外部ブリッジ（VOICEVOX / LocalTTSBridge 等）では全タグを確実にストリップ
      ttsText = strippedText;
    }

    const profile = EMOTION_PROFILES[category] || EMOTION_PROFILES.neutral;

    return {
      rawText: text,
      displayText: strippedText,
      ttsText,
      category,
      appliedTag,
      hasExplicitTag: hasAnyTag,
      mouthGain: profile.mouthGain,
      profile,
      emotionSlot: buildEmotionSlot(category),
    };
  }

  const api = {
    EMOTION_CATEGORIES,
    EMOTION_PROFILES,
    TAG_TO_CATEGORY,
    stripEmotionTags,
    normalizeDeliveryTag,
    buildEmotionSlot,
    parseEmotionTags,
  };

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = api;
  }
  if (root && typeof root === 'object') {
    root.MascotEmotionTags = api;
  }
})(typeof window !== 'undefined' ? window : globalThis);
