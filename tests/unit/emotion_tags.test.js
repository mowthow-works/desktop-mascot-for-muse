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
      eyeKey: 'emotion_happy_eye',
      mouthKey: 'emotion_happy_mouth',
      optionalEyeAsset: 'emotion_happy_eye.png',
      optionalMouthAsset: 'emotion_happy_mouth.png',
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
});
