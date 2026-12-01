import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const indexHtml = fs.readFileSync(path.resolve(__dirname, '../../src/index.html'), 'utf-8');
const mainJs = fs.readFileSync(path.resolve(__dirname, '../../src/main.js'), 'utf-8');

describe('main.js UI Logic & Regression Suite', () => {
  let invokeMock;
  let eventListeners;
  let registeredDomListeners;
  const origWindowAddEventListener = window.addEventListener.bind(window);

  beforeEach(async () => {
    registeredDomListeners = [];
    window.addEventListener = (type, fn, opts) => {
      if (type === 'DOMContentLoaded') {
        registeredDomListeners.push({ type, fn, opts });
      }
      return origWindowAddEventListener(type, fn, opts);
    };
    vi.useFakeTimers();
    eventListeners = {};
    invokeMock = vi.fn(async (cmd, args) => {
      if (cmd === 'get_gadget_config') {
        return {
          size_mode: 'mascot',
          mascot_scale: 'standard',
          mascot_bubble_on_left: true,
          message_limit: 5,
          avatar_name: 'ラッキー',
        };
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/?__pwa=1' };
      if (cmd === 'get_avatar_video_pack') {
        return {
          idle: 'data:video/mp4;base64,AAAA',
          waking: 'data:video/mp4;base64,BBBB',
          working: 'data:video/mp4;base64,CCCC',
          making_something: 'data:video/mp4;base64,DDDD',
          milestone_level_up: 'data:video/mp4;base64,EEEE',
          plugins: [],
          setting: { sound_enabled: false, bubble_display_duration_sec: 30 },
          quotes: {},
        };
      }
      if (cmd === 'get_usage_limit') {
        return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '11月14日リセット' };
      }
      if (cmd === 'get_chat_messages') {
        return [{ role: 'assistant', text: '初期メッセージ' }];
      }
      if (cmd === 'get_live_quotes') {
        return { items: [], recent_shown: [] };
      }
      if (cmd === 'check_bridge_health') {
        return {
          avatar_name: 'ラッキー',
          avatar_state: 'idle',
          r1_avatar: { ok: true, selector: 'video' },
          r2_messages: { ok: true, selector: '.group/msg' },
          r3_input: { ok: true, selector: 'textarea' },
          r5_limit: { ok: true, selector: 'button' },
        };
      }
      if (cmd === 'get_avatar_state') {
        return { state: 'idle', statusText: 'リンク済み' };
      }
      if (cmd === 'sync_mascot_bubble_direction') return true;
      return {};
    });

    window.__TAURI__ = {
      core: { invoke: invokeMock },
      event: {
        listen: vi.fn((eventName, handler) => {
          eventListeners[eventName] = handler;
          return Promise.resolve(() => {});
        }),
      },
    };

    // Stub HTMLMediaElement.prototype.play & window.focus for jsdom
    window.HTMLMediaElement.prototype.play = vi.fn(() => Promise.resolve());
    window.URL.createObjectURL = vi.fn(() => 'blob:mock-video-url');
    window.focus = vi.fn();

    // Load HTML body
    const bodyMatch = indexHtml.match(/<body[^>]*>([\s\S]*?)<\/body>/i);
    document.body.className = 'mode-mascot';
    document.body.innerHTML = bodyMatch ? bodyMatch[1].replace(/<script[\s\S]*?<\/script>/gi, '') : '';

    // Execute main.js in current window context
    const runMain = new Function(mainJs);
    runMain();

    window.dispatchEvent(new Event('DOMContentLoaded'));
    await vi.advanceTimersByTimeAsync(100);
  });

  afterEach(() => {
    for (const { type, fn, opts } of registeredDomListeners) {
      window.removeEventListener(type, fn, opts);
    }
    window.addEventListener = origWindowAddEventListener;
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it('IME変換中 (isComposing: true) の Enter キーでは送信せず、確定後の Enter で送信する (Issue #34)', async () => {
    const mascotInputField = document.getElementById('mascot-input-field');
    mascotInputField.value = 'テスト質問';

    // 1. IME変換中の Enter
    const composingEvent = new KeyboardEvent('keydown', {
      key: 'Enter',
      bubbles: true,
      cancelable: true,
      isComposing: true,
    });
    Object.defineProperty(composingEvent, 'isComposing', { value: true });
    mascotInputField.dispatchEvent(composingEvent);

    expect(invokeMock).not.toHaveBeenCalledWith('send_chat_message', expect.anything());

    // 2. IME確定後の通常 Enter
    const normalEnter = new KeyboardEvent('keydown', {
      key: 'Enter',
      bubbles: true,
      cancelable: true,
      isComposing: false,
    });
    mascotInputField.dispatchEvent(normalEnter);
    await vi.advanceTimersByTimeAsync(50);

    expect(invokeMock).toHaveBeenCalledWith('send_chat_message', { text: 'テスト質問' });
  });

  it('セッション画面表示中 (session-visibility-changed = true) は新着メッセージの吹き出し表示を抑止する (Issue #29)', async () => {
    // セッション画面が前面に表示されたイベントを発火
    expect(eventListeners['session-visibility-changed']).toBeDefined();
    eventListeners['session-visibility-changed']({ payload: true });

    // 新着メッセージが到着するようにモックを更新
    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_chat_messages') {
        return [{ role: 'assistant', text: 'セッション表示中の新着メッセージです' }];
      }
      return {};
    });

    // 定期ポーリングを進める
    await vi.advanceTimersByTimeAsync(5000);

    const mascotBubble = document.getElementById('mascot-bubble');
    expect(mascotBubble.classList.contains('hidden')).toBe(true);
  });

  it('利用枠のパーセント取得時にバッジとプログレスバーが更新され、未取得(null)が返っても既存の有効表示を消さない (Issue #43)', async () => {
    const badge = document.getElementById('avatar-limit-badge');
    expect(badge.textContent).toBe('75%');

    // 次回の get_usage_limit が一時的に null を返した場合でも '--%' に戻らないことを検証
    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_usage_limit') {
        return { plan_name: '無料プラン', used_percent: null, remaining_percent: null, reset_text: '' };
      }
      return {};
    });

    const btnRefreshLimit = document.getElementById('btn-refresh-limit');
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(100);

    expect(badge.textContent).toBe('75%');
  });

  it('mascot-quotes コードブロックを含む返答は吹き出しに直接表示せずライブセリフプールへ保存する (Issue #37, #46)', async () => {
    // まず初回同期（ベースライン設定）を完了させる
    await vi.advanceTimersByTimeAsync(2000);

    // mascot-quotes を含む返答を返すように設定
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_chat_messages') {
        return [
          {
            role: 'assistant',
            text: '```mascot-quotes\n今日もいい調子だね！\nコーヒーでも飲む？\n```',
          },
        ];
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false };
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });

    // ポーリング＋2秒の確定タイマーを進める
    await vi.advanceTimersByTimeAsync(6000);

    // 吹き出しにはコードブロック自体が表示されないこと
    const mascotBubble = document.getElementById('mascot-bubble');
    expect(mascotBubble.classList.contains('hidden')).toBe(true);

    // save_live_quotes が呼ばれ、2件のセリフがプールに保存されていること
    const saveCall = invokeMock.mock.calls.find((c) => c[0] === 'save_live_quotes');
    expect(saveCall).toBeTruthy();
    expect(saveCall[1].payload.items).toHaveLength(2);
    expect(saveCall[1].payload.items[0].text).toBe('今日もいい調子だね！');
    expect(saveCall[1].payload.items[1].text).toBe('コーヒーでも飲む？');
  });

  it('長文タイピング表示時に親コンテナ (.mascot-bubble-body) の scrollTop が scrollHeight に自動追従する (Issue #50)', async () => {
    // 初回同期（ベースライン記録）を完了させる
    await vi.advanceTimersByTimeAsync(2000);

    const mascotBubbleText = document.getElementById('mascot-bubble-text');
    const bubbleBody = mascotBubbleText.parentElement;
    expect(bubbleBody.classList.contains('mascot-bubble-body')).toBe(true);

    // 文字数に応じて scrollHeight が増加するレイアウト挙動をシミュレート
    Object.defineProperty(bubbleBody, 'scrollHeight', {
      get: () => (mascotBubbleText.textContent || '').length * 8,
      configurable: true,
    });

    const longText = '1行目のテキストです。\n2行目のテキストです。\n3行目のテキストです。\n4行目のテキストです。\n5行目のテキストです。';
    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_chat_messages') {
        return [{ role: 'assistant', text: longText }];
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false };
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });

    // 3秒の定期ポーリングを発火させてタイピング開始
    await vi.advanceTimersByTimeAsync(3100);
    expect(mascotBubbleText.textContent.length).toBeGreaterThan(0);
    expect(bubbleBody.scrollTop).toBe(bubbleBody.scrollHeight);

    // タイピング完了まで時間を進める
    await vi.advanceTimersByTimeAsync(2000);
    expect(mascotBubbleText.textContent).toBe(longText);
    expect(bubbleBody.scrollTop).toBe(longText.length * 8);
    expect(bubbleBody.scrollTop).toBeGreaterThan(200);
  });

  it('スリープ復帰を検知すると安全ガード確認後にセッションをリロードし、準備完了後に利用枠を再取得する (Issue #52)', async () => {
    const callOrder = [];
    invokeMock.mockImplementation(async (cmd, args) => {
      callOrder.push({ cmd, args });
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/thread/room-1' };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: false, hasDraft: false };
      if (cmd === 'reload_session') {
        return {
          executed: true,
          success: true,
          reason: args?.reason,
          before_url: 'https://muse.ai/thread/room-1',
          after_url: 'https://muse.ai/thread/room-1',
          url_matched: true,
          ready: true,
        };
      }
      if (cmd === 'get_usage_limit') {
        return { plan_name: '無料プラン', used_percent: 40, remaining_percent: 60, reset_text: '11月14日リセット' };
      }
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });

    // システム時刻を 5 分進めてスリープ復帰をシミュレートし、3秒定期ループを1回発火
    const jumpedTime = Date.now() + 5 * 60 * 1000;
    vi.setSystemTime(jumpedTime);
    await vi.advanceTimersByTimeAsync(3100);

    const reloadIdx = callOrder.findIndex((c) => c.cmd === 'reload_session');
    expect(reloadIdx).toBeGreaterThanOrEqual(0);
    expect(callOrder[reloadIdx].args).toEqual({ reason: 'sleep_resume', force: false });

    // reload_session の後に forceRefresh: true で利用枠が再取得されていること
    const refetchIdx = callOrder.findIndex(
      (c, i) => i > reloadIdx && c.cmd === 'get_usage_limit' && c.args?.forceRefresh === true
    );
    expect(refetchIdx).toBeGreaterThan(reloadIdx);
    expect(document.getElementById('avatar-limit-badge').textContent).toBe('60%');

    // スリープ検知ログが記録されていること
    expect(callOrder.some((c) => c.cmd === 'log_session_recovery_event' && c.args?.event === 'sleep_resume_detected')).toBe(true);
  });

  it('安全ガード（下書きあり・生成中・セッション表示中）に該当する場合は自動リロードをスキップし理由をログに記録する (Issue #52)', async () => {
    const logs = [];
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'log_session_recovery_event') {
        logs.push(args);
        return true;
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/thread/room-1' };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: false, hasDraft: false };
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });

    // ケース1: マスコット側ミニ入力欄に未送信の下書きがある場合
    const mascotInputField = document.getElementById('mascot-input-field');
    mascotInputField.value = '入力途中のテキスト';
    vi.setSystemTime(Date.now() + 5 * 60 * 1000);
    await vi.advanceTimersByTimeAsync(3100);

    expect(invokeMock).not.toHaveBeenCalledWith('reload_session', expect.anything());
    expect(logs.some((l) => l.event === 'reload_skipped' && l.detail.includes('guard=mascot_draft_present'))).toBe(true);

    // ケース2: セッション側入力欄に未送信の下書きがある場合
    mascotInputField.value = '';
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'log_session_recovery_event') {
        logs.push(args);
        return true;
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: false, hasDraft: true };
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });
    vi.setSystemTime(Date.now() + 5 * 60 * 1000);
    await vi.advanceTimersByTimeAsync(3100);

    expect(invokeMock).not.toHaveBeenCalledWith('reload_session', expect.anything());
    expect(logs.some((l) => l.event === 'reload_skipped' && l.detail.includes('guard=session_draft_present'))).toBe(true);

    // ケース3: セッション側が生成中の場合
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'log_session_recovery_event') {
        logs.push(args);
        return true;
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: true, hasDraft: false };
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });
    vi.setSystemTime(Date.now() + 5 * 60 * 1000);
    await vi.advanceTimersByTimeAsync(3100);

    expect(invokeMock).not.toHaveBeenCalledWith('reload_session', expect.anything());
    expect(logs.some((l) => l.event === 'reload_skipped' && l.detail.includes('guard=session_generating'))).toBe(true);

    // ケース4: セッション画面表示中の場合
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'log_session_recovery_event') {
        logs.push(args);
        return true;
      }
      if (cmd === 'get_session_status') return { exists: true, visible: true };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: false, hasDraft: false };
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });
    eventListeners['session-visibility-changed']({ payload: true });
    vi.setSystemTime(Date.now() + 5 * 60 * 1000);
    await vi.advanceTimersByTimeAsync(3100);

    expect(invokeMock).not.toHaveBeenCalledWith('reload_session', expect.anything());
    expect(logs.some((l) => l.event === 'reload_skipped' && l.detail.includes('guard=session_visible'))).toBe(true);

    // ケース5: メインチャット入力欄 (#chat-input) に未送信の下書きがある場合
    eventListeners['session-visibility-changed']({ payload: false });
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'log_session_recovery_event') {
        logs.push(args);
        return true;
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: false, hasDraft: false };
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });
    const chatInput = document.getElementById('chat-input');
    chatInput.value = 'メイン入力欄の下書き';
    vi.setSystemTime(Date.now() + 5 * 60 * 1000);
    await vi.advanceTimersByTimeAsync(3100);

    expect(invokeMock).not.toHaveBeenCalledWith('reload_session', expect.anything());
    expect(logs.some((l) => l.event === 'reload_skipped' && l.detail.includes('guard=mascot_draft_present'))).toBe(true);
  });

  it('ウェイク処理中 (isWakingForLiveQuotes) はスリープ復帰を検知しても自動リロードをスキップする (Issue #52)', async () => {
    const logs = [];
    let wakeResolve;
    let wakeCalled = false;

    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'log_session_recovery_event') {
        logs.push(args);
        return true;
      }
      if (cmd === 'get_live_quotes') {
        return { items: [], recent_shown: [] };
      }
      if (cmd === 'get_avatar_video_pack') {
        return {
          idle: 'data:video/mp4;base64,AAAA',
          waking: 'data:video/mp4;base64,BBBB',
          working: 'data:video/mp4;base64,CCCC',
          making_something: 'data:video/mp4;base64,DDDD',
          milestone_level_up: 'data:video/mp4;base64,EEEE',
          plugins: [{ name: 'dummy.mp4', data_url: 'data:video/mp4;base64,AAAA' }],
          setting: {},
          quotes: {},
        };
      }
      if (cmd === 'get_plugin_configs') {
        return {
          setting: {
            idle_threshold_sec: 1,
            action_interval_sec: 9999,
            default_action_duration_sec: 1,
            live_quotes: {
              enabled: true,
              target_mode: 'main',
              min_interval_min: 1,
              daily_limit: 6,
              quiet_hours_start: '03:00',
              quiet_hours_end: '03:01',
            },
          },
          quotes: {},
        };
      }
      if (cmd === 'send_live_quotes_wake') {
        wakeCalled = true;
        return new Promise((resolve) => {
          wakeResolve = resolve;
        });
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: false, hasDraft: false };
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      return {};
    });

    // 1. 初回IDLEアクション(1秒)完了後、action_interval_sec 待機中にライブつぶやきウェイクを発動させる
    await vi.advanceTimersByTimeAsync(3100);
    await vi.advanceTimersByTimeAsync(3100);
    expect(wakeCalled).toBe(true);

    // 2. ウェイク応答待ちのまま時刻を5分ジャンプさせてスリープ復帰を発生させる
    vi.setSystemTime(Date.now() + 5 * 60 * 1000);
    await vi.advanceTimersByTimeAsync(3100);

    expect(invokeMock).not.toHaveBeenCalledWith('reload_session', expect.anything());
    expect(logs.some((l) => l.event === 'reload_skipped' && l.detail.includes('guard=wake_in_progress'))).toBe(true);

    if (wakeResolve) wakeResolve({ sendResult: { success: true }, preWakeAssistant: '' });
  });

  it('連続失敗フォールバック自動リロードは1エピソードにつき1回限りで、取得成功時にリセットされる (Issue #52)', async () => {
    let reloadCount = 0;
    let limitResponse = { plan_name: '無料プラン', used_percent: null, remaining_percent: null, reset_text: '' };

    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_usage_limit') return limitResponse;
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/thread/room-1' };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: false, hasDraft: false };
      if (cmd === 'reload_session') {
        reloadCount += 1;
        return {
          executed: true,
          success: true,
          reason: args?.reason,
          before_url: 'https://muse.ai/thread/room-1',
          after_url: 'https://muse.ai/thread/room-1',
          url_matched: true,
          ready: true,
        };
      }
      return {};
    });

    const btnRefreshLimit = document.getElementById('btn-refresh-limit');

    // 1回目失敗: まだリロードしない
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(reloadCount).toBe(0);

    // 2回目連続失敗: フォールバックリロードが 1 回だけ発動
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(reloadCount).toBe(1);

    // 3回目・4回目失敗しても同一エピソードでは再リロードしない
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(reloadCount).toBe(1);

    // 取得成功でエピソードがリセットされる
    limitResponse = { plan_name: '無料プラン', used_percent: 30, remaining_percent: 70, reset_text: '11月14日リセット' };
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(document.getElementById('avatar-limit-badge').textContent).toBe('70%');

    // 新しいエピソードで再び連続2回失敗すると 1 回だけリロードが発動
    limitResponse = { plan_name: '無料プラン', used_percent: null, remaining_percent: null, reset_text: '' };
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(reloadCount).toBe(1);

    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(reloadCount).toBe(2);
  });

  it('session-reloaded イベント受信時に入力欄準備完了なら利用枠を再取得する (Issue #52)', async () => {
    expect(eventListeners['session-reloaded']).toBeDefined();
    invokeMock.mockClear();
    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_usage_limit') {
        return { plan_name: '無料プラン', used_percent: 15, remaining_percent: 85, reset_text: '11月14日リセット' };
      }
      return {};
    });

    eventListeners['session-reloaded']({
      payload: {
        executed: true,
        success: true,
        reason: 'manual_tray',
        ready: true,
        url_matched: true,
      },
    });
    await vi.advanceTimersByTimeAsync(50);

    expect(invokeMock).toHaveBeenCalledWith('get_usage_limit', { forceRefresh: true });
    expect(document.getElementById('avatar-limit-badge').textContent).toBe('85%');
  });

  it('通常メッセージとつぶやき（ひとりごと）で吹き出しタイトルと is-quote クラスが切り替わる (Issue #56)', async () => {
    // 初回同期（ベースライン記録）を完了させる
    await vi.advanceTimersByTimeAsync(2000);

    const bubble = document.getElementById('mascot-bubble');
    const titleEl = bubble.querySelector('.mascot-bubble-title');
    const avatarContainer = document.getElementById('avatar-container');

    // 1. タッチリアクション（つぶやき系）の単クリックで is-quote & 💭 ひとりごと になる
    avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
    window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
    await vi.advanceTimersByTimeAsync(300);

    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubble.classList.contains('is-quote')).toBe(true);
    expect(titleEl.textContent).toBe('💭 ひとりごと');

    // 2. 閉じるボタンで hidden かつ is-quote / タイトルがリセットされる
    document.getElementById('btn-bubble-close').click();
    expect(bubble.classList.contains('hidden')).toBe(true);
    expect(bubble.classList.contains('is-quote')).toBe(false);
    expect(titleEl.textContent).toBe('Muse');

    // 3. Muse からの通常メッセージ受信時は is-quote 無し & タイトル Muse になる
    if (eventListeners['session-visibility-changed']) {
      eventListeners['session-visibility-changed']({ payload: false });
    }
    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/?__pwa=1' };
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      if (cmd === 'get_chat_messages') {
        return [
          { role: 'assistant', text: '初期メッセージ' },
          { role: 'assistant', text: '通常の新着返信です！' },
        ];
      }
      return {};
    });
    await vi.advanceTimersByTimeAsync(5000);

    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubble.classList.contains('is-quote')).toBe(false);
    expect(titleEl.textContent).toBe('Muse');
  });

  it('ステータスピルにアバター名が返された場合は誤表示せず state に応じたフォールバック文言を表示する (Issue #57)', async () => {
    await vi.advanceTimersByTimeAsync(2000);

    const avatarNameEl = document.getElementById('avatar-name');
    avatarNameEl.textContent = 'ラッキー';
    const statusPill = document.getElementById('avatar-status-pill');
    const statusTextEl = document.getElementById('avatar-status-text');

    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/?__pwa=1' };
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_avatar_state') return { state: 'working', statusText: 'ラッキー' };
      return {};
    });

    await vi.advanceTimersByTimeAsync(3100);

    expect(statusPill.classList.contains('hidden')).toBe(false);
    expect(statusTextEl.textContent).toBe('🛠️ 作業中');
    expect(statusTextEl.textContent).not.toContain('ラッキー');
  });

  it('マスコットモード時に表示中のインタラクティブ要素矩形のみを update_mascot_hit_rects へ同期する (Issue #60)', async () => {
    const avatarCol = document.getElementById('avatar-column');
    const bubble = document.getElementById('mascot-bubble');
    const inputBar = document.getElementById('mascot-input-bar');
    const closeBtn = document.getElementById('btn-bubble-close');

    avatarCol.getBoundingClientRect = () => ({ left: 492, top: 45, width: 120, height: 170 });
    bubble.getBoundingClientRect = () => ({ left: 10, top: 60, width: 460, height: 140 });
    inputBar.getBoundingClientRect = () => ({ left: 10, top: 109, width: 460, height: 42 });

    await vi.advanceTimersByTimeAsync(2100);
    closeBtn.click();
    await vi.advanceTimersByTimeAsync(100);
    let hitCalls = invokeMock.mock.calls.filter(([cmd]) => cmd === 'update_mascot_hit_rects');
    expect(hitCalls.length).toBeGreaterThan(0);
    expect(hitCalls[hitCalls.length - 1][1].rects).toEqual([
      { x: 492, y: 45, width: 120, height: 170 },
    ]);

    // 新着メッセージで吹き出しが表示されると、アバター + 吹き出しの2矩形が同期される
    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/?__pwa=1' };
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      if (cmd === 'get_chat_messages') {
        return [
          { role: 'assistant', text: '初期メッセージ' },
          { role: 'assistant', text: 'テスト吹き出しです' },
        ];
      }
      return {};
    });
    await vi.advanceTimersByTimeAsync(3200);
    expect(bubble.classList.contains('hidden')).toBe(false);
    hitCalls = invokeMock.mock.calls.filter(([cmd]) => cmd === 'update_mascot_hit_rects');
    expect(hitCalls[hitCalls.length - 1][1].rects).toEqual([
      { x: 492, y: 45, width: 120, height: 170 },
      { x: 10, y: 60, width: 460, height: 140 },
    ]);

    // 吹き出しを閉じると再びアバター矩形のみに戻る
    closeBtn.click();
    await vi.advanceTimersByTimeAsync(100);
    expect(bubble.classList.contains('hidden')).toBe(true);
    hitCalls = invokeMock.mock.calls.filter(([cmd]) => cmd === 'update_mascot_hit_rects');
    expect(hitCalls[hitCalls.length - 1][1].rects).toEqual([
      { x: 492, y: 45, width: 120, height: 170 },
    ]);
  });

  it('マスコットからセッション画面を開いた際・visibility切替時にホバー状態(is-hovered)がクリアされる (Issue #61)', async () => {
    const avatarColumn = document.getElementById('avatar-column');
    const avatarContainer = document.getElementById('avatar-container');
    const mascotRestoreBtn = document.getElementById('mascot-restore-btn');
    const quickInputBtn = document.getElementById('btn-mascot-quick-input');

    // ホバーで is-hovered が付与される
    avatarColumn.dispatchEvent(new Event('pointerenter'));
    avatarContainer.dispatchEvent(new Event('pointerenter'));
    mascotRestoreBtn.dispatchEvent(new Event('pointerenter'));
    quickInputBtn.dispatchEvent(new Event('pointerenter'));
    expect(avatarColumn.classList.contains('is-hovered')).toBe(true);
    expect(avatarContainer.classList.contains('is-hovered')).toBe(true);
    expect(mascotRestoreBtn.classList.contains('is-hovered')).toBe(true);
    expect(quickInputBtn.classList.contains('is-hovered')).toBe(true);

    // ⤢ ボタンクリックでセッション画面を開くと即座に全ホバー状態が解除される
    mascotRestoreBtn.click();
    await vi.advanceTimersByTimeAsync(20);
    expect(avatarColumn.classList.contains('is-hovered')).toBe(false);
    expect(avatarContainer.classList.contains('is-hovered')).toBe(false);
    expect(mascotRestoreBtn.classList.contains('is-hovered')).toBe(false);
    expect(quickInputBtn.classList.contains('is-hovered')).toBe(false);

    // session-visibility-changed(false)（セッション最小化でマスコット復帰）でも残留しない
    avatarContainer.classList.add('is-hovered');
    mascotRestoreBtn.classList.add('is-hovered');
    eventListeners['session-visibility-changed']?.({ payload: false });
    expect(avatarContainer.classList.contains('is-hovered')).toBe(false);
    expect(mascotRestoreBtn.classList.contains('is-hovered')).toBe(false);
  });

  it('マスコットドラッグ中にblurでホバー解除されてもドラッグ終了後のpointermoveでis-hoveredが復帰する (Issue #62)', async () => {
    const avatarColumn = document.getElementById('avatar-column');
    const avatarContainer = document.getElementById('avatar-container');

    document.body.classList.add('mode-mascot');
    avatarContainer.dispatchEvent(new MouseEvent('mousedown', { button: 0, screenX: 100, screenY: 100, bubbles: true }));
    window.dispatchEvent(new MouseEvent('mousemove', { screenX: 120, screenY: 120 }));
    await vi.advanceTimersByTimeAsync(20);

    // ドラッグ開始で blur が発火してホバー解除される想定
    window.dispatchEvent(new Event('blur'));
    expect(avatarContainer.classList.contains('is-hovered')).toBe(false);

    // ドラッグ完了後（mousemove/pointermove）で再びホバー表示が復帰する
    avatarColumn.dispatchEvent(new Event('pointermove'));
    avatarContainer.dispatchEvent(new Event('pointermove'));
    expect(avatarColumn.classList.contains('is-hovered')).toBe(true);
    expect(avatarContainer.classList.contains('is-hovered')).toBe(true);
  });

  it('おまかせショートカットのチップ押下で即送信されず入力欄に文面がセットされ、Enterで送信される (Issue #68)', async () => {
    const quickInputBtn = document.getElementById('btn-mascot-quick-input');
    const mascotInputBar = document.getElementById('mascot-input-bar');
    const mascotInputField = document.getElementById('mascot-input-field');
    const shortcutNote = document.getElementById('mascot-shortcut-note');

    quickInputBtn.click();
    expect(mascotInputBar.classList.contains('hidden')).toBe(false);

    const chips = document.querySelectorAll('.mascot-shortcut-chip');
    expect(chips.length).toBe(4);
    expect(chips[0].textContent).toBe('物忘れが多いから改善して');
    expect(chips[0].title).toBe('Museの覚えたことが古くなったり、思い違いが増えてきたと感じたら');
    expect(chips[1].title).toBe('会話が長くなって重く感じたら。要約して新しいチャットへ引き継ぎます');
    expect(chips[2].title).toBe('まだ知らない便利な使い方を教えてほしいときに');
    expect(chips[3].title).toBe('一日の終わりに、今日のやりとりを振り返りたいときに');

    // 1つ目のチップをクリックしても即送信されず、プレビュー状態になる
    chips[0].click();
    expect(chips[0].classList.contains('active')).toBe(true);
    expect(mascotInputField.value).toContain('MEMORY.md');
    expect(shortcutNote.classList.contains('is-selected')).toBe(true);
    expect(invokeMock).not.toHaveBeenCalledWith('send_chat_message', expect.anything());

    // Enter で現在アクティブなチャットへ送信される
    mascotInputField.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', isComposing: false, bubbles: true }));
    await vi.advanceTimersByTimeAsync(20);
    expect(invokeMock).toHaveBeenCalledWith('send_chat_message', {
      text: expect.stringContaining('MEMORY.md'),
    });
    expect(mascotInputBar.classList.contains('hidden')).toBe(true);
    expect(chips[0].classList.contains('active')).toBe(false);
  });

  it('新バージョン検知時に更新バッジ表示・アップデート吹き出し表示・shown通知が行われる (Issue #70)', async () => {
    const updateInfo = {
      update_available: true,
      current_version: '1.1.11',
      latest_version: '1.2.0',
      show_badge: true,
      show_bubble: true,
      distribution_url: 'https://mowthow-works.com/desktop-mascot-for-muse/',
      notify_enabled: true,
    };

    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_usage_limit') {
        return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '11月14日リセット' };
      }
      if (cmd === 'check_for_app_update') return updateInfo;
      if (cmd === 'handle_update_notification_action') {
        return { ...updateInfo, show_bubble: false };
      }
      return {};
    });

    document.getElementById('btn-refresh-limit').click();
    await vi.advanceTimersByTimeAsync(1000);

    const badge = document.getElementById('avatar-update-badge');
    const bubble = document.getElementById('mascot-bubble');
    const titleEl = bubble.querySelector('.mascot-bubble-title');
    const textEl = document.getElementById('mascot-bubble-text');

    expect(badge.classList.contains('hidden')).toBe(false);
    expect(badge.textContent).toBe('↑');
    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubble.classList.contains('is-update')).toBe(true);
    expect(titleEl.textContent).toBe('🔔 アップデート');
    expect(textEl.textContent).toBe('新しいバージョン v1.2.0 が出てるよ！');
    expect(invokeMock).toHaveBeenCalledWith('handle_update_notification_action', {
      action: 'shown',
      version: '1.2.0',
    });
  });

  it('アップデート吹き出しの3アクションボタンと更新バッジクリックが正しく動作し利用枠再取得が誤発火しない (Issue #70)', async () => {
    const updateInfo = {
      update_available: true,
      current_version: '1.1.11',
      latest_version: '1.2.0',
      show_badge: true,
      show_bubble: true,
      distribution_url: 'https://mowthow-works.com/desktop-mascot-for-muse/',
      notify_enabled: true,
    };

    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_usage_limit') {
        return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '11月14日リセット' };
      }
      if (cmd === 'check_for_app_update') return updateInfo;
      if (cmd === 'handle_update_notification_action') {
        return { ...updateInfo, show_bubble: false };
      }
      if (cmd === 'open_release_page') return null;
      return {};
    });

    const btnRefreshLimit = document.getElementById('btn-refresh-limit');
    const bubble = document.getElementById('mascot-bubble');

    // 1. open ボタン
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(1000);
    const openBtn = document.querySelector('.mascot-update-action-open');
    const snoozeBtn = document.querySelector('.mascot-update-action-snooze');
    const skipBtn = document.querySelector('.mascot-update-action-skip');
    expect(openBtn).not.toBeNull();
    expect(snoozeBtn).not.toBeNull();
    expect(skipBtn).not.toBeNull();

    openBtn.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(bubble.classList.contains('hidden')).toBe(true);
    expect(invokeMock).toHaveBeenCalledWith('handle_update_notification_action', {
      action: 'open',
      version: '1.2.0',
    });

    // 2. snooze ボタン
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(1000);
    document.querySelector('.mascot-update-action-snooze').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(bubble.classList.contains('hidden')).toBe(true);
    expect(invokeMock).toHaveBeenCalledWith('handle_update_notification_action', {
      action: 'snooze',
      version: '1.2.0',
    });

    // 3. skip ボタン
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(1000);
    document.querySelector('.mascot-update-action-skip').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(bubble.classList.contains('hidden')).toBe(true);
    expect(invokeMock).toHaveBeenCalledWith('handle_update_notification_action', {
      action: 'skip',
      version: '1.2.0',
    });

    // 4. 更新バッジクリックで open_release_page のみ発火し、ネームプレートの get_usage_limit(forceRefresh:true) が誤発火しないこと
    invokeMock.mockClear();
    const badge = document.getElementById('avatar-update-badge');
    expect(badge.classList.contains('hidden')).toBe(false);
    badge.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    badge.dispatchEvent(new Event('pointerup', { bubbles: true }));
    badge.click();
    await vi.advanceTimersByTimeAsync(50);

    expect(invokeMock).toHaveBeenCalledWith('open_release_page');
    expect(invokeMock).not.toHaveBeenCalledWith('get_usage_limit', { forceRefresh: true });
    expect(invokeMock).not.toHaveBeenCalledWith('drag_window');
  });

  it('Issue #72: 外部 TTS ブリッジの読み上げ対象判定・割り込み再生・世代破棄・無音フォールバックが正しく動作すること', async () => {
    const playedAudios = [];
    const origAudio = window.Audio;
    window.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.paused = false;
        this.played = false;
        this.listeners = {};
        playedAudios.push(this);
      }
      addEventListener(type, fn) {
        this.listeners[type] = fn;
      }
      play() {
        this.played = true;
        return Promise.resolve();
      }
      pause() {
        this.paused = true;
      }
    };

    try {
      let pendingResolvers = [];
      let nextChatText = '初期メッセージ';
      let synthShouldFail = false;

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                endpoint_url: 'http://127.0.0.1:8080/tts',
                volume: 75,
                timeout_sec: 15,
              },
            },
            quotes: {
              touch_reactions: ['はーい！呼んだ？'],
              default_idle_quotes: ['今日もいい天気だね！'],
            },
          };
        }
        if (cmd === 'get_chat_messages') {
          return [{ role: 'assistant', text: nextChatText }];
        }
        if (cmd === 'synthesize_tts_audio') {
          if (synthShouldFail) {
            throw new Error('Connection refused');
          }
          return new Promise((resolve) => {
            pendingResolvers.push({ args, resolve });
          });
        }
        if (cmd === 'sync_mascot_bubble_direction') return true;
        if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
        return {};
      });

      const triggerAvatarTouch = () => {
        avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
        window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      };

      // 初回同期（ベースライン記録）を完了させる
      await vi.advanceTimersByTimeAsync(2000);

      // 1. デフォルト（TTS OFF）時はタッチしても synthesize_tts_audio は呼ばれない
      const avatarContainer = document.getElementById('avatar-container');
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(invokeMock).not.toHaveBeenCalledWith('synthesize_tts_audio', expect.anything());

      // 2. 設定ホットリロードで TTS を ON にする
      expect(typeof eventListeners['settings-updated']).toBe('function');
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 3. 1回目のタッチ（quote）で TTS 生成が開始される（吹き出し表示自体はブロックされない）
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(document.getElementById('mascot-bubble').classList.contains('hidden')).toBe(false);
      expect(pendingResolvers.length).toBe(1);
      expect(pendingResolvers[0].args).toEqual({
        text: 'はーい！呼んだ？',
        endpointUrl: 'http://127.0.0.1:8080/tts',
        timeoutSec: 15,
      });

      // 4. 1回目の生成が完了する前に短文のチャット返信が確定して割り込み発生
      //    さらに途中テキストの直後（1.5秒デバウンス内）に延長テキストが届いた場合は途中テキストがキャンセルされ全文のみ1回送信される
      nextChatText = '了解したよ！';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(100);
      // ストリーミング中（確定前）はまだ新しい TTS を呼ばない
      expect(pendingResolvers.length).toBe(1);
      // 1.0秒後に続きの文が届く → 途中テキストのデバウンスがキャンセルされ未送信のまま
      await vi.advanceTimersByTimeAsync(1000);
      expect(pendingResolvers.map((p) => p.args.text)).toEqual(['はーい！呼んだ？']);
      nextChatText = '了解したよ！すぐ確認するね。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(2100 + 1600);
      expect(pendingResolvers.length).toBe(2);
      expect(pendingResolvers[1].args.text).toBe('了解したよ！すぐ確認するね。');

      // 古い1回目のレスポンスが遅れて返ってきても世代番号により破棄され再生されない
      pendingResolvers[0].resolve('data:audio/mpeg;base64,OLD_AUDIO');
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios.length).toBe(0);

      // 最新の2回目のレスポンスのみが指定音量で再生される
      pendingResolvers[1].resolve('data:audio/mpeg;base64,NEW_AUDIO');
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios.length).toBe(1);
      expect(playedAudios[0].src).toBe('data:audio/mpeg;base64,NEW_AUDIO');
      expect(playedAudios[0].volume).toBeCloseTo(0.75, 2);
      expect(playedAudios[0].played).toBe(true);

      // 5. 再生中に吹き出しを閉じると再生中 Audio が停止される
      document.getElementById('btn-bubble-close').click();
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios[0].paused).toBe(true);

      // 6. 104文字・2段落の雑談返信は文単位チャンク分割＋1チャンク先読みパイプラインで順次再生される (Issue #73)
      pendingResolvers = [];
      playedAudios.length = 0;
      nextChatText = 'やったね！マスコットが喋ったんだ。\n\n今朝 Issue を書いたばかりなのに、もう実働とは。ガジェットで作った仕掛けが、その日のうちにマスコットへ還流したわけだ。これぞ「作ったものが次に活きる」ってやつだね。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(2200 + 1600);
      // まず1チャンク目（短片「やったね！」は次文と結合されて17文字）のみが送信される（同時リクエスト最大1本）
      expect(pendingResolvers.length).toBe(1);
      expect(pendingResolvers[0].args.text).toBe('やったね！マスコットが喋ったんだ。');

      // 1チャンク目が返ると再生が開始され、同時に2チャンク目が先読み送信される
      pendingResolvers[0].resolve('data:audio/mpeg;base64,CHUNK_0');
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios.length).toBe(1);
      expect(playedAudios[0].src).toBe('data:audio/mpeg;base64,CHUNK_0');
      expect(pendingResolvers.length).toBe(2);
      expect(pendingResolvers[1].args.text).toBe('今朝 Issue を書いたばかりなのに、もう実働とは。');

      // 2チャンク目の生成が完了しても、1チャンク目再生中はまだ2チャンク目を再生開始しない
      pendingResolvers[1].resolve('data:audio/mpeg;base64,CHUNK_1');
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios.length).toBe(1);

      // 1チャンク目の再生完了（ended）で即座に2チャンク目が再生され、3チャンク目が先読み送信される
      playedAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios.length).toBe(2);
      expect(playedAudios[1].src).toBe('data:audio/mpeg;base64,CHUNK_1');
      expect(pendingResolvers.length).toBe(3);
      expect(pendingResolvers[2].args.text).toBe('ガジェットで作った仕掛けが、その日のうちにマスコットへ還流したわけだ。');

      // 3チャンク目が失敗（null返却扱い）でもパイプラインは壊れず4チャンク目へ継続する
      pendingResolvers[2].resolve('');
      playedAudios[1].listeners.ended();
      await vi.advanceTimersByTimeAsync(20);
      expect(pendingResolvers.length).toBe(4);
      expect(pendingResolvers[3].args.text).toBe('これぞ「作ったものが次に活きる」ってやつだね。');

      // 4チャンク目の生成途中で吹き出しを閉じるとキャンセルされ、後から返っても再生されない
      document.getElementById('btn-bubble-close').click();
      await vi.advanceTimersByTimeAsync(20);
      pendingResolvers[3].resolve('data:audio/mpeg;base64,CHUNK_3_CANCELLED');
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios.length).toBe(2);

      // 7. コードブロック・URL・Markdown記号は自動除去して本文を読み上げ、1000文字超は安全弁でスキップする
      pendingResolvers = [];
      nextChatText = '## テスト結果\n**成功**しました！詳細は https://example.com/test を確認してください。\n```js\nconsole.log("skip");\n```\n次のステップへ進みましょう。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(2200 + 1600);
      expect(pendingResolvers.length).toBe(1);
      expect(pendingResolvers[0].args.text).toBe('テスト結果成功しました！');
      expect(pendingResolvers[0].args.text).not.toContain('https://');
      expect(pendingResolvers[0].args.text).not.toContain('console.log');
      document.getElementById('btn-bubble-close').click();
      await vi.advanceTimersByTimeAsync(20);

      pendingResolvers = [];
      nextChatText = 'あ'.repeat(1005);
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(2200 + 1600);
      expect(pendingResolvers.length).toBe(0);

      // 8. 同一セリフの連続タッチ（quote）でも2回目がスキップされず読み上げられる
      pendingResolvers = [];
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(pendingResolvers.length).toBe(1);
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(pendingResolvers.length).toBe(2);

      // 9. TTS 再生中に吹き出しの自動非表示時間（30秒）が経過しても吹き出しは閉じず音声も止まらず、再生完了後に自動で閉じる
      playedAudios.length = 0;
      pendingResolvers[1].resolve('data:audio/mpeg;base64,PLAYING_AUDIO');
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios.length).toBe(1);
      // 35秒経過（bubble_display_duration_sec=30秒を超過）しても再生中なので閉じない＆停止しない
      await vi.advanceTimersByTimeAsync(35000);
      expect(document.getElementById('mascot-bubble').classList.contains('hidden')).toBe(false);
      expect(playedAudios[0].paused).toBe(false);
      // 再生完了（ended）イベント発火後、余韻（1.5秒）を経て自動で閉じる
      playedAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(1600);
      expect(document.getElementById('mascot-bubble').classList.contains('hidden')).toBe(true);

      // 10. TTS サーバー接続エラー時でも吹き出し表示は正常継続し無音フォールバックする
      synthShouldFail = true;
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(document.getElementById('mascot-bubble').classList.contains('hidden')).toBe(false);
    } finally {
      window.Audio = origAudio;
    }
  });

  it('Issue #74: 吹き出しヘッダーの TTS ステータス表示（準備中・再生中・クリック停止・対象外・未接続/タイムアウト・OFF非表示）が正しく遷移すること', async () => {
    const playedAudios = [];
    const origAudio = window.Audio;
    window.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.paused = false;
        this.listeners = {};
        playedAudios.push(this);
      }
      addEventListener(type, fn) {
        this.listeners[type] = fn;
      }
      play() {
        return Promise.resolve();
      }
      pause() {
        this.paused = true;
      }
    };

    try {
      let pendingResolvers = [];
      let nextChatText = '初期メッセージ';
      let synthError = null;

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                endpoint_url: 'http://127.0.0.1:8080/tts',
                volume: 80,
                timeout_sec: 30,
              },
            },
            quotes: {
              touch_reactions: ['はーい！呼んだ？'],
            },
          };
        }
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: nextChatText }];
        if (cmd === 'synthesize_tts_audio') {
          if (synthError) throw synthError;
          return new Promise((resolve) => pendingResolvers.push({ args, resolve }));
        }
        if (cmd === 'sync_mascot_bubble_direction') return true;
        if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
        return {};
      });

      await vi.advanceTimersByTimeAsync(2000);
      const avatarContainer = document.getElementById('avatar-container');
      const statusEl = document.getElementById('mascot-tts-status');
      const labelEl = document.getElementById('mascot-tts-label');
      const bubble = document.getElementById('mascot-bubble');
      const triggerTouch = () => {
        avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
        window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      };

      // 1. TTS OFF 時は非表示
      triggerTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(statusEl.classList.contains('hidden')).toBe(true);

      // TTS ON に切替
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 2. 生成中は is-preparing（準備中…）
      triggerTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(statusEl.classList.contains('hidden')).toBe(false);
      expect(statusEl.classList.contains('is-preparing')).toBe(true);
      expect(labelEl.textContent).toBe('準備中…');

      // 3. 音声返却後は is-playing（再生中）
      pendingResolvers[0].resolve('data:audio/mpeg;base64,AUDIO_OK');
      await vi.advanceTimersByTimeAsync(20);
      expect(statusEl.classList.contains('is-playing')).toBe(true);
      expect(labelEl.textContent).toBe('再生中');

      // 4. 再生中にバッジをクリックすると吹き出しは閉じずに音声のみ停止＆非表示に戻る（通常画面復帰も誤発火しない）
      invokeMock.mockClear();
      statusEl.click();
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios[0].paused).toBe(true);
      expect(bubble.classList.contains('hidden')).toBe(false);
      expect(statusEl.classList.contains('hidden')).toBe(true);
      expect(invokeMock).not.toHaveBeenCalledWith('restore_from_mascot');

      // 5. 対象外（1000文字超）は is-skipped（対象外）
      nextChatText = 'あ'.repeat(1005);
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(2200);
      expect(statusEl.classList.contains('hidden')).toBe(false);
      expect(statusEl.classList.contains('is-skipped')).toBe(true);
      expect(labelEl.textContent).toBe('対象外');

      // 6. 接続失敗は is-error（TTS未接続）
      synthError = new Error('Connection refused');
      triggerTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(statusEl.classList.contains('hidden')).toBe(false);
      expect(statusEl.classList.contains('is-error')).toBe(true);
      expect(labelEl.textContent).toBe('TTS未接続');

      // 7. タイムアウトは is-error（TTSタイムアウト）
      synthError = new Error('TTS request failed: Operation timed out after 30001 milliseconds');
      triggerTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(statusEl.classList.contains('is-error')).toBe(true);
      expect(labelEl.textContent).toBe('TTSタイムアウト');
    } finally {
      window.Audio = origAudio;
    }
  });

  it('Issue #80: リップシンク素材(4step)が配置されている場合、TTS再生中のみリップシンクレイヤーが有効化し完了後に元の動画へ戻ること', async () => {
    const playedAudios = [];
    const origAudio = window.Audio;
    window.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.paused = false;
        this.listeners = {};
        playedAudios.push(this);
      }
      addEventListener(type, fn) {
        this.listeners[type] = fn;
      }
      play() {
        return Promise.resolve();
      }
      pause() {
        this.paused = true;
      }
    };

    try {
      let pendingResolvers = [];
      let lipsyncReady = false;

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                endpoint_url: 'http://127.0.0.1:8080/tts',
                volume: 80,
                timeout_sec: 30,
              },
            },
            quotes: { touch_reactions: ['こんにちは！'] },
          };
        }
        if (cmd === 'get_lipsync_pack') {
          if (!lipsyncReady) {
            return { ready_mode: 'incomplete', close: null, small: null, mid: null, open: null, blink: null };
          }
          return {
            ready_mode: '4step',
            close: 'data:image/png;base64,CLOSE',
            small: 'data:image/png;base64,SMALL',
            mid: 'data:image/png;base64,MID',
            open: 'data:image/png;base64,OPEN',
            blink: null,
          };
        }
        if (cmd === 'synthesize_tts_audio') {
          return new Promise((resolve) => pendingResolvers.push({ args, resolve }));
        }
        if (cmd === 'sync_mascot_bubble_direction') return true;
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
        if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
        return {};
      });

      await vi.advanceTimersByTimeAsync(2000);
      const avatarContainer = document.getElementById('avatar-container');
      const lipsyncCanvas = document.getElementById('avatar-lipsync-canvas');
      const triggerTouch = () => {
        avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
        window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      };

      // 1. 素材未配置(incomplete)のときは TTS 再生中でも is-active にならない
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);
      triggerTouch();
      await vi.advanceTimersByTimeAsync(350);
      pendingResolvers[0].resolve('data:audio/mpeg;base64,AUDIO_1');
      await vi.advanceTimersByTimeAsync(20);
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(false);
      playedAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(350);

      // 2. 素材配置(4step)後にホットリロードすると、TTS 再生中に is-active になる
      lipsyncReady = true;
      pendingResolvers = [];
      playedAudios.length = 0;
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      triggerTouch();
      await vi.advanceTimersByTimeAsync(350);
      pendingResolvers[0].resolve('data:audio/mpeg;base64,AUDIO_2');
      await vi.advanceTimersByTimeAsync(20);
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(true);
      expect(lipsyncCanvas.dataset.lipsyncSlot).toBe('open');

      // 3. 再生終了後、余韻（280ms）を経て is-active が解除され元の動画へ戻る
      playedAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(100);
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(true);
      await vi.advanceTimersByTimeAsync(250);
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(false);
    } finally {
      window.Audio = origAudio;
    }
  });

  it('Issue #81: parts モードでは close.png 上に目・口パーツを独立合成し、再生中・再生終了後の状態遷移が正しく動くこと', async () => {
    const playedAudios = [];
    const origAudio = window.Audio;
    window.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.listeners = {};
        playedAudios.push(this);
      }
      addEventListener(type, fn) {
        this.listeners[type] = fn;
      }
      play() {
        return Promise.resolve();
      }
      pause() {
        this.paused = true;
      }
    };

    try {
      let pendingResolvers = [];
      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                endpoint_url: 'http://127.0.0.1:8080/tts',
                volume: 80,
                timeout_sec: 30,
              },
            },
            quotes: { touch_reactions: ['こんにちは！'] },
          };
        }
        if (cmd === 'get_lipsync_pack') {
          return {
            ready_mode: 'parts',
            close: 'data:image/png;base64,CLOSE',
            small: null,
            mid: null,
            open: null,
            blink: null,
            eye_half: 'data:image/png;base64,EYE_HALF',
            eye_close: 'data:image/png;base64,EYE_CLOSE',
            mouth_small: 'data:image/png;base64,M_SMALL',
            mouth_mid: 'data:image/png;base64,M_MID',
            mouth_open: 'data:image/png;base64,M_OPEN',
          };
        }
        if (cmd === 'synthesize_tts_audio') {
          return new Promise((resolve) => pendingResolvers.push({ args, resolve }));
        }
        if (cmd === 'sync_mascot_bubble_direction') return true;
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
        if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
        return {};
      });

      await vi.advanceTimersByTimeAsync(2000);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      const avatarContainer = document.getElementById('avatar-container');
      const lipsyncCanvas = document.getElementById('avatar-lipsync-canvas');
      avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      await vi.advanceTimersByTimeAsync(350);

      pendingResolvers[0].resolve('data:audio/mpeg;base64,AUDIO_PARTS');
      await vi.advanceTimersByTimeAsync(20);
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(true);
      expect(lipsyncCanvas.dataset.lipsyncSlot).toBe('open');
      expect(lipsyncCanvas.dataset.lipsyncEye).toBe('open');

      playedAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(350);
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(false);
      expect(lipsyncCanvas.dataset.lipsyncEye).toBe('');

      // 目パーツのみ（口パーツなし）の独立判定でも TTS 再生中は有効になり、口は close を維持すること
      pendingResolvers = [];
      playedAudios.length = 0;
      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                endpoint_url: 'http://127.0.0.1:8080/tts',
                volume: 80,
                timeout_sec: 30,
              },
            },
            quotes: { touch_reactions: ['まばたきのみテスト'] },
          };
        }
        if (cmd === 'get_lipsync_pack') {
          return {
            ready_mode: 'parts',
            close: 'data:image/png;base64,CLOSE',
            small: null,
            mid: null,
            open: null,
            blink: null,
            eye_half: null,
            eye_close: 'data:image/png;base64,EYE_CLOSE',
            mouth_small: null,
            mouth_mid: null,
            mouth_open: null,
          };
        }
        if (cmd === 'synthesize_tts_audio') {
          return new Promise((resolve) => pendingResolvers.push({ args, resolve }));
        }
        if (cmd === 'sync_mascot_bubble_direction') return true;
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
        if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
        return {};
      });

      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);
      avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      await vi.advanceTimersByTimeAsync(350);

      pendingResolvers[0].resolve('data:audio/mpeg;base64,AUDIO_EYE_ONLY');
      await vi.advanceTimersByTimeAsync(20);
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(true);
      expect(lipsyncCanvas.dataset.lipsyncSlot).toBe('close');
      expect(lipsyncCanvas.dataset.lipsyncEye).toBe('open');
      playedAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(350);
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(false);
    } finally {
      window.Audio = origAudio;
    }
  });
});
