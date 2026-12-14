import { describe, it, expect } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';

const emotionTagsSrc = fs.readFileSync(
  path.resolve(__dirname, '../../src/emotion_tags.js'),
  'utf-8'
);
window.eval(emotionTagsSrc);
const {
  EMOTION_CATEGORIES,
  EMOTION_PROFILES,
  parseEmotionTags,
  stripEmotionTags,
} = window.MascotEmotionTags;

describe('Issue #100: emotion_tags.js 感情タグ解釈層・非読み上げ保証・案4予約テスト', () => {
  it('6 感情カテゴリすべてが定義され、システム状態枠色（黄/赤/灰）と衝突しない専用色を持つこと', () => {
    expect(EMOTION_CATEGORIES).toEqual(['neutral', 'happy', 'gentle', 'surprised', 'sad', 'serious']);
    expect(EMOTION_PROFILES.happy.hex).toBe('#fb923c');
    expect(EMOTION_PROFILES.sad.hex).toBe('#3b82f6');
    expect(EMOTION_PROFILES.serious.hex).toBe('#818cf8');
  });

  it('speech_cpp (v5) では自由タグ・範囲タグを保持して TTS へ渡し、表示テキストからはタグを除去し案4スロットを返すこと', () => {
    const r1 = parseEmotionTags('[happy] やったー！すごく速くなったよ！', { engine: 'speech_cpp' });
    expect(r1.category).toBe('happy');
    expect(r1.appliedTag).toBe('[happy]');
    expect(r1.ttsText).toBe('[happy] やったー！すごく速くなったよ！');
    expect(r1.displayText).toBe('やったー！すごく速くなったよ！');
    expect(r1.mouthGain).toBe(1.22);
    expect(r1.emotionSlot).toEqual({
      category: 'happy',
      baseKey: 'emotion_happy_base',
      browKey: 'emotion_happy_brow',
      eyeKey: 'emotion_happy_eye',
      mouthCloseKey: 'emotion_happy_mouth_close',
      mouthKey: 'emotion_happy_mouth',
      blushKey: 'emotion_happy_blush',
      sharedBlushKey: 'emotion_blush',
      markType: 'note',
      markKey: 'emotion_mark_note',
      optionalBaseAsset: 'emotion_happy_base.png',
      optionalBrowAsset: 'emotion_happy_brow.png',
      optionalEyeAsset: 'emotion_happy_eye.png',
      optionalMouthCloseAsset: 'emotion_happy_mouth_close.png',
      optionalMouthAsset: 'emotion_happy_mouth.png',
      optionalBlushAsset: 'emotion_happy_blush.png',
      optionalMarkAsset: 'emotion_mark_note.png',
    });

    const rRange = parseEmotionTags('[whisper] ここだけの話だよ。[/whisper]', { engine: 'speech_cpp' });
    expect(rRange.category).toBe('gentle');
    expect(rRange.appliedTag).toBe('[whisper]');
    expect(rRange.displayText).toBe('ここだけの話だよ。');
    expect(rRange.ttsText).toBe('[whisper] ここだけの話だよ。[/whisper]');
  });

  it('未知タグは v5 へそのまま通しつつ表情カテゴリは安全に neutral へフォールバックすること', () => {
    const res = parseEmotionTags('[custom_cinematic] テスト発話です。', { engine: 'speech_cpp' });
    expect(res.category).toBe('neutral');
    expect(res.appliedTag).toBe('[custom_cinematic]');
    expect(res.ttsText).toBe('[custom_cinematic] テスト発話です。');
    expect(res.displayText).toBe('テスト発話です。');
    expect(res.emotionSlot.eyeKey).toBeNull();
  });

  it('タグなし時の既定 delivery タグ指定時は、TTS 送信文字列と表情カテゴリが必ず同期すること', () => {
    const res = parseEmotionTags('ゆっくり休んでね。', {
      engine: 'speech_cpp',
      defaultDeliveryTag: '[gentle]',
    });
    expect(res.category).toBe('gentle');
    expect(res.appliedTag).toBe('[gentle]');
    expect(res.ttsText).toBe('[gentle] ゆっくり休んでね。');
    expect(res.displayText).toBe('ゆっくり休んでね。');
  });

  it('外部ブリッジ（external / external_bridge / 未指定）では対応タグ・範囲タグ・未知タグを100%ストリップし誤読み上げを防止すること', () => {
    for (const engine of ['external', 'external_bridge', undefined]) {
      const r1 = parseEmotionTags('[happy] こんにちは！ [gasp] 驚いたよ！ [/happy] [unknown_tag]', {
        engine,
        defaultDeliveryTag: '[gentle]',
      });
      expect(r1.ttsText).toBe('こんにちは！ 驚いたよ！');
      expect(r1.ttsText).not.toContain('[');
      expect(r1.ttsText).not.toContain(']');
    }
  });

  it('日本語括弧【重要】や番号記法 [1] は感情タグと誤認して除去しないこと', () => {
    expect(stripEmotionTags('【重要】[1] テストです。')).toBe('【重要】[1] テストです。');
  });

  it('Issue #128 案4 Phase 1a: 6 感情プロファイルに eyeBlinkPolicy / blushAlpha / markType が統一定義され angry 例外スロットが存在しないこと', () => {
    expect(EMOTION_PROFILES.neutral.eyeBlinkPolicy).toBe('normal');
    expect(EMOTION_PROFILES.neutral.blushAlpha).toBe(0);
    expect(EMOTION_PROFILES.neutral.markType).toBeNull();

    expect(EMOTION_PROFILES.happy.eyeBlinkPolicy).toBe('suppress_blink');
    expect(EMOTION_PROFILES.happy.blushAlpha).toBeGreaterThan(0);
    expect(EMOTION_PROFILES.happy.markType).toBe('note');

    expect(EMOTION_PROFILES.gentle.eyeBlinkPolicy).toBe('blink_override');
    expect(EMOTION_PROFILES.gentle.blushAlpha).toBeGreaterThan(0.5);
    expect(EMOTION_PROFILES.gentle.markType).toBeNull();

    expect(EMOTION_PROFILES.surprised.markType).toBe('bang');
    expect(EMOTION_PROFILES.sad.markType).toBe('sweat');
    expect(EMOTION_PROFILES.serious.markType).toBe('focus');

    // [angry] タグは現行通り serious に正規化され、専用スロット emotion_angry_* を生成しないこと
    const rAngry = parseEmotionTags('[angry] ここは重要だよ。', { engine: 'speech_cpp' });
    expect(rAngry.category).toBe('serious');
    expect(rAngry.emotionSlot.baseKey).toBe('emotion_serious_base');
    expect(rAngry.emotionSlot.markKey).toBe('emotion_mark_focus');
  });
});
