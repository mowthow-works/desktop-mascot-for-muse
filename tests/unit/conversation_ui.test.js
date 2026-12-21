import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const boardHtml = fs.readFileSync(
  path.resolve(__dirname, '../../src-tauri/src/conversation_ui/index.html'),
  'utf-8'
);
const boardCss = fs.readFileSync(
  path.resolve(__dirname, '../../src-tauri/src/conversation_ui/style.css'),
  'utf-8'
);
const boardJs = fs.readFileSync(
  path.resolve(__dirname, '../../src-tauri/src/conversation_ui/app.js'),
  'utf-8'
);

function loadBoardUi() {
  const mod = { exports: {} };
  new Function('window', 'module', 'exports', boardJs)(window, mod, mod.exports);
  return mod.exports;
}

describe('Conversation Mode Board UI (Issue #110 Phase 1)', () => {
  let ui;

  beforeEach(() => {
    document.open();
    document.write(boardHtml.replace('__CONVERSATION_CSRF_TOKEN__', 'test-csrf-token-1234'));
    document.close();
    ui = loadBoardUi();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('静的HTMLとCSSが白ベース・3ペイン構成および専用チャット注意書きを備えている', () => {
    expect(document.getElementById('dedicated-chat-notice')?.textContent).toContain('専用チャット');
    expect(document.getElementById('dedicated-chat-notice')?.textContent).toContain('自動チャット作成は行いません');
    expect(document.getElementById('stage-grid')).not.toBeNull();
    expect(boardCss).toContain('--bg-panel: #ffffff');
    expect(boardCss).toContain('.stage-grid.multi-4');
  });

  it('XSS ペイロードを HTML として解釈せず textContent として安全に描画する', () => {
    const xssPayload = '<img src=x onerror="window.__xss=1"><script>window.__xss=2</script>';
    window.__xss = 0;

    const els = {
      boardScroll: document.getElementById('board-scroll'),
      threadTitle: document.getElementById('thread-title'),
      threadMetaLine: document.getElementById('thread-meta-line'),
      resList: document.getElementById('res-list'),
      stopBanner: document.getElementById('stop-banner'),
      stopBannerText: document.getElementById('stop-banner-text'),
      stopBannerCode: document.getElementById('stop-banner-code'),
      restoreWarningBanner: document.getElementById('restore-warning-banner'),
      restoreWarningText: document.getElementById('restore-warning-text'),
      stageGrid: document.getElementById('stage-grid'),
      footerThreadId: document.getElementById('footer-thread-id'),
    };

    const threadData = {
      meta: {
        thread_id: '20261221-120000-xss',
        title: xssPayload,
        topic: xssPayload,
        participants: ['muse', 'gemini'],
        display_names: { muse: xssPayload, gemini: '<b>メガネ秘書</b>' },
        max_rounds: 5,
        created_at: '2026-12-21T12:00:00+09:00',
      },
      posts: [
        {
          res_no: 1,
          speaker: 'muse',
          speaker_name: xssPayload,
          target: 'gemini',
          body: xssPayload,
          raw_text: `Geminiに返信して\n${xssPayload}`,
          prefix_decision: 'relay_to_gemini',
          round: 1,
          created_at: '2026-12-21T12:00:05+09:00',
        },
      ],
      stopped: {
        reason: 'send_uncertain',
        detail: xssPayload,
      },
    };

    ui.renderThreadDetail(document, els, threadData, { running: false });

    expect(window.__xss).toBe(0);
    expect(document.querySelectorAll('#res-list img, #res-list script').length).toBe(0);
    expect(document.querySelectorAll('#stage-grid b, #stage-grid img').length).toBe(0);
    expect(document.querySelector('#res-list .res-body').textContent).toBe(xssPayload);
    expect(document.querySelector('#res-list .res-name').textContent).toBe(xssPayload);
    expect(document.getElementById('thread-title').textContent).toBe(xssPayload);
    expect(document.getElementById('stop-banner-text').textContent).toContain(xssPayload);
  });

  it('Prefix行を除いた本文と「→ Gemini」「→ Muse」「宛先なし（終了）」および生テキスト切替を描画する', () => {
    const els = {
      boardScroll: document.getElementById('board-scroll'),
      threadTitle: document.getElementById('thread-title'),
      threadMetaLine: document.getElementById('thread-meta-line'),
      resList: document.getElementById('res-list'),
      stopBanner: document.getElementById('stop-banner'),
      stopBannerText: document.getElementById('stop-banner-text'),
      stopBannerCode: document.getElementById('stop-banner-code'),
      restoreWarningBanner: document.getElementById('restore-warning-banner'),
      restoreWarningText: document.getElementById('restore-warning-text'),
      stageGrid: document.getElementById('stage-grid'),
      footerThreadId: document.getElementById('footer-thread-id'),
    };

    const threadData = {
      meta: {
        thread_id: '20261221-120100-relay',
        title: 'AI同士で朝のルーティン案',
        topic: 'AI同士で朝のルーティン案',
        participants: ['muse', 'gemini'],
        display_names: { muse: 'ラッキー', gemini: 'メガネ秘書' },
        max_rounds: 5,
        created_at: '2026-12-21T12:01:00+09:00',
      },
      posts: [
        {
          res_no: 1,
          speaker: 'muse',
          speaker_name: 'ラッキー',
          target: 'gemini',
          body: '朝は散歩とコーヒーがいいと思うよ！',
          raw_text: 'Geminiに返信して\n朝は散歩とコーヒーがいいと思うよ！',
          prefix_decision: 'relay_to_gemini',
          round: 1,
          created_at: '2026-12-21T12:01:10+09:00',
        },
        {
          res_no: 2,
          speaker: 'gemini',
          speaker_name: 'メガネ秘書',
          target: null,
          body: '良い案ですね。以上でまとめます。',
          raw_text: '良い案ですね。以上でまとめます。',
          prefix_decision: 'stop_no_prefix',
          round: 1,
          created_at: '2026-12-21T12:01:25+09:00',
        },
      ],
      stopped: {
        reason: 'stop_no_prefix',
        detail: '1行目に有効な宛先Prefixがありません',
      },
    };

    ui.renderThreadDetail(document, els, threadData, { running: false });

    const cards = document.querySelectorAll('#res-list .res');
    expect(cards.length).toBe(2);

    expect(cards[0].querySelector('.res-name').textContent).toBe('ラッキー');
    expect(cards[0].querySelector('.res-target').textContent).toBe('→ Gemini');
    expect(cards[0].querySelector('.res-body').textContent).toBe('朝は散歩とコーヒーがいいと思うよ！');
    expect(cards[0].querySelector('.res-body').textContent).not.toContain('Geminiに返信して');

    const rawBox = cards[0].querySelector('.res-raw-box');
    expect(rawBox.classList.contains('hidden')).toBe(true);
    expect(rawBox.textContent).toContain('Geminiに返信して');
    expect(rawBox.textContent).toContain('relay_to_gemini');
    cards[0].querySelector('.res-raw-btn').click();
    expect(rawBox.classList.contains('hidden')).toBe(false);

    expect(cards[1].querySelector('.res-name').textContent).toBe('メガネ秘書');
    expect(cards[1].querySelector('.res-target').textContent).toBe('宛先なし（終了）');

    expect(document.getElementById('stop-banner').classList.contains('hidden')).toBe(false);
    expect(document.getElementById('stop-banner').classList.contains('is-error')).toBe(false);
    expect(document.getElementById('stop-banner-code').textContent).toBe('stop_no_prefix');

    // 送信中停止・保存失敗はエラー警告表示になること
    ui.renderThreadDetail(
      document,
      els,
      {
        ...threadData,
        stopped: {
          reason: 'human_stop',
          sub_reason: 'stopped_during_send',
          possible_sent: true,
          detail: '送信処理中に停止しました（送信済みの可能性があります）',
        },
        restore_warnings: [
          {
            provider: 'gemini',
            detail: 'Gemini（メガネ秘書）の単体マスコット表示復元に失敗しました: <img src=x>',
            created_at: '2026-12-21T12:02:00+09:00',
          },
        ],
      },
      { running: false }
    );
    expect(document.getElementById('stop-banner').classList.contains('is-error')).toBe(true);
    expect(document.getElementById('stop-banner-text').textContent).toContain('送信済みの可能性あり');
    expect(document.getElementById('stop-banner-code').textContent).toBe('human_stop / stopped_during_send');
    expect(ui.formatReasonLabel('rate_limited')).toContain('レート上限');
    expect(ui.formatReasonLabel('login_required')).toContain('ログイン');
    expect(ui.formatReasonLabel('host_error')).toContain('ホストエラー');

    // 単体マスコット復元失敗警告バナーが XSS 安全に表示されること
    const restoreBanner = document.getElementById('restore-warning-banner');
    expect(restoreBanner.classList.contains('hidden')).toBe(false);
    expect(restoreBanner.querySelectorAll('img').length).toBe(0);
    expect(document.getElementById('restore-warning-text').textContent).toContain('単体マスコット復元警告 [gemini]');
  });

  it('Phase 2a: クールダウン待機表示と読み上げ中ハイライトを描画できる', () => {
    const els = {
      boardScroll: document.getElementById('board-scroll'),
      threadTitle: document.getElementById('thread-title'),
      threadMetaLine: document.getElementById('thread-meta-line'),
      resList: document.getElementById('res-list'),
      stopBanner: document.getElementById('stop-banner'),
      stopBannerText: document.getElementById('stop-banner-text'),
      stopBannerCode: document.getElementById('stop-banner-code'),
      restoreWarningBanner: document.getElementById('restore-warning-banner'),
      restoreWarningText: document.getElementById('restore-warning-text'),
      stageGrid: document.getElementById('stage-grid'),
      footerThreadId: document.getElementById('footer-thread-id'),
    };
    const threadData = {
      meta: {
        thread_id: 't-p2a',
        title: 'クールダウン＆読み上げテスト',
        topic: 'テスト',
        participants: ['muse', 'gemini'],
        display_names: { muse: 'ラッキー', gemini: 'メガネ秘書' },
        max_rounds: 5,
        created_at: '2026-12-21T22:00:00+09:00',
      },
      posts: [
        {
          res_no: 1,
          speaker: 'muse',
          speaker_name: 'ラッキー',
          target: 'gemini',
          body: 'テスト発言1',
          raw_text: 'Geminiに返信して\nテスト発言1',
          prefix_decision: 'relay_to_gemini',
          round: 1,
          created_at: '2026-12-21T22:00:10+09:00',
        },
      ],
      stopped: null,
      restore_warnings: [],
    };

    ui.renderThreadDetail(document, els, threadData, {
      running: true,
      thread_id: 't-p2a',
      active_speaker: 'gemini',
      phase: 'cooldown',
      cooldown_remaining_secs: 9,
      speaking_res_no: 1,
      speaking_speaker: 'muse',
    });

    const card = document.querySelector('#res-list .res');
    expect(card.classList.contains('is-speaking')).toBe(true);
    expect(card.querySelector('.res-speaking-badge')?.textContent).toBe('🔊 読み上げ中');

    const museSlot = document.querySelector('[data-participant-id="muse"]');
    const geminiSlot = document.querySelector('[data-participant-id="gemini"]');
    expect(museSlot.classList.contains('is-speaking')).toBe(true);
    expect(museSlot.querySelector('.m-pill').textContent).toBe('🔊 読み上げ中');
    expect(geminiSlot.querySelector('.m-pill').textContent).toContain('次の送信まで待機中 (9秒)');

    // 読み上げタイムアウト・省略理由が XSS 安全にレスカードへ表示されること
    ui.renderThreadDetail(
      document,
      els,
      {
        ...threadData,
        posts: [
          {
            ...threadData.posts[0],
            speech_status: 'timeout_playback_stall',
            speech_reason: '再生中の無進捗（12秒）を検知 <img src=x>',
          },
        ],
      },
      { running: false }
    );
    const speechNote = document.querySelector('#res-list .res-speech-note');
    expect(speechNote).not.toBeNull();
    expect(speechNote.classList.contains('is-warn')).toBe(true);
    expect(speechNote.querySelectorAll('img').length).toBe(0);
    expect(speechNote.textContent).toContain('再生中の無進捗（12秒）');
  });

  it('右ペインのステージが participants 配列の2体・4体を動的に描画できる', () => {
    const stage = document.getElementById('stage-grid');

    ui.renderStage(
      document,
      stage,
      ['muse', 'gemini'],
      { muse: 'ラッキー', gemini: 'メガネ秘書' },
      { running: true, active_speaker: 'muse', phase: 'waiting_reply' }
    );
    expect(stage.classList.contains('multi-4')).toBe(false);
    expect(stage.querySelectorAll('.mascot-slot').length).toBe(2);
    expect(stage.querySelector('[data-participant-id="muse"]').classList.contains('is-active')).toBe(true);
    expect(stage.querySelector('[data-participant-id="muse"] .m-pill').textContent).toBe('思考・返信待ち…');

    ui.renderStage(
      document,
      stage,
      ['muse', 'gemini', 'codex', 'claude'],
      { muse: 'ラッキー', gemini: 'メガネ秘書', codex: 'Codex', claude: 'Claude' },
      { running: true, active_speaker: 'codex', phase: 'sending' }
    );
    expect(stage.classList.contains('multi-4')).toBe(true);
    expect(stage.querySelectorAll('.mascot-slot').length).toBe(4);
    expect(stage.querySelector('[data-participant-id="codex"]').classList.contains('is-active')).toBe(true);
    expect(stage.querySelector('[data-participant-id="codex"] .m-pill').textContent).toBe('送信中…');
  });

  it('createApp が開始・停止APIへ CSRF トークンを付与し、複数スレッド切替を維持する', async () => {
    const calls = [];
    const threads = [
      {
        thread_id: 't1',
        title: 'スレッド1',
        topic: 'お題1',
        completed_rounds: 2,
        max_rounds: 5,
        post_count: 4,
        running: false,
        stop_reason: 'stop_no_prefix',
      },
      {
        thread_id: 't2',
        title: 'スレッド2',
        topic: 'お題2',
        completed_rounds: 1,
        max_rounds: 5,
        post_count: 2,
        running: false,
        stop_reason: 'user_stopped',
      },
    ];

    const details = {
      t1: {
        meta: {
          thread_id: 't1',
          title: 'スレッド1',
          topic: 'お題1',
          participants: ['muse', 'gemini'],
          display_names: { muse: 'ラッキー', gemini: 'メガネ秘書' },
          max_rounds: 5,
          created_at: '2026-12-21T12:00:00+09:00',
        },
        posts: [],
        stopped: { reason: 'stop_no_prefix', detail: '' },
      },
      t2: {
        meta: {
          thread_id: 't2',
          title: 'スレッド2',
          topic: 'お題2',
          participants: ['muse', 'gemini'],
          display_names: { muse: 'ラッキー', gemini: 'メガネ秘書' },
          max_rounds: 5,
          created_at: '2026-12-21T12:05:00+09:00',
        },
        posts: [],
        stopped: { reason: 'user_stopped', detail: '' },
      },
    };

    const fetchMock = vi.fn(async (url, opts = {}) => {
      calls.push({ url, opts });
      if (url === '/api/status') {
        return {
          ok: true,
          json: async () => ({
            running: false,
            current_round: 0,
            max_rounds: 5,
            providers: {
              muse: { ready: true, avatar_name: 'ラッキー', default_tts_enabled: true },
              gemini: { ready: true, avatar_name: 'メガネ秘書', default_tts_enabled: false },
            },
          }),
        };
      }
      if (url === '/api/threads') {
        return { ok: true, json: async () => ({ threads }) };
      }
      if (url === '/api/threads/t1') {
        return { ok: true, json: async () => details.t1 };
      }
      if (url === '/api/threads/t2') {
        return { ok: true, json: async () => details.t2 };
      }
      if (url === '/api/conversations/start') {
        return { ok: true, json: async () => ({ ok: true, thread_id: 't2' }) };
      }
      if (url === '/api/conversations/stop') {
        return { ok: true, json: async () => ({ ok: true, stopped: true }) };
      }
      return { ok: false, json: async () => ({}) };
    });

    class FakeEventSource {
      constructor() {}
      close() {}
    }

    const app = ui.createApp(document, fetchMock, FakeEventSource);
    await new Promise((r) => setTimeout(r, 20));

    // スレッド切替を連続実行してもクリックハンドラが維持されること
    let items = document.querySelectorAll('#thread-list .t-item');
    expect(items.length).toBe(2);
    items[1].click();
    await new Promise((r) => setTimeout(r, 20));
    expect(document.getElementById('thread-title').textContent).toBe('スレッド2');

    items = document.querySelectorAll('#thread-list .t-item');
    items[0].click();
    await new Promise((r) => setTimeout(r, 20));
    expect(document.getElementById('thread-title').textContent).toBe('スレッド1');

    // 初期値が単体設定（ラッキー ON / メガネ秘書 OFF）を引き継ぐこと
    const museCb = document.querySelector('[data-speech-participant="muse"]');
    const geminiCb = document.querySelector('[data-speech-participant="gemini"]');
    expect(museCb?.checked).toBe(true);
    expect(geminiCb?.checked).toBe(false);

    // 開始フォーム送信で X-Conversation-Token と speech_config が付与されること
    document.getElementById('topic-input').value = 'テストお題';
    document.getElementById('start-form').dispatchEvent(new Event('submit', { cancelable: true }));
    await new Promise((r) => setTimeout(r, 20));

    const startCall = calls.find((c) => c.url === '/api/conversations/start');
    expect(startCall).toBeTruthy();
    expect(startCall.opts.headers['X-Conversation-Token']).toBe('test-csrf-token-1234');
    expect(JSON.parse(startCall.opts.body)).toEqual({
      topic: 'テストお題',
      first_speaker: 'muse',
      max_rounds: 5,
      speech_config: {
        enabled: true,
        participants: { muse: true, gemini: false },
      },
    });

    // 停止ボタン押下で X-Conversation-Token が付与されること
    const stopBtn = document.getElementById('btn-stop');
    stopBtn.disabled = false;
    stopBtn.click();
    await new Promise((r) => setTimeout(r, 20));

    const stopCall = calls.find((c) => c.url === '/api/conversations/stop');
    expect(stopCall).toBeTruthy();
    expect(stopCall.opts.headers['X-Conversation-Token']).toBe('test-csrf-token-1234');

    app.destroy();
  });

  it('Phase 2a: 会話モード中は単体側の自動読み上げ・ピコン音・カタカタ音を抑止するガードが存在する', () => {
    const mainJs = fs.readFileSync(
      path.resolve(__dirname, '../../src/main.js'),
      'utf-8'
    );
    expect(mainJs).toMatch(/function playTypingSound\(\)\s*\{[\s\S]{0,120}if \(conversationModeActive\) return;/);
    expect(mainJs).toMatch(/function playNotificationSound\(\)\s*\{[\s\S]{0,120}if \(conversationModeActive\) return;/);
    expect(mainJs).toMatch(/function speakBubbleText\([^)]*\)\s*\{[\s\S]{0,160}if \(conversationModeActive && !\(options && options\.fromConversationQueue\)\)/);
  });
});
