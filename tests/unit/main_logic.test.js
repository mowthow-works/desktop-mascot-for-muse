import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const indexHtml = fs.readFileSync(path.resolve(__dirname, '../../src/index.html'), 'utf-8');
const sttAudioJs = fs.readFileSync(path.resolve(__dirname, '../../src/stt_audio.js'), 'utf-8');
const emotionTagsJs = fs.readFileSync(path.resolve(__dirname, '../../src/emotion_tags.js'), 'utf-8');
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

    // Execute stt_audio.js and main.js in current window context
    const runSttAudio = new Function(sttAudioJs);
    runSttAudio();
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
    // Issue #93: セッション表示中で自動リロードがスキップされても、Rust 側の保留リカバリフラグは立てておき
    // 後続の背面/非表示時の入力バー・MCP 送信前で安全に回収できるようにする
    expect(invokeMock).toHaveBeenCalledWith('mark_pending_post_resume_recovery', {
      reason: 'frontend_heartbeat_sleep_resume',
    });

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

  it('Issue #161: from_cache_fallback:true は%バッジ表示を維持しつつ連続失敗カウントを進め自動リロードを発動し、fetch_skipped:true は失敗カウントしない', async () => {
    let reloadCount = 0;
    let limitResponse = {
      plan_name: '無料プラン',
      used_percent: 97,
      remaining_percent: 3,
      reset_text: '1月2日リセット',
      from_cache_fallback: false,
      fetch_skipped: true,
    };

    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_usage_limit') return limitResponse;
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/?__pwa=1' };
      if (cmd === 'inspect_session_reload_safety') return { isGenerating: false, hasDraft: false };
      if (cmd === 'reload_session') {
        reloadCount += 1;
        return {
          executed: true,
          success: true,
          reason: args?.reason,
          before_url: 'https://muse.ai/?__pwa=1',
          after_url: 'https://muse.ai/?__pwa=1',
          url_matched: true,
          ready: true,
        };
      }
      return {};
    });

    const btnRefreshLimit = document.getElementById('btn-refresh-limit');

    // 1. fetch_skipped:true（生成中・ログアウト中等）は何回返っても失敗カウントされずリロードしない
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(reloadCount).toBe(0);
    expect(document.getElementById('avatar-limit-badge').textContent).toBe('3%');

    // 2. from_cache_fallback:true（500等で前回キャッシュ返却）はバッジ維持のまま 2 回連続失敗で自動リロードが発動する
    limitResponse = {
      plan_name: '無料プラン',
      used_percent: 97,
      remaining_percent: 3,
      reset_text: '1月2日リセット',
      from_cache_fallback: true,
      fetch_skipped: false,
    };
    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(reloadCount).toBe(0);
    expect(document.getElementById('avatar-limit-badge').textContent).toBe('3%');

    btnRefreshLimit.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(reloadCount).toBe(1);
    expect(document.getElementById('avatar-limit-badge').textContent).toBe('3%');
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
        priority: 'monologue',
        clientId: 'muse',
        coordinationEnabled: true,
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

  it('Issue #84: stt_audio.js が 48kHz PCM を 16kHz モノラル 16bit WAV へ正確にダウンサンプル・エンコードできること', () => {
    const { encodePcm16kMonoToWavBytes, uint8ArrayToBase64 } = window.MascotSttAudio;
    // 48kHz で 0.5 秒分 (24000 サンプル) のサイン波
    const src = new Float32Array(24000);
    for (let i = 0; i < src.length; i++) {
      src[i] = Math.sin((2 * Math.PI * 440 * i) / 48000) * 0.5;
    }
    const wav = encodePcm16kMonoToWavBytes(src, 48000);
    expect(String.fromCharCode(...wav.slice(0, 4))).toBe('RIFF');
    expect(String.fromCharCode(...wav.slice(8, 12))).toBe('WAVE');
    const view = new DataView(wav.buffer, wav.byteOffset, wav.byteLength);
    expect(view.getUint16(20, true)).toBe(1); // PCM
    expect(view.getUint16(22, true)).toBe(1); // mono
    expect(view.getUint32(24, true)).toBe(16000); // 16kHz
    expect(view.getUint16(34, true)).toBe(16); // 16bit
    expect(wav.byteLength).toBe(44 + 8000 * 2); // 0.5s * 16000 * 2 bytes
    const b64 = uint8ArrayToBase64(wav);
    expect(b64.startsWith('UklGR')).toBe(true);
  });

  it('Issue #84: クイック入力バーの音声入力が確認送信・自動送信・未接続フォールバックを正しく処理すること', async () => {
    const micBtn = document.getElementById('btn-mascot-input-mic');
    const quickBtn = document.getElementById('btn-mascot-quick-input');
    const inputField = document.getElementById('mascot-input-field');
    const sttStatus = document.getElementById('mascot-stt-status');

    // 既定(OFF)ではマイクボタン非表示
    expect(micBtn.classList.contains('hidden')).toBe(true);

    let sttEnabled = true;
    let sttAutoSend = false;
    let sttMode = 'ok';
    const sentTexts = [];

    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_plugin_configs') {
        return {
          setting: {
            sound_enabled: false,
            bubble_display_duration_sec: 30,
            stt: {
              enabled: sttEnabled,
              endpoint_url: 'http://127.0.0.1:8081',
              timeout_sec: 30,
              auto_send: sttAutoSend,
            },
          },
          quotes: {},
        };
      }
      if (cmd === 'transcribe_stt_audio') {
        if (sttMode === 'offline') {
          throw new Error('STTBridge に接続できませんでした');
        }
        if (sttMode === 'empty') {
          return { text: '', language: 'ja', duration_sec: 0.5 };
        }
        return { text: '今日の天気はどうかな', language: 'ja', duration_sec: 1.5 };
      }
      if (cmd === 'send_chat_message') {
        sentTexts.push(args.text);
        return { ok: true };
      }
      if (cmd === 'sync_mascot_bubble_direction') return true;
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
      return {};
    });

    window.__MOCK_STT_RECORDER__ = {};
    try {
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);

      expect(micBtn.classList.contains('hidden')).toBe(false);
      quickBtn.click();

      // 1) 既定（確認送信）: 録音開始 -> 停止 -> 入力欄に入り自動送信されない
      micBtn.click();
      await vi.advanceTimersByTimeAsync(20);
      expect(micBtn.classList.contains('is-recording')).toBe(true);
      expect(sttStatus.classList.contains('is-recording')).toBe(true);

      micBtn.click();
      await vi.advanceTimersByTimeAsync(50);
      expect(inputField.value).toBe('今日の天気はどうかな');
      expect(sentTexts).toEqual([]);
      expect(sttStatus.classList.contains('is-success')).toBe(true);

      // Enter で確認送信できる
      inputField.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      await vi.advanceTimersByTimeAsync(50);
      expect(sentTexts).toEqual(['今日の天気はどうかな']);

      // 2) 未接続エラー時もエラー表示にとどまり、通常テキスト送信に影響しない
      await vi.advanceTimersByTimeAsync(900);
      quickBtn.click();
      sttMode = 'offline';
      micBtn.click();
      await vi.advanceTimersByTimeAsync(20);
      micBtn.click();
      await vi.advanceTimersByTimeAsync(50);
      expect(sttStatus.classList.contains('is-error')).toBe(true);
      expect(sttStatus.textContent).toContain('接続できませんでした');

      inputField.value = '手入力メッセージ';
      inputField.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      await vi.advanceTimersByTimeAsync(50);
      expect(sentTexts).toEqual(['今日の天気はどうかな', '手入力メッセージ']);

      // 3) 自動送信 ON 時は認識完了後にそのまま送信される
      await vi.advanceTimersByTimeAsync(900);
      sttAutoSend = true;
      sttMode = 'ok';
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);
      quickBtn.click();
      micBtn.click();
      await vi.advanceTimersByTimeAsync(20);
      micBtn.click();
      await vi.advanceTimersByTimeAsync(50);
      expect(sentTexts).toEqual(['今日の天気はどうかな', '手入力メッセージ', '今日の天気はどうかな']);
    } finally {
      delete window.__MOCK_STT_RECORDER__;
    }
  });

  it('Issue #84: createSilenceDetector が開始直後の無音で発動せず、発話後の連続無音でのみ1回発動すること', () => {
    const detector = window.MascotSttAudio.createSilenceDetector({
      speechThresholdRms: 0.02,
      silenceDurationMs: 1800,
    });

    // 録音開始直後（発話前）に 5 秒無音が続いても発動しない
    for (let i = 0; i < 20; i++) {
      const res = detector.feed(0.003, 250);
      expect(res.shouldStop).toBe(false);
      expect(res.hasSpoken).toBe(false);
    }

    // 発話を検知 → hasSpoken = true
    expect(detector.feed(0.08, 250).hasSpoken).toBe(true);

    // 1.0 秒無音 → まだ閾値 (1.8s) 未満
    for (let i = 0; i < 4; i++) {
      expect(detector.feed(0.005, 250).shouldStop).toBe(false);
    }

    // 再発話で無音カウンタがリセットされる
    const resetRes = detector.feed(0.06, 250);
    expect(resetRes.shouldStop).toBe(false);
    expect(resetRes.silenceAccumMs).toBe(0);

    // 1.75 秒無音 → まだ発動しない
    for (let i = 0; i < 7; i++) {
      expect(detector.feed(0.004, 250).shouldStop).toBe(false);
    }

    // 1.8 秒到達（+250ms）でちょうど 1 回だけ発動
    expect(detector.feed(0.004, 250).shouldStop).toBe(true);
    // 2回目以降は重複発火しない
    expect(detector.feed(0.004, 250).shouldStop).toBe(false);
  });

  it('Issue #84: PTT モードと無音検知自動停止（auto_send 連動・未接続フォールバック）が正しく動作すること', async () => {
    const micBtn = document.getElementById('btn-mascot-input-mic');
    const quickBtn = document.getElementById('btn-mascot-quick-input');
    const inputField = document.getElementById('mascot-input-field');
    const sttStatus = document.getElementById('mascot-stt-status');

    let sttConfig = {
      enabled: true,
      endpoint_url: 'http://127.0.0.1:8081',
      timeout_sec: 30,
      auto_send: false,
      recording_mode: 'ptt',
      silence_auto_stop: false,
    };
    let shouldFailStt = false;
    const sentTexts = [];

    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_plugin_configs') {
        return {
          setting: {
            sound_enabled: false,
            bubble_display_duration_sec: 30,
            stt: { ...sttConfig },
          },
          quotes: {},
        };
      }
      if (cmd === 'transcribe_stt_audio') {
        if (shouldFailStt) {
          throw new Error('STTBridge に接続できませんでした');
        }
        return { text: 'PTT音声テスト', language: 'ja', duration_sec: 1.2 };
      }
      if (cmd === 'send_chat_message') {
        sentTexts.push(args.text);
        return { ok: true };
      }
      if (cmd === 'sync_mascot_bubble_direction') return true;
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
      return {};
    });

    window.__MOCK_STT_RECORDER__ = {};
    try {
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);

      quickBtn.click();

      // 1) PTT モード: click では開始せず、pointerdown で開始 -> window pointerup で停止・入力欄反映
      micBtn.click();
      await vi.advanceTimersByTimeAsync(20);
      expect(micBtn.classList.contains('is-recording')).toBe(false);

      const pd = Object.assign(new MouseEvent('pointerdown', { bubbles: true, cancelable: true, button: 0 }), {
        pointerType: 'mouse',
      });
      micBtn.dispatchEvent(pd);
      await vi.advanceTimersByTimeAsync(20);
      expect(micBtn.classList.contains('is-recording')).toBe(true);
      expect(sttStatus.textContent).toContain('離すと停止');

      window.dispatchEvent(new MouseEvent('pointerup', { bubbles: true }));
      await vi.advanceTimersByTimeAsync(50);
      expect(micBtn.classList.contains('is-recording')).toBe(false);
      expect(inputField.value).toBe('PTT音声テスト');
      expect(sentTexts).toEqual([]);

      // 2) 無音検知 ON + auto_send OFF -> 自動停止して入力欄へ反映（上書き追記確認のため一度クリア）
      inputField.value = '';
      sttConfig = { ...sttConfig, recording_mode: 'toggle', silence_auto_stop: true, auto_send: false };
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);

      micBtn.click();
      await vi.advanceTimersByTimeAsync(20);
      expect(window.__LAST_STT_RECORDER_HOOK__.silenceAutoStop).toBe(true);
      window.__LAST_STT_RECORDER_HOOK__.triggerAutoStop();
      await vi.advanceTimersByTimeAsync(50);
      expect(inputField.value).toBe('PTT音声テスト');
      expect(sentTexts).toEqual([]);

      // 3) 無音検知 ON + auto_send ON -> 自動停止後にそのまま自動送信
      inputField.value = '';
      sttConfig = { ...sttConfig, auto_send: true };
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);

      micBtn.click();
      await vi.advanceTimersByTimeAsync(20);
      window.__LAST_STT_RECORDER_HOOK__.triggerAutoStop();
      await vi.advanceTimersByTimeAsync(50);
      expect(sentTexts).toEqual(['PTT音声テスト']);

      // 4) 無音検知 ON でブリッジ未接続エラー時は安全にエラー表示し、通常の手入力送信を阻害しない
      await vi.advanceTimersByTimeAsync(900);
      shouldFailStt = true;
      quickBtn.click();
      micBtn.click();
      await vi.advanceTimersByTimeAsync(20);
      window.__LAST_STT_RECORDER_HOOK__.triggerAutoStop();
      await vi.advanceTimersByTimeAsync(50);
      expect(sttStatus.classList.contains('is-error')).toBe(true);

      inputField.value = 'エラー後の通常送信';
      inputField.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      await vi.advanceTimersByTimeAsync(50);
      expect(sentTexts).toEqual(['PTT音声テスト', 'エラー後の通常送信']);
    } finally {
      delete window.__MOCK_STT_RECORDER__;
      delete window.__LAST_STT_RECORDER_HOOK__;
    }
  });

  it('Issue #84: PTT モード時のキーボードショートカット（既定 ControlRight・カスタム F8・バー非表示/IME/Escキャンセル）が正しく動作すること', async () => {
    const micBtn = document.getElementById('btn-mascot-input-mic');
    const quickBtn = document.getElementById('btn-mascot-quick-input');
    const inputField = document.getElementById('mascot-input-field');
    const inputBar = document.getElementById('mascot-input-bar');
    const sttStatus = document.getElementById('mascot-stt-status');

    let sttConfig = {
      enabled: true,
      endpoint_url: 'http://127.0.0.1:8081',
      timeout_sec: 30,
      auto_send: false,
      recording_mode: 'ptt',
      silence_auto_stop: false,
      ptt_key: 'ControlRight',
    };

    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_plugin_configs') {
        return {
          setting: {
            sound_enabled: false,
            bubble_display_duration_sec: 30,
            stt: { ...sttConfig },
          },
          quotes: {},
        };
      }
      if (cmd === 'transcribe_stt_audio') {
        return { text: 'キーボードPTT入力', language: 'ja', duration_sec: 1.1 };
      }
      if (cmd === 'sync_mascot_bubble_direction') return true;
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
      return {};
    });

    window.__MOCK_STT_RECORDER__ = {};
    try {
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);

      // 1) クイック入力バーが閉じているときは ControlRight でも録音開始しない
      expect(inputBar.classList.contains('hidden')).toBe(true);
      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'ControlRight', bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(micBtn.classList.contains('is-recording')).toBe(false);

      // 2) クイック入力バー展開中は ControlRight 長押しで録音開始、repeat 無視、keyup で停止・入力欄反映
      quickBtn.click();
      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'ControlRight', isComposing: true, bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(micBtn.classList.contains('is-recording')).toBe(false);

      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'ControlRight', bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(micBtn.classList.contains('is-recording')).toBe(true);
      expect(sttStatus.textContent).toContain('離すと停止');

      window.dispatchEvent(new KeyboardEvent('keyup', { code: 'ControlRight', bubbles: true }));
      await vi.advanceTimersByTimeAsync(50);
      expect(micBtn.classList.contains('is-recording')).toBe(false);
      expect(inputField.value).toBe('キーボードPTT入力');

      // 3) カスタムキー F8 に変更 → F8 で開始、Escape でキャンセルできること
      inputField.value = '';
      sttConfig = { ...sttConfig, ptt_key: 'F8' };
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);

      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'F8', bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(micBtn.classList.contains('is-recording')).toBe(true);

      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(micBtn.classList.contains('is-recording')).toBe(false);
      expect(inputField.value).toBe('');
    } finally {
      delete window.__MOCK_STT_RECORDER__;
      delete window.__LAST_STT_RECORDER_HOOK__;
    }
  });

  it('吹き出し表示中のキー入力でクイック入力バーが開き最初の文字が入る（Escape・修飾キー・非表示時・PTT維持を検証）', async () => {
    const bubble = document.getElementById('mascot-bubble');
    const inputBar = document.getElementById('mascot-input-bar');
    const inputField = document.getElementById('mascot-input-field');
    const micBtn = document.getElementById('btn-mascot-input-mic');

    let sttConfig = {
      enabled: true,
      endpoint_url: 'http://127.0.0.1:8081',
      timeout_sec: 30,
      auto_send: false,
      recording_mode: 'ptt',
      silence_auto_stop: false,
      ptt_key: 'ControlRight',
    };
    let currentMessages = [{ role: 'assistant', text: '初期メッセージ' }];

    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === 'get_plugin_configs') {
        return {
          setting: {
            sound_enabled: false,
            bubble_display_duration_sec: 30,
            stt: { ...sttConfig },
          },
          quotes: {},
        };
      }
      if (cmd === 'get_chat_messages') return currentMessages;
      if (cmd === 'get_session_status') return { exists: true, visible: false, url: 'https://muse.ai/?__pwa=1' };
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: 'リンク済み' };
      if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
      if (cmd === 'sync_mascot_bubble_direction') return true;
      if (cmd === 'transcribe_stt_audio') {
        return { text: '吹き出しからPTT', language: 'ja', duration_sec: 1.0 };
      }
      return {};
    });

    window.__MOCK_STT_RECORDER__ = {};
    try {
      await eventListeners['settings-updated']();
      // 初回ベースライン同期を完了させる
      await vi.advanceTimersByTimeAsync(2000);

      // 1) 新着メッセージで吹き出し表示
      currentMessages = [...currentMessages, { role: 'assistant', text: '吹き出し返信1' }];
      await vi.advanceTimersByTimeAsync(5000);
      expect(bubble.classList.contains('hidden')).toBe(false);
      expect(inputBar.classList.contains('hidden')).toBe(true);

      // 2) Escape は吹き出しを閉じる動作を優先し、入力バーは開かない
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(bubble.classList.contains('hidden')).toBe(true);
      expect(inputBar.classList.contains('hidden')).toBe(true);

      // 3) 吹き出し非表示中は文字キーを押しても入力バーは開かない
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'x', code: 'KeyX', bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(inputBar.classList.contains('hidden')).toBe(true);

      // 4) 再度吹き出し表示 → 単独修飾キー・Ctrl複合キーでは開かない
      currentMessages = [...currentMessages, { role: 'assistant', text: '吹き出し返信2' }];
      await vi.advanceTimersByTimeAsync(5000);
      expect(bubble.classList.contains('hidden')).toBe(false);

      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift', code: 'ShiftLeft', shiftKey: true, bubbles: true }));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Control', code: 'ControlLeft', ctrlKey: true, bubbles: true }));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', code: 'KeyC', ctrlKey: true, bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(bubble.classList.contains('hidden')).toBe(false);
      expect(inputBar.classList.contains('hidden')).toBe(true);

      // 5) 文字キー 'a' を押すと吹き出しを閉じて入力バーが開き、最初の文字 'a' が入る
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', code: 'KeyA', bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(bubble.classList.contains('hidden')).toBe(true);
      expect(inputBar.classList.contains('hidden')).toBe(false);
      expect(inputField.value).toBe('a');
      expect(document.activeElement).toBe(inputField);

      // 6) 入力バーを閉じ、再度吹き出し表示中に PTT キー (ControlRight) を押すとバーが開いて音声録音開始
      inputField.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true }));
      expect(inputBar.classList.contains('hidden')).toBe(true);

      currentMessages = [...currentMessages, { role: 'assistant', text: '吹き出し返信3' }];
      await vi.advanceTimersByTimeAsync(5000);
      expect(bubble.classList.contains('hidden')).toBe(false);

      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Control', code: 'ControlRight', ctrlKey: true, bubbles: true }));
      await vi.advanceTimersByTimeAsync(20);
      expect(bubble.classList.contains('hidden')).toBe(true);
      expect(inputBar.classList.contains('hidden')).toBe(false);
      expect(micBtn.classList.contains('is-recording')).toBe(true);

      window.dispatchEvent(new KeyboardEvent('keyup', { key: 'Control', code: 'ControlRight', bubbles: true }));
      await vi.advanceTimersByTimeAsync(50);
      expect(micBtn.classList.contains('is-recording')).toBe(false);
      expect(inputField.value).toBe('吹き出しからPTT');
    } finally {
      delete window.__MOCK_STT_RECORDER__;
      delete window.__LAST_STT_RECORDER_HOOK__;
    }
  });

  it('Issue #84: マイクボタンの長押し・右クリックで録音方式（トグル ⇔ PTT）が切り替わり、設定保存と既存録音操作が競合しないこと', async () => {
    const quickBtn = document.getElementById('btn-mascot-quick-input');
    const micBtn = document.getElementById('btn-mascot-input-mic');
    const micBadge = document.getElementById('mascot-mic-mode-badge');
    const sttStatus = document.getElementById('mascot-stt-status');

    let persistedSetting = {
      sound_enabled: false,
      bubble_display_duration_sec: 30,
      stt: {
        enabled: true,
        endpoint_url: 'http://127.0.0.1:8081',
        timeout_sec: 30,
        auto_send: false,
        recording_mode: 'toggle',
        silence_auto_stop: false,
        ptt_key: 'ControlRight',
      },
    };
    const savedCalls = [];

    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_plugin_configs') {
        return {
          setting: JSON.parse(JSON.stringify(persistedSetting)),
          quotes: { touch_reactions: ['はーい'] },
        };
      }
      if (cmd === 'save_plugin_configs') {
        savedCalls.push(JSON.parse(JSON.stringify(args)));
        persistedSetting = JSON.parse(JSON.stringify(args.setting));
        return true;
      }
      if (cmd === 'transcribe_stt_audio') {
        return { text: '競合チェック音声', language: 'ja', duration_sec: 1.0 };
      }
      if (cmd === 'sync_mascot_bubble_direction') return true;
      if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: '初期メッセージ' }];
      if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
      return {};
    });

    window.__MOCK_STT_RECORDER__ = {};
    try {
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);
      quickBtn.click();

      // 1) 初期状態はトグル表示
      expect(micBadge.textContent).toBe('トグル');
      expect(micBtn.classList.contains('is-mode-ptt')).toBe(false);
      expect(micBtn.dataset.recordingMode).toBe('toggle');

      // 2) トグル時の短いクリック（600ms未満）ではモード切替せず従来通り録音開始・停止すること
      const shortDown = new Event('pointerdown', { bubbles: true, cancelable: true });
      Object.defineProperty(shortDown, 'button', { value: 0 });
      micBtn.dispatchEvent(shortDown);
      await vi.advanceTimersByTimeAsync(150);
      window.dispatchEvent(new Event('pointerup', { bubbles: true }));
      micBtn.click();
      await vi.advanceTimersByTimeAsync(30);
      expect(micBtn.classList.contains('is-recording')).toBe(true);
      expect(savedCalls.length).toBe(0);

      // 停止して認識完了させる
      micBtn.click();
      await vi.advanceTimersByTimeAsync(50);
      expect(micBtn.classList.contains('is-recording')).toBe(false);

      // 3) トグル時に 600ms 以上長押しすると PTT へ切り替わり、直後の click でも誤録音しないこと
      const longDown = new Event('pointerdown', { bubbles: true, cancelable: true });
      Object.defineProperty(longDown, 'button', { value: 0 });
      micBtn.dispatchEvent(longDown);
      await vi.advanceTimersByTimeAsync(650);
      window.dispatchEvent(new Event('pointerup', { bubbles: true }));
      micBtn.click();
      await vi.advanceTimersByTimeAsync(30);

      expect(micBadge.textContent).toBe('PTT');
      expect(micBtn.classList.contains('is-mode-ptt')).toBe(true);
      expect(micBtn.classList.contains('is-recording')).toBe(false);
      expect(persistedSetting.stt.recording_mode).toBe('ptt');
      expect(savedCalls.length).toBe(1);
      expect(savedCalls[0].quotes).toEqual({ touch_reactions: ['はーい'] });
      expect(sttStatus.textContent).toContain('PTT');

      // 4) PTT モード時は 600ms 以上の長押しでも録音動作が維持され、モードはトグルへ勝手に戻らないこと
      const pttHold = new Event('pointerdown', { bubbles: true, cancelable: true });
      Object.defineProperty(pttHold, 'button', { value: 0 });
      micBtn.dispatchEvent(pttHold);
      await vi.advanceTimersByTimeAsync(750);
      expect(micBtn.classList.contains('is-recording')).toBe(true);
      expect(micBadge.textContent).toBe('PTT');
      window.dispatchEvent(new Event('pointerup', { bubbles: true }));
      await vi.advanceTimersByTimeAsync(50);
      expect(micBtn.classList.contains('is-recording')).toBe(false);
      expect(savedCalls.length).toBe(1);

      // 5) PTT モードで右クリック（contextmenu）するとトグルへ戻り、save_plugin_configs が呼ばれること
      micBtn.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }));
      await vi.advanceTimersByTimeAsync(30);
      expect(micBadge.textContent).toBe('トグル');
      expect(micBtn.classList.contains('is-mode-ptt')).toBe(false);
      expect(persistedSetting.stt.recording_mode).toBe('toggle');
      expect(savedCalls.length).toBe(2);
      expect(sttStatus.textContent).toContain('トグル');
    } finally {
      delete window.__MOCK_STT_RECORDER__;
      delete window.__LAST_STT_RECORDER_HOOK__;
    }
  });

  it('Stage 2 (Issue #95): TTS 204 スキップ時に発話中・リップシンクを出さず、voice="none" と 503 fallback_play / バージインが正しく動作すること', async () => {
    const ttsStatusEl = document.getElementById('mascot-tts-status');
    const avatarContainer = document.getElementById('avatar-container');
    const triggerAvatarTouch = () => {
      avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
    };
    const ttsCalls = [];
    const releasedLeases = [];
    let synthResponse = ''; // まずは HTTP 204 スキップ
    let turnResponse = { status: 'fallback_play', lease_id: null, preempted: false, fallback_play: true };
    let renewResponse = { ok: true, preempted: false };
    const playedAudios = [];

    const origAudio = global.Audio;
    global.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.paused = false;
        this._listeners = {};
        playedAudios.push(this);
      }
      addEventListener(ev, fn) {
        this._listeners[ev] = fn;
      }
      play() {
        return Promise.resolve();
      }
      pause() {
        this.paused = true;
      }
      triggerEnd() {
        if (this._listeners.ended) this._listeners.ended();
      }
    };

    try {
      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              idle_threshold_sec: 180,
              tts: {
                enabled: true,
                endpoint_url: 'http://127.0.0.1:8080/tts',
                volume: 80,
                timeout_sec: 30,
                voice: 'none',
                caption: 'none',
                speaker: 3,
                coordination_enabled: true,
              },
            },
            quotes: { touch_reactions: ['テスト独り言です'] },
          };
        }
        if (cmd === 'synthesize_tts_audio') {
          ttsCalls.push(args);
          return synthResponse;
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return turnResponse;
        }
        if (cmd === 'renew_tts_playback_turn') {
          return renewResponse;
        }
        if (cmd === 'release_tts_playback_turn') {
          releasedLeases.push(args.leaseId);
          return true;
        }
        if (cmd === 'sync_mascot_bubble_direction') return true;
        if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
        return {};
      });

      await vi.advanceTimersByTimeAsync(2000);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 1) HTTP 204 スキップ時: voice/caption="none" がそのまま渡り、再生・リップシンクは開始しない
      document.body.classList.add('mode-mascot');
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);

      expect(ttsCalls.length).toBe(1);
      expect(ttsCalls[0].voice).toBe('none');
      expect(ttsCalls[0].caption).toBe('none');
      expect(ttsCalls[0].speaker).toBe(3);
      expect(ttsCalls[0].priority).toBe('monologue');
      expect(playedAudios.length).toBe(0);
      expect(ttsStatusEl.dataset.ttsState).toBe('idle');

      // 2) 503 + fallback_play: true 時はリースなしでもそのまま再生される
      synthResponse = 'data:audio/mpeg;base64,SUQz';
      turnResponse = { status: 'fallback_play', lease_id: null, preempted: false, fallback_play: true };
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(playedAudios.length).toBe(1);
      expect(ttsStatusEl.dataset.ttsState).toBe('playing');
      playedAudios[0].triggerEnd();
      await vi.advanceTimersByTimeAsync(20);

      // 3) リース取得後に 5 秒ハートビートで preempted: true を受けたら即座に停止＋リース解放される
      turnResponse = { status: 'acquired', lease_id: 'lease-mono-1', preempted: false, fallback_play: false };
      renewResponse = { ok: true, preempted: true };
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(playedAudios.length).toBe(2);
      expect(playedAudios[1].paused).toBe(false);

      await vi.advanceTimersByTimeAsync(5100);
      expect(playedAudios[1].paused).toBe(true);
      expect(releasedLeases).toContain('lease-mono-1');
    } finally {
      global.Audio = origAudio;
    }
  });

  it('Stage 2 (Issue #95): 他マスコット録音中ロック時は固定通知文言を表示し、チャレンジ停止イベントで赤枠・停止状態になること', async () => {
    const micBtn = document.getElementById('btn-mascot-input-mic');
    const quickBtn = document.getElementById('btn-mascot-quick-input');
    const sttStatus = document.getElementById('mascot-stt-status');
    const avatarContainer = document.getElementById('avatar-container');
    const limitBadge = document.getElementById('avatar-limit-badge');

    let micStarted = false;
    window.__MOCK_STT_RECORDER__ = {
      start: async () => { micStarted = true; },
      stop: async () => ({ wavBase64: '' }),
      cancel: () => {},
    };

    try {
      invokeMock.mockImplementation(async (cmd) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              stt: { enabled: true, endpoint_url: 'http://127.0.0.1:8081', recording_mode: 'toggle' },
            },
            quotes: {},
          };
        }
        if (cmd === 'acquire_stt_recording_lock') {
          throw new Error('もう片方のマスコットが音声入力中です（終了後にもう一度お試しください）');
        }
        return {};
      });

      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(20);

      quickBtn.click();
      micBtn.click();
      await vi.advanceTimersByTimeAsync(30);

      expect(micStarted).toBe(false);
      expect(sttStatus.classList.contains('is-error')).toBe(true);
      expect(sttStatus.textContent).toContain('もう片方のマスコットが音声入力中です');

      // チャレンジ停止イベント受信で赤枠＋「要確認」表示に切り替わること
      document.body.classList.add('mode-mascot');
      eventListeners['challenge-state-changed']({
        payload: {
          blocked: true,
          kind: 'captcha',
          reason: 'reCAPTCHA ウィジェットを検知しました',
          url: 'https://muse.ai/challenge',
          matched_selector: 'iframe[src*="recaptcha"]',
        },
      });
      expect(avatarContainer.classList.contains('limit-danger')).toBe(true);
      expect(limitBadge.textContent).toBe('要確認');
      expect(limitBadge.classList.contains('limit-danger')).toBe(true);
    } finally {
      delete window.__MOCK_STT_RECORDER__;
    }
  });

  it('Stage 2 (Issue #95): 脱出ハッチトグル OFF 時は TTS 再生ターン取得・独り言共有クールダウンを呼ばず単独動作すること', async () => {
    const avatarContainer = document.getElementById('avatar-container');
    const triggerAvatarTouch = () => {
      avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
    };

    const calledCmds = [];
    const playedAudios = [];
    const origAudio = global.Audio;
    global.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.paused = false;
        this._listeners = {};
        playedAudios.push(this);
      }
      addEventListener(ev, fn) {
        this._listeners[ev] = fn;
      }
      play() {
        return Promise.resolve();
      }
      pause() {
        this.paused = true;
      }
    };

    try {
      invokeMock.mockImplementation(async (cmd, args) => {
        calledCmds.push({ cmd, args });
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              idle_threshold_sec: 1,
              action_interval_sec: 1,
              monologue_cooldown_enabled: false,
              tts: {
                enabled: true,
                endpoint_url: 'http://127.0.0.1:8080/tts',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: false,
              },
            },
            quotes: {
              touch_reactions: ['単独モードで喋るよ'],
              default_idle_quotes: ['単独独り言テスト'],
            },
          };
        }
        if (cmd === 'synthesize_tts_audio') {
          return 'data:audio/mpeg;base64,SUQz';
        }
        if (cmd === 'sync_mascot_bubble_direction') return true;
        if (cmd === 'get_usage_limit') return { plan_name: '無料プラン', used_percent: 25, remaining_percent: 75, reset_text: '' };
        return {};
      });

      await vi.advanceTimersByTimeAsync(2000);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      document.body.classList.add('mode-mascot');
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);

      // TTS 協調 OFF → acquire_tts_playback_turn を呼ばずに即再生
      expect(playedAudios.length).toBe(1);
      expect(calledCmds.some((c) => c.cmd === 'acquire_tts_playback_turn')).toBe(false);
      const synthCall = calledCmds.find((c) => c.cmd === 'synthesize_tts_audio');
      expect(synthCall.args.coordinationEnabled).toBe(false);

      // 独り言クールダウン OFF → try_claim_monologue_bubble_turn を呼ばない
      expect(calledCmds.some((c) => c.cmd === 'try_claim_monologue_bubble_turn')).toBe(false);
    } finally {
      global.Audio = origAudio;
    }
  });

  it('Stage 3 (Issue #97): Gemini capability 時はモデル名3状態枠表示・ライブつぶやき完全無効・リモート動画非取得・client_id="gemini" クロスプロバイダ調停が動作すること', async () => {
    const avatarContainer = document.getElementById('avatar-container');
    const limitBadge = document.getElementById('avatar-limit-badge');
    const avatarNameText = document.getElementById('avatar-name-text');
    const calledCmds = [];
    const ttsCalls = [];
    const releasedLeases = [];
    const playedAudios = [];

    const origAudio = global.Audio;
    global.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.paused = false;
        this._listeners = {};
        playedAudios.push(this);
      }
      addEventListener(ev, fn) {
        this._listeners[ev] = fn;
      }
      play() {
        return Promise.resolve();
      }
      pause() {
        this.paused = true;
      }
    };

    const triggerAvatarTouch = () => {
      avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
    };

    try {
      let currentModelState = { state: 'idle', statusText: '待機中', session_state: 'ready', model_name: 'Pro' };

      invokeMock.mockImplementation(async (cmd, args) => {
        calledCmds.push({ cmd, args });
        if (cmd === 'get_provider_info') {
          return {
            id: 'gemini',
            key: 'gemini',
            display_name: 'Gemini',
            default_avatar_name: 'Gemini',
            default_mcp_port: 18766,
            capabilities: {
              supports_usage_limit: false,
              supports_model_name_badge: true,
              syncs_avatar_name_from_session: false,
              supports_remote_avatar_video: false,
              supports_custom_session_url: true,
              supports_live_quotes: false,
            },
          };
        }
        if (cmd === 'get_avatar_state') {
          return currentModelState;
        }
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              idle_threshold_sec: 1,
              action_interval_sec: 1,
              live_quotes: { enabled: true, target_mode: 'main', min_interval_min: 1, daily_limit: 6 },
              tts: {
                enabled: true,
                endpoint_url: 'http://127.0.0.1:8080/tts',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
              },
            },
            quotes: { touch_reactions: ['Gemini の独り言だよ'] },
          };
        }
        if (cmd === 'synthesize_tts_audio') {
          ttsCalls.push(args);
          return 'data:audio/mpeg;base64,SUQz';
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return { status: 'acquired', lease_id: 'lease-gemini-mono-1', preempted: false, fallback_play: false };
        }
        if (cmd === 'renew_tts_playback_turn') {
          // 他プロバイダ (Muse) の reply 割り込みによるバージインを模擬
          return { ok: true, preempted: true };
        }
        if (cmd === 'release_tts_playback_turn') {
          releasedLeases.push(args.leaseId);
          return true;
        }
        if (cmd === 'sync_mascot_bubble_direction') return true;
        return {};
      });

      // window の DOMContentLoaded を再発火して Gemini プロバイダ情報で初期化し直す
      calledCmds.length = 0;
      window.dispatchEvent(new Event('DOMContentLoaded'));
      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(100);

      // 1) Issue #98: モデル名バッジ & 平常時は灰色枠 (limit-neutral: 状態表示なしの明示)
      expect(limitBadge.textContent).toBe('Pro');
      expect(avatarContainer.classList.contains('limit-neutral')).toBe(true);
      expect(avatarContainer.classList.contains('limit-safe')).toBe(false);

      // 1.5) 生成中は黄枠 (limit-warn)
      currentModelState = { state: 'working', statusText: '回答を生成中...', session_state: 'generating', model_name: 'Pro' };
      await vi.advanceTimersByTimeAsync(3100);
      expect(avatarContainer.classList.contains('limit-warn')).toBe(true);
      expect(avatarContainer.classList.contains('limit-neutral')).toBe(false);

      // 2) 未ログイン時は「要ログイン」＋赤枠 (limit-danger)
      currentModelState = { state: 'idle', statusText: '未ログイン', session_state: 'logged_out', model_name: null };
      await vi.advanceTimersByTimeAsync(3100);
      expect(limitBadge.textContent).toBe('要ログイン');
      expect(avatarContainer.classList.contains('limit-danger')).toBe(true);

      // 2.5) Issue #98: manual_login 由来チャレンジでは要確認警告を重ねず「要ログイン」を維持し、
      //      automation 由来チャレンジのみ赤枠＋「要確認」＋警告吹き出しを最優先表示する
      document.body.classList.add('mode-mascot');
      const mascotBubble = document.getElementById('mascot-bubble');
      mascotBubble.classList.add('hidden');
      eventListeners['challenge-state-changed']({
        payload: { blocked: true, origin: 'manual_login', kind: 'mfa', reason: '2段階認証' },
      });
      expect(limitBadge.textContent).toBe('要ログイン');
      expect(mascotBubble.classList.contains('hidden')).toBe(true);

      eventListeners['challenge-state-changed']({
        payload: { blocked: true, origin: 'automation', kind: 'captcha', reason: 'CAPTCHA検知' },
      });
      expect(limitBadge.textContent).toBe('要確認');
      expect(avatarContainer.classList.contains('limit-danger')).toBe(true);
      expect(mascotBubble.classList.contains('hidden')).toBe(false);
      // automation 停止中に通常状態同期が来ても赤枠・要確認を上書きしない
      currentModelState = { state: 'idle', statusText: '待機中', session_state: 'ready', model_name: 'Pro' };
      await vi.advanceTimersByTimeAsync(3100);
      expect(limitBadge.textContent).toBe('要確認');
      expect(avatarContainer.classList.contains('limit-danger')).toBe(true);
      // 解除後は平常時（灰色枠）へ戻る
      eventListeners['challenge-state-changed']({
        payload: { blocked: false, origin: '', kind: 'none', reason: '' },
      });
      await vi.advanceTimersByTimeAsync(3100);
      expect(limitBadge.textContent).toBe('Pro');
      expect(avatarContainer.classList.contains('limit-neutral')).toBe(true);

      // 2.8) Issue #102: Gemini 時の便利メッセージ（おまかせショートカット）＆UI文言に Muse 専用文言が混入しないこと
      const shortcutChips = Array.from(document.querySelectorAll('#mascot-shortcut-chips .mascot-shortcut-chip'));
      expect(shortcutChips.length).toBe(4);
      const chipLabels = shortcutChips.map((el) => el.textContent);
      expect(chipLabels).toEqual([
        'ここまでの前提を整理して',
        '会話を仕切り直して',
        '便利な使い方を教えて',
        'この会話をまとめて',
      ]);
      for (const chip of shortcutChips) {
        expect(chip.title).not.toContain('Muse');
        expect(chip.title).not.toContain('MEMORY.md');
      }
      // 「便利な使い方を教えて」押下で Gemini 向けプロンプトと手動送信注記が入ること
      const inputField = document.getElementById('mascot-input-field');
      const shortcutNote = document.getElementById('mascot-shortcut-note');
      shortcutChips[2].click();
      expect(inputField.value).toContain('Gemini の便利な使い方');
      expect(inputField.value).not.toContain('Muse');
      expect(shortcutNote.textContent).not.toContain('1ターン消費');
      expect(inputField.placeholder).toContain('Gemini');
      expect(inputField.placeholder).not.toContain('Muse');
      expect(document.getElementById('chat-input').placeholder).toContain('Gemini');
      expect(document.querySelector('.mascot-bubble-title').textContent).toBe('Gemini');

      // 3) supports_live_quotes = false なので設定が enabled: true でも send_live_quotes_wake は一切呼ばれない
      expect(calledCmds.some((c) => c.cmd === 'send_live_quotes_wake')).toBe(false);
      // 4) supports_remote_avatar_video = false なので get_avatar_data_url は呼ばれない
      expect(calledCmds.some((c) => c.cmd === 'get_avatar_data_url')).toBe(false);

      // 5) 手動アバター名変更イベントと縮退運転通知イベントが反映されること
      eventListeners['avatar-name-changed']({ payload: 'ジェミニちゃん' });
      expect(avatarNameText.textContent).toBe('ジェミニちゃん');

      eventListeners['startup-warning']({ payload: { kind: 'mcp_bind', message: 'ポート 18766 競合テスト' } });
      expect(document.getElementById('mascot-bubble').classList.contains('hidden')).toBe(false);

      // 6) client_id="gemini" で TTS 送信され、他プロバイダ reply バージインで即停止＋リース解放されること
      ttsCalls.length = 0;
      playedAudios.length = 0;
      triggerAvatarTouch();
      await vi.advanceTimersByTimeAsync(350);
      expect(ttsCalls.length).toBeGreaterThanOrEqual(1);
      expect(ttsCalls[ttsCalls.length - 1].clientId).toBe('gemini');
      expect(ttsCalls[ttsCalls.length - 1].priority).toBe('monologue');
      expect(playedAudios.length).toBeGreaterThanOrEqual(1);
      const latestAudio = playedAudios[playedAudios.length - 1];
      expect(latestAudio.paused).toBe(false);

      await vi.advanceTimersByTimeAsync(5100);
      expect(latestAudio.paused).toBe(true);
      expect(releasedLeases).toContain('lease-gemini-mono-1');
    } finally {
      global.Audio = origAudio;
    }
  });
});

describe('Issue #106: 新規チャット1発目返信の吹き出し表示＆Muse起動時過去ログ非誤爆', () => {
  let registeredDomListeners = [];
  let origWindowAddEventListener;

  function bootFreshMascot(getMessagesImpl) {
    vi.useFakeTimers();
    registeredDomListeners = [];
    origWindowAddEventListener = window.addEventListener.bind(window);
    window.addEventListener = (type, fn, opts) => {
      registeredDomListeners.push({ type, fn, opts });
      return origWindowAddEventListener(type, fn, opts);
    };

    const invokeMock = vi.fn(async (cmd) => {
      if (cmd === 'get_provider_info') {
        return {
          id: 'gemini',
          key: 'gemini',
          display_name: 'Gemini',
          default_avatar_name: 'ハッピー',
          capabilities: {
            supports_usage_limit: false,
            supports_model_name_badge: true,
            syncs_avatar_name_from_session: false,
            supports_remote_avatar_video: false,
            supports_custom_session_url: true,
            supports_live_quotes: false,
          },
        };
      }
      if (cmd === 'get_gadget_config') {
        return { size_mode: 'mascot', mascot_scale: 'standard', message_limit: 5, avatar_name: 'ハッピー' };
      }
      if (cmd === 'get_session_status') return { exists: true, visible: false };
      if (cmd === 'get_plugin_configs') {
        return { setting: { sound_enabled: false, stt: { enabled: false }, tts: { enabled: false } }, quotes: {} };
      }
      if (cmd === 'get_avatar_video_pack') return { idle: '', plugins: [] };
      if (cmd === 'get_lipsync_pack') return { ready_mode: 'incomplete' };
      if (cmd === 'get_chat_messages') return getMessagesImpl();
      if (cmd === 'get_avatar_state') return { state: 'idle', statusText: '待機中', session_state: 'ready', model_name: 'Pro' };
      if (cmd === 'get_usage_limit') return { plan_name: 'Pro', model_name: 'Pro', session_state: 'ready', used_percent: null, remaining_percent: null, reset_text: '' };
      if (cmd === 'check_bridge_health') return { r1_avatar: { ok: false }, r2_messages: { ok: true }, r3_input: { ok: true }, r5_limit: { ok: true } };
      if (cmd === 'send_chat_message') return { success: true };
      if (cmd === 'sync_mascot_bubble_direction') return true;
      return {};
    });

    window.__TAURI__ = {
      core: { invoke: invokeMock },
      event: { listen: vi.fn(() => Promise.resolve(() => {})) },
    };
    window.HTMLMediaElement.prototype.play = vi.fn(() => Promise.resolve());
    window.URL.createObjectURL = vi.fn(() => 'blob:mock-video-url');
    window.focus = vi.fn();

    const bodyMatch = indexHtml.match(/<body[^>]*>([\s\S]*?)<\/body>/i);
    document.body.className = 'mode-mascot';
    document.body.innerHTML = bodyMatch ? bodyMatch[1].replace(/<script[\s\S]*?<\/script>/gi, '') : '';

    new Function(sttAudioJs)();
    new Function(mainJs)();
    window.dispatchEvent(new Event('DOMContentLoaded'));
    return { invokeMock };
  }

  afterEach(() => {
    for (const { type, fn, opts } of registeredDomListeners) {
      window.removeEventListener(type, fn, opts);
    }
    if (origWindowAddEventListener) {
      window.addEventListener = origWindowAddEventListener;
    }
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it('シグナル1: 新規チャット（履歴0件）からクイック入力送信後、1発目の返信が吹き出しに表示され未読バッジも増えること', async () => {
    let messages = [];
    bootFreshMascot(() => messages);

    // 起動直後（まだ初回ポーリング完了前）でも送信で履歴ゼロ確定
    await vi.advanceTimersByTimeAsync(100);
    const inputField = document.getElementById('mascot-input-field');
    const bubble = document.getElementById('mascot-bubble');
    const unread = document.getElementById('unread-badge');

    inputField.value = 'ここまでの前提を整理して';
    inputField.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.advanceTimersByTimeAsync(200);

    // Gemini から1発目の返信が到着
    messages = [
      { role: 'user', text: 'ここまでの前提を整理して' },
      { role: 'assistant', text: 'この会話はまだ始まったばかりです。' },
    ];
    await vi.advanceTimersByTimeAsync(1000);
    expect(bubble.classList.contains('hidden')).toBe(false);

    // 確定待機 (2.0s) で未読バッジも加算されること
    await vi.advanceTimersByTimeAsync(2200);
    expect(unread.textContent).toBe('1');
  });

  it('シグナル2: MCP/直接送信で user のみ観測された後、1発目の assistant 返信が吹き出しに表示されること', async () => {
    let messages = [];
    bootFreshMascot(() => messages);

    // 初回 syncAllSequential -> loadChatMessages は 1800ms 後に実行される
    messages = [{ role: 'user', text: 'MCPからの最初の質問' }];
    await vi.advanceTimersByTimeAsync(2000);

    const bubble = document.getElementById('mascot-bubble');
    expect(bubble.classList.contains('hidden')).toBe(true);

    // 次の 3s ポーリングで1発目の返信が到着
    messages = [
      { role: 'user', text: 'MCPからの最初の質問' },
      { role: 'assistant', text: 'MCP 1発目の返信です！' },
    ];
    await vi.advanceTimersByTimeAsync(3100);
    expect(bubble.classList.contains('hidden')).toBe(false);
  });

  it('高速返信レース対策: 空チャット連続2回観測後に user+assistant が同時到着しても1発目の吹き出しが表示されること', async () => {
    let messages = [];
    bootFreshMascot(() => messages);

    // 1回目 (1500ms) + 2回目 (3000ms) の2回連続で空配列 [] を観測 -> 履歴ゼロ確定
    await vi.advanceTimersByTimeAsync(4600);
    const bubble = document.getElementById('mascot-bubble');
    expect(bubble.classList.contains('hidden')).toBe(true);

    // ポーリング間隔内に user + assistant が同時に揃う高速返信
    messages = [
      { role: 'user', text: '高速質問' },
      { role: 'assistant', text: '即答しました！' },
    ];
    await vi.advanceTimersByTimeAsync(3100);
    expect(bubble.classList.contains('hidden')).toBe(false);
  });

  it('Muse 起動時保護: 起動直後に一瞬だけ空配列 [] が1回返り直後に過去ログが現れても吹き出しが誤爆しないこと', async () => {
    let pollCount = 0;
    bootFreshMascot(() => {
      pollCount += 1;
      if (pollCount === 1) return [];
      return [{ role: 'assistant', text: '昨日までの過去ログです' }];
    });

    // 1回目 (1500ms): [] のみ（まだ1回なので確定しない）
    // 2回目 (3000ms): 過去ログが出現 -> lastSeenAssistantText へ記録のみで吹き出しは出さない
    await vi.advanceTimersByTimeAsync(4600);
    const bubble = document.getElementById('mascot-bubble');
    const unread = document.getElementById('unread-badge');
    expect(pollCount).toBeGreaterThanOrEqual(2);
    expect(bubble.classList.contains('hidden')).toBe(true);
    expect(unread.textContent).toBe('');
  });
});

describe('Issue #94: マスコット状態でのチャット名表示（吹き出しヘッダー＋入力バー上部）', () => {
  let registeredDomListeners = [];
  let origWindowAddEventListener;

  function bootMascotForChatTitle({ initialChatTitle = 'メインチャット' } = {}) {
    vi.useFakeTimers();
    registeredDomListeners = [];
    origWindowAddEventListener = window.addEventListener.bind(window);
    window.addEventListener = (type, fn, opts) => {
      registeredDomListeners.push({ type, fn, opts });
      return origWindowAddEventListener(type, fn, opts);
    };

    const eventListeners = {};
    const state = {
      chatTitle: initialChatTitle,
      messages: [{ role: 'assistant', text: '初期メッセージ' }],
      sessionVisible: false,
    };

    const invokeMock = vi.fn(async (cmd) => {
      if (cmd === 'get_provider_info') {
        return {
          id: 'muse',
          key: 'muse',
          display_name: 'Muse',
          default_avatar_name: 'ラッキー',
          capabilities: {
            supports_usage_limit: true,
            supports_model_name_badge: false,
            syncs_avatar_name_from_session: true,
            supports_remote_avatar_video: true,
            supports_custom_session_url: false,
            supports_live_quotes: true,
          },
        };
      }
      if (cmd === 'get_gadget_config') {
        return { size_mode: 'mascot', mascot_scale: 'standard', message_limit: 5, avatar_name: 'ラッキー' };
      }
      if (cmd === 'get_session_status') {
        return { exists: true, visible: state.sessionVisible, url: 'https://muse.ai/?__pwa=1' };
      }
      if (cmd === 'get_plugin_configs') {
        return {
          setting: { sound_enabled: false, stt: { enabled: false }, tts: { enabled: false } },
          quotes: { touch_reactions: ['はーい！'] },
        };
      }
      if (cmd === 'get_avatar_video_pack') return { idle: '', plugins: [] };
      if (cmd === 'get_lipsync_pack') return { ready_mode: 'incomplete' };
      if (cmd === 'get_chat_messages') return state.messages;
      if (cmd === 'get_avatar_state') {
        return { state: 'idle', statusText: 'リンク済み', chat_title: state.chatTitle };
      }
      if (cmd === 'get_usage_limit') {
        return { plan_name: 'Pro', used_percent: 20, remaining_percent: 80, reset_text: '' };
      }
      if (cmd === 'check_bridge_health') {
        return {
          avatar_name: 'ラッキー',
          avatar_state: 'idle',
          chat_title: state.chatTitle,
          r1_avatar: { ok: true },
          r2_messages: { ok: true },
          r3_input: { ok: true },
          r5_limit: { ok: true },
        };
      }
      if (cmd === 'sync_mascot_bubble_direction') return true;
      return {};
    });

    window.__TAURI__ = {
      core: { invoke: invokeMock },
      event: {
        listen: vi.fn((name, cb) => {
          eventListeners[name] = cb;
          return Promise.resolve(() => {});
        }),
      },
    };
    window.HTMLMediaElement.prototype.play = vi.fn(() => Promise.resolve());
    window.URL.createObjectURL = vi.fn(() => 'blob:mock-video-url');
    window.focus = vi.fn();

    const bodyMatch = indexHtml.match(/<body[^>]*>([\s\S]*?)<\/body>/i);
    document.body.className = 'mode-mascot';
    document.body.innerHTML = bodyMatch ? bodyMatch[1].replace(/<script[\s\S]*?<\/script>/gi, '') : '';

    new Function(sttAudioJs)();
    new Function(mainJs)();
    window.dispatchEvent(new Event('DOMContentLoaded'));
    return { invokeMock, eventListeners, state };
  }

  afterEach(() => {
    for (const { type, fn, opts } of registeredDomListeners) {
      window.removeEventListener(type, fn, opts);
    }
    if (origWindowAddEventListener) {
      window.addEventListener = origWindowAddEventListener;
    }
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it('吹き出しは表示開始時スナップショットを保持し、入力バーはチャット切替にリアルタイム追随すること', async () => {
    const { state } = bootMascotForChatTitle({ initialChatTitle: 'メインチャット' });

    // 初回ベースライン同期
    await vi.advanceTimersByTimeAsync(2200);

    const bubble = document.getElementById('mascot-bubble');
    const bubbleTitle = bubble.querySelector('.mascot-bubble-title');
    const bubbleChatName = document.getElementById('mascot-bubble-chat-name');
    const inputHeader = document.getElementById('mascot-input-chat-header');
    const inputChatName = document.getElementById('mascot-input-chat-name');

    // 1. 新着メッセージ受信 -> 吹き出しヘッダーに「メインチャット」、既存タイトルは「Muse」のまま
    state.messages = [
      { role: 'assistant', text: '初期メッセージ' },
      { role: 'assistant', text: 'メインチャットからの返信です' },
    ];
    await vi.advanceTimersByTimeAsync(3200);
    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubbleTitle.textContent).toBe('Muse');
    expect(bubbleChatName.classList.contains('hidden')).toBe(false);
    expect(bubbleChatName.textContent).toBe('メインチャット');
    expect(bubbleChatName.title).toBe('メインチャット');

    // 2. 吹き出し表示中にチャットがサイドチャットへ切り替わっても、表示中吹き出しのスナップショットは上書きされない
    state.chatTitle = '撮影用 デモ の サイドチャット';
    await vi.advanceTimersByTimeAsync(3200);
    expect(bubbleChatName.textContent).toBe('メインチャット');

    // 3. クイック入力バーを開くと、切り替え後の最新チャット名が表示される
    document.getElementById('btn-mascot-quick-input').click();
    expect(inputHeader.classList.contains('hidden')).toBe(false);
    expect(inputChatName.textContent).toBe('撮影用 デモ の サイドチャット');
    expect(inputChatName.title).toBe('撮影用 デモ の サイドチャット');

    // 4. 入力バーを開いたまま別チャットへ切り替えるとライブ追随する
    state.chatTitle = 'リリース準備スレッド';
    await vi.advanceTimersByTimeAsync(3200);
    expect(inputChatName.textContent).toBe('リリース準備スレッド');

    // 5. chat_title が null（取得不可）になったら非表示にフォールバックする
    state.chatTitle = null;
    await vi.advanceTimersByTimeAsync(3200);
    expect(inputHeader.classList.contains('hidden')).toBe(true);
    expect(inputChatName.textContent).toBe('');
  });

  it('ひとりごと吹き出し・セッション画面表示中はチャット名を非表示にし、セッションから戻ると即時同期すること', async () => {
    const { invokeMock, eventListeners, state } = bootMascotForChatTitle({
      initialChatTitle: '撮影用 デモ の サイドチャット',
    });

    await vi.advanceTimersByTimeAsync(2200);

    const avatarContainer = document.getElementById('avatar-container');
    const bubble = document.getElementById('mascot-bubble');
    const bubbleChatName = document.getElementById('mascot-bubble-chat-name');
    const inputHeader = document.getElementById('mascot-input-chat-header');

    // 1. ひとりごと（quote）ではチャット名を非表示
    avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
    window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
    await vi.advanceTimersByTimeAsync(300);
    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubble.classList.contains('is-quote')).toBe(true);
    expect(bubbleChatName.classList.contains('hidden')).toBe(true);

    // 2. セッション画面表示中 (session-visibility-changed: true) は入力バー上のチャット名も非表示
    document.getElementById('btn-mascot-quick-input').click();
    expect(inputHeader.classList.contains('hidden')).toBe(false);
    state.sessionVisible = true;
    eventListeners['session-visibility-changed']?.({ payload: true });
    expect(inputHeader.classList.contains('hidden')).toBe(true);

    // 3. セッション画面でチャットを切り替えてマスコットモードに戻ると即時同期される
    state.sessionVisible = false;
    state.chatTitle = '切り替え後の新サイドチャット';
    invokeMock.mockClear();
    eventListeners['session-visibility-changed']?.({ payload: false });
    await vi.advanceTimersByTimeAsync(100);

    expect(invokeMock).toHaveBeenCalledWith('get_avatar_state');
    expect(document.getElementById('mascot-input-chat-name').textContent).toBe('切り替え後の新サイドチャット');
  });

  it('Issue #113: MCP delivery-stall-notice 受信とクイック入力送信後の滞留警告・配信未確認検知・遅延返信表示が正しく動作すること', async () => {
    const { invokeMock, eventListeners, state } = bootMascotForChatTitle({
      initialChatTitle: 'メインチャット',
    });

    await vi.advanceTimersByTimeAsync(2200);

    const bubble = document.getElementById('mascot-bubble');
    const bubbleText = document.getElementById('mascot-bubble-text');

    // 1. MCP 側からの delivery-stall-notice イベントを受信すると吹き出しに警告が出る
    expect(typeof eventListeners['delivery-stall-notice']).toBe('function');
    eventListeners['delivery-stall-notice']({
      payload: {
        severity: 'warning',
        code: 'DELIVERY_STALL_WARNING',
        message: '送信中のまま止まっています（セッション画面をクリックすると進む場合があります）。',
      },
    });
    await vi.advanceTimersByTimeAsync(2000);
    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubbleText.textContent).toContain('送信中のまま止まっています');

    // 2. クイック入力バー送信後、18秒間 sending + idle が続くと早期警告、unconfirmed 検知で即失敗警告が出る
    let deliverySnapshot = {
      total_count: 2,
      assistant_count: 1,
      user_count: 1,
      last_user_index: 1,
      last_assistant_index: 0,
      delivery_status: 'sending',
      delivery_detail: '送信中',
      session_focused: false,
    };

    const origImpl = invokeMock.getMockImplementation();
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_delivery_status') return deliverySnapshot;
      if (cmd === 'send_chat_message') return { success: true, verified: true };
      return origImpl(cmd, args);
    });

    document.getElementById('btn-mascot-quick-input').click();
    const field = document.getElementById('mascot-input-field');
    field.value = '長文テスト送信';
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', isComposing: false, bubbles: true }));
    await vi.advanceTimersByTimeAsync(100);
    expect(invokeMock).toHaveBeenCalledWith('send_chat_message', { text: '長文テスト送信' });

    // 20秒経過（5秒間隔の4回目）で早期警告が吹き出しに表示される
    await vi.advanceTimersByTimeAsync(20500);
    await vi.advanceTimersByTimeAsync(1500);
    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubbleText.textContent).toContain('セッション画面をクリック');

    // 配信未確認へ遷移すると即失敗通知が出る
    deliverySnapshot = {
      ...deliverySnapshot,
      delivery_status: 'unconfirmed',
      delivery_detail: '配信が確認されていません',
    };
    await vi.advanceTimersByTimeAsync(5200);
    await vi.advanceTimersByTimeAsync(1500);
    expect(bubbleText.textContent).toContain('配信が確認できませんでした');

    // 3. その後遅れて新着返信が到着した場合は、通常どおり新着吹き出しとして表示される
    state.messages = [
      ...state.messages,
      { role: 'user', text: '長文テスト送信' },
      { role: 'assistant', text: '遅れて届いた正常返信だよ！' },
    ];
    await vi.advanceTimersByTimeAsync(3500);
    await vi.advanceTimersByTimeAsync(1500);
    expect(bubbleText.textContent).toContain('遅れて届いた正常返信だよ！');
  });

  it('Issue #117: 内蔵 speech.cpp モード時は endpoint_url なしでも合成・再生ターン調停が動作し、停止時に cancel_speech_tts が呼ばれること', async () => {
    const { invokeMock, eventListeners } = bootMascotForChatTitle({
      initialChatTitle: 'メインチャット',
    });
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
      let synthResolver = null;
      const origImpl = invokeMock.getMockImplementation();
      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                engine: 'speech_cpp',
                speech_model: 'irodori-tts-v5-mf:q8_0',
                speech_device: 'Vulkan1',
                endpoint_url: '',
                voice: 'lucky',
                caption: '明るく優しく',
                volume: 85,
                timeout_sec: 30,
              },
            },
            quotes: {
              touch_reactions: ['やっほー！speech.cpp で喋るよ！'],
              default_idle_quotes: ['今日もいい天気だね！'],
            },
          };
        }
        if (cmd === 'synthesize_tts_audio') {
          return new Promise((resolve) => {
            synthResolver = { args, resolve };
          });
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return { status: 'acquired', lease_id: 'speech-lease-1', expires_in_sec: 15, preempted: false, fallback_play: false };
        }
        if (cmd === 'release_tts_playback_turn') return true;
        if (cmd === 'cancel_speech_tts') return ['req-1'];
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2000);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // タッチ発火（endpoint_url が空でも speech_cpp で合成が呼ばれること）
      const avatarContainer = document.getElementById('avatar-container');
      avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      await vi.advanceTimersByTimeAsync(350);

      expect(synthResolver).not.toBeNull();
      expect(synthResolver.args).toMatchObject({
        text: 'やっほー！speech.cpp で喋るよ！',
        engine: 'speech_cpp',
        speechModel: 'irodori-tts-v5-mf:q8_0',
        speechDevice: 'Vulkan1',
        voice: 'lucky',
        caption: '明るく優しく',
        priority: 'monologue',
        clientId: 'muse',
      });

      // 合成完了 → 再生ターン取得に engine: 'speech_cpp' が渡り再生されること
      synthResolver.resolve('data:audio/wav;base64,UklGRg==');
      await vi.advanceTimersByTimeAsync(20);
      expect(invokeMock).toHaveBeenCalledWith(
        'acquire_tts_playback_turn',
        expect.objectContaining({
          engine: 'speech_cpp',
          speechModel: 'irodori-tts-v5-mf:q8_0',
          speechDevice: 'Vulkan1',
          priority: 'monologue',
        })
      );
      expect(playedAudios.length).toBe(1);
      expect(playedAudios[0].played).toBe(true);

      // 吹き出しを閉じて停止すると release_tts_playback_turn（engine: speech_cpp）と cancel_speech_tts が呼ばれること
      document.getElementById('btn-bubble-close').click();
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios[0].paused).toBe(true);
      expect(invokeMock).toHaveBeenCalledWith('cancel_speech_tts', {});
      expect(invokeMock).toHaveBeenCalledWith(
        'release_tts_playback_turn',
        expect.objectContaining({ leaseId: 'speech-lease-1', engine: 'speech_cpp' })
      );
    } finally {
      window.Audio = origAudio;
    }
  });

  it('Issue #117 (P1) & #119: 返信確定後は1.5秒二重デバウンスなしで即時合成開始し、先頭チャンク短縮＋合成完了直後に maxWaitSec=60 で再生ターン取得すること', async () => {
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
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: 'P1遅延最適化テスト',
        initialMessages: [{ role: 'assistant', text: '初期メッセージ' }],
      });
      const pendingSynth = [];
      let nextChatText = '初期メッセージ';
      let avatarState = 'working';
      const origImpl = invokeMock.getMockImplementation();

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                engine: 'speech_cpp',
                speech_model: 'irodori-tts-v5-mf:q8_0',
                speech_device: 'Vulkan1',
                endpoint_url: '',
                voice: 'secretary',
                caption: '',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
              },
            },
            quotes: {
              touch_reactions: ['はーい！'],
              default_idle_quotes: ['待機中だよ！'],
            },
          };
        }
        if (cmd === 'get_chat_messages') {
          return [{ role: 'assistant', text: nextChatText }];
        }
        if (cmd === 'get_avatar_state') {
          return { state: avatarState, statusText: avatarState === 'working' ? '応答生成中' : 'リンク済み', chat_title: 'P1遅延最適化テスト' };
        }
        if (cmd === 'synthesize_tts_audio') {
          return new Promise((resolve) => {
            pendingSynth.push({ args, resolve });
          });
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return { status: 'acquired', lease_id: 'p1-lease-1', expires_in_sec: 15, preempted: false, fallback_play: false };
        }
        if (cmd === 'release_tts_playback_turn') return true;
        if (cmd === 'cancel_speech_tts') return ['req-1'];
        return origImpl(cmd, args);
      });

      // 初回ベースライン同期（初期メッセージを記録）＋設定反映
      // 3000ms ポーリングを通過させ、4500ms 時点で working 中の新着を受信 -> 6000ms ポーリングで idle 確定
      await vi.advanceTimersByTimeAsync(4450);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 89文字の代表返信（短い相槌6字＋47字の文＋36字の文）を受信
      nextChatText =
        'わかったよ！まずは現在の設定ファイルとログを確認して、どこで待ち時間が発生しているのか順番に調べてみるね。結果がまとまったら、わかりやすい表にして報告するから少しだけ待っててね。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(1400);
      // テキスト静止 1.4s 経過後に idle へ切り替わり、6000ms 定期ポーリングで即座に確定する流れ
      avatarState = 'idle';
      await vi.advanceTimersByTimeAsync(200);

      // 従来の +1500ms 二重デバウンスを待たず即時合成開始されていること
      expect(pendingSynth.length).toBe(1);
      // 先頭チャンクは53字に肥大化せず、最初の読点で27字に短縮されていること
      expect(pendingSynth[0].args.text).toBe('わかったよ！まずは現在の設定ファイルとログを確認して、');
      expect(pendingSynth[0].args.priority).toBe('reply');

      // Issue #119: 再生ターン取得は先頭チャンク合成完了前には呼ばれないこと（合成中リース空消費の防止）
      expect(invokeMock).not.toHaveBeenCalledWith(
        'acquire_tts_playback_turn',
        expect.anything()
      );

      // 1チャンク目完了で maxWaitSec=60 の再生ターン取得→再生開始＆2チャンク目が先読み送信されること
      pendingSynth[0].resolve('data:audio/wav;base64,UklGRg==');
      await vi.advanceTimersByTimeAsync(20);
      expect(invokeMock).toHaveBeenCalledWith(
        'acquire_tts_playback_turn',
        expect.objectContaining({
          engine: 'speech_cpp',
          priority: 'reply',
          maxWaitSec: 60,
        })
      );
      expect(playedAudios.length).toBe(1);
      expect(pendingSynth.length).toBe(2);
      expect(pendingSynth[1].args.text).toBe('どこで待ち時間が発生しているのか順番に調べてみるね。');

      // 2チャンク目完了＋1チャンク目再生終了で3チャンク目が先読み送信されること
      pendingSynth[1].resolve('data:audio/wav;base64,UklGRg==');
      playedAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(20);
      expect(pendingSynth.length).toBe(3);
      expect(pendingSynth[2].args.text).toBe('結果がまとまったら、わかりやすい表にして報告するから少しだけ待っててね。');
    } finally {
      window.Audio = origAudio;
    }
  });

  it('Issue #120: 裏側セッション(visible=true, focused=false)でも入力バーにチャット名を表示し、マスコット起点送信の返信を吹き出し表示＆消費後はIssue #29抑止を維持すること', async () => {
    const { invokeMock, eventListeners, state } = bootMascotForChatTitle({
      initialChatTitle: '裏側セッション検証チャット',
    });
    let sessionFocused = false;
    state.sessionVisible = true;

    const origImpl = invokeMock.getMockImplementation();
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_session_status') {
        return {
          exists: true,
          visible: state.sessionVisible,
          focused: sessionFocused,
          minimized: false,
          url: 'https://muse.ai/?__pwa=1',
        };
      }
      if (cmd === 'send_chat_message') return { success: true };
      if (cmd === 'get_delivery_status') {
        return { total_count: 2, assistant_count: 1, user_count: 1, last_user_index: 1, last_assistant_index: 0, delivery_status: 'ok' };
      }
      return origImpl(cmd, args);
    });

    // 初回ベースライン同期＋3秒ポーリング通過（isSessionVisible=true, isSessionFocused=false が確定）
    await vi.advanceTimersByTimeAsync(3200);

    const inputHeader = document.getElementById('mascot-input-chat-header');
    const inputChatName = document.getElementById('mascot-input-chat-name');
    const inputField = document.getElementById('mascot-input-field');
    const btnSend = document.getElementById('btn-mascot-input-send');
    const bubble = document.getElementById('mascot-bubble');
    const bubbleText = document.getElementById('mascot-bubble-text');

    // 1. 入力バー展開時に即時再同期され、裏側セッション状態でもチャット名が表示されること
    invokeMock.mockClear();
    document.getElementById('btn-mascot-quick-input').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(invokeMock).toHaveBeenCalledWith('get_session_status');
    expect(invokeMock).toHaveBeenCalledWith('get_avatar_state');
    expect(inputHeader.classList.contains('hidden')).toBe(false);
    expect(inputChatName.textContent).toBe('裏側セッション検証チャット');

    // 2. マスコット入力バーから送信した返信は裏側セッション状態でも吹き出し表示されること
    inputField.value = 'TTSのキューイングテストしたいので何か話して';
    btnSend.click();
    await vi.advanceTimersByTimeAsync(200);
    expect(invokeMock).toHaveBeenCalledWith('send_chat_message', {
      text: 'TTSのキューイングテストしたいので何か話して',
    });

    state.messages = [
      { role: 'assistant', text: '初期メッセージ' },
      { role: 'user', text: 'TTSのキューイングテストしたいので何か話して' },
      { role: 'assistant', text: '了解！裏側セッションでもちゃんと届いたよ！' },
    ];
    await vi.advanceTimersByTimeAsync(3500);
    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubbleText.textContent).toContain('了解！裏側セッションでもちゃんと届いたよ！');

    // 3. マスコット起点フラグは返信表示で消費済みのため、続くセッション側手動送信由来の返信は Issue #29 どおり抑止されること
    bubble.classList.add('hidden');
    state.messages = [
      ...state.messages,
      { role: 'user', text: 'セッション側から手動送信' },
      { role: 'assistant', text: 'これは裏側セッション手動送信への返信です' },
    ];
    await vi.advanceTimersByTimeAsync(3500);
    expect(bubble.classList.contains('hidden')).toBe(true);

    // 4. セッション前面フォーカス遷移時はマスコット起点フラグが即座に解除されること
    document.getElementById('btn-mascot-quick-input').click();
    await vi.advanceTimersByTimeAsync(50);
    inputField.value = 'フォーカス解除テスト';
    btnSend.click();
    await vi.advanceTimersByTimeAsync(100);
    sessionFocused = true;
    eventListeners['session-visibility-changed']?.({ payload: true });
    sessionFocused = false;
    state.messages = [
      ...state.messages,
      { role: 'assistant', text: 'フォーカス解除後の返信は抑止されるべき' },
    ];
    await vi.advanceTimersByTimeAsync(3500);
    expect(bubble.classList.contains('hidden')).toBe(true);
  });

  it('Issue #120: マスコット起点返信の確定時に入力バー展開中でも既読消費せず、入力バーを閉じた瞬間に吹き出し表示すること', async () => {
    const { invokeMock, state } = bootMascotForChatTitle({
      initialChatTitle: '既読保護テスト',
    });
    const origImpl = invokeMock.getMockImplementation();
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'send_chat_message') return { success: true };
      if (cmd === 'get_delivery_status') {
        return { total_count: 2, assistant_count: 1, user_count: 1, last_user_index: 1, last_assistant_index: 0, delivery_status: 'ok' };
      }
      return origImpl(cmd, args);
    });

    await vi.advanceTimersByTimeAsync(2200);

    const inputField = document.getElementById('mascot-input-field');
    const btnSend = document.getElementById('btn-mascot-input-send');
    const bubble = document.getElementById('mascot-bubble');
    const bubbleText = document.getElementById('mascot-bubble-text');

    // マスコット入力バーから送信
    document.getElementById('btn-mascot-quick-input').click();
    await vi.advanceTimersByTimeAsync(50);
    inputField.value = '返信待ち中に入力バーを開き直すテスト';
    btnSend.click();
    await vi.advanceTimersByTimeAsync(100);

    // 返信が到着して確定するタイミングで、ユーザーが入力バーを再度開いていたケース
    document.getElementById('btn-mascot-quick-input').click();
    await vi.advanceTimersByTimeAsync(50);

    state.messages = [
      { role: 'assistant', text: '初期メッセージ' },
      { role: 'assistant', text: '入力バーを閉じた瞬間に表示されるべき返信です！' },
    ];
    await vi.advanceTimersByTimeAsync(3500);
    // 入力バー展開中はまだ吹き出しを出さない
    expect(bubble.classList.contains('hidden')).toBe(true);

    // 入力バーを閉じる（トグルボタン再クリック）と保留されていた返信が即座に吹き出し表示される
    document.getElementById('btn-mascot-quick-input').click();
    await vi.advanceTimersByTimeAsync(2500);
    expect(bubble.classList.contains('hidden')).toBe(false);
    expect(bubbleText.textContent).toContain('入力バーを閉じた瞬間に表示されるべき返信です！');
  });

  it('Issue #119: reply が待機上限タイムアウト(status=skipped)時は無ロック被せ再生・リトライ・後続チャンク合成を行わず吹き出し表示を維持すること', async () => {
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
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: 'Skipped非被せ検証',
        initialMessages: [{ role: 'assistant', text: '初期メッセージ' }],
      });
      const synthCalls = [];
      let nextChatText = '初期メッセージ';
      let avatarState = 'idle';
      const origImpl = invokeMock.getMockImplementation();

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                engine: 'speech_cpp',
                speech_model: 'irodori-tts-v5-mf:q8_0',
                speech_device: 'Vulkan1',
                endpoint_url: '',
                voice: 'secretary',
                caption: '',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
              },
            },
            quotes: { touch_reactions: ['はーい！'], default_idle_quotes: ['待機中だよ！'] },
          };
        }
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: nextChatText }];
        if (cmd === 'get_avatar_state') {
          return { state: avatarState, statusText: 'リンク済み', chat_title: 'Skipped非被せ検証' };
        }
        if (cmd === 'synthesize_tts_audio') {
          synthCalls.push(args);
          return 'data:audio/wav;base64,UklGRg==';
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return {
            status: 'skipped',
            lease_id: null,
            expires_in_sec: null,
            preempted: false,
            fallback_play: false,
          };
        }
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      nextChatText =
        '最初のチャンクです。相手が60秒以上話し続けていたため、待機上限でスキップされるべき長文返信のテストです。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(3500);

      const acquireCalls = invokeMock.mock.calls.filter(([c]) => c === 'acquire_tts_playback_turn');
      expect(acquireCalls.length).toBe(1);
      expect(acquireCalls[0][1]).toEqual(
        expect.objectContaining({
          engine: 'speech_cpp',
          priority: 'reply',
          maxWaitSec: 60,
        })
      );
      // 音声は一切再生されず、2チャンク目の無駄な合成も行われない
      expect(playedAudios.length).toBe(0);
      expect(synthCalls.length).toBe(1);
      // 吹き出し表示は維持される
      const bubble = document.getElementById('mascot-bubble');
      const bubbleText = document.getElementById('mascot-bubble-text');
      expect(bubble.classList.contains('hidden')).toBe(false);
      expect(bubbleText.textContent).toContain('最初のチャンクです');
    } finally {
      window.Audio = origAudio;
    }
  });

  it('Issue #119: watch_tts_playback_turn の preempted=true で即時停止し、watch 失敗時は renew 2連続失敗でフェイルセーフ停止すること', async () => {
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
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: 'Watch監視テスト',
      });
      const pendingWatch = [];
      let mode = 'watch_preempt';
      let leaseCounter = 0;
      const origImpl = invokeMock.getMockImplementation();

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                engine: 'speech_cpp',
                speech_model: 'irodori-tts-v5-mf:q8_0',
                speech_device: 'Vulkan1',
                endpoint_url: '',
                voice: 'secretary',
                caption: '',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
              },
            },
            quotes: {
              touch_reactions: ['こんにちは、今日はいい天気だね！'],
              default_idle_quotes: ['待機中だよ！'],
            },
          };
        }
        if (cmd === 'synthesize_tts_audio') {
          return 'data:audio/wav;base64,UklGRg==';
        }
        if (cmd === 'acquire_tts_playback_turn') {
          leaseCounter += 1;
          return {
            status: 'acquired',
            lease_id: `watch-lease-${leaseCounter}`,
            expires_in_sec: 15,
            preempted: false,
            fallback_play: false,
          };
        }
        if (cmd === 'watch_tts_playback_turn') {
          if (mode === 'watch_preempt') {
            return new Promise((resolve) => {
              pendingWatch.push({ args, resolve });
            });
          }
          throw new Error('watch stream disconnected');
        }
        if (cmd === 'renew_tts_playback_turn') {
          if (mode === 'renew_fail') {
            throw new Error('speech-host unreachable');
          }
          return { ok: true, preempted: false, expires_in_sec: 12 };
        }
        if (cmd === 'release_tts_playback_turn') return true;
        if (cmd === 'cancel_speech_tts') return [];
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 1. アバタークリックで monologue 発話開始 → watch ロングポーリングが張られる
      const avatarContainer = document.getElementById('avatar-container');
      const triggerTouchReaction = async () => {
        avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
        window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
        await vi.advanceTimersByTimeAsync(350);
      };
      await triggerTouchReaction();

      expect(playedAudios.length).toBe(1);
      expect(playedAudios[0].paused).toBe(false);
      expect(pendingWatch.length).toBe(1);
      expect(pendingWatch[0].args).toEqual({
        leaseId: 'watch-lease-1',
        timeoutSec: 10,
      });

      // 5秒 renew タイマーを待たず、watch が preempted=true を返した瞬間に即時停止＋リース解放されること
      pendingWatch[0].resolve({
        status: 'preempted',
        preempted: true,
        expires_in_sec: 0.95,
      });
      await vi.advanceTimersByTimeAsync(20);
      expect(playedAudios[0].paused).toBe(true);
      expect(invokeMock).toHaveBeenCalledWith(
        'release_tts_playback_turn',
        expect.objectContaining({
          leaseId: 'watch-lease-1',
          engine: 'speech_cpp',
        })
      );

      // 2. watch が通信失敗した状態で、renew 1回失敗では継続し、2連続失敗でフェイルセーフ停止すること
      mode = 'renew_fail';
      await vi.advanceTimersByTimeAsync(200);
      await triggerTouchReaction();

      expect(playedAudios.length).toBe(2);
      expect(playedAudios[1].paused).toBe(false);

      // 5秒経過（1回目 renew 失敗）→ まだ一時障害扱いで再生継続
      await vi.advanceTimersByTimeAsync(5000);
      expect(playedAudios[1].paused).toBe(false);

      // さらに5秒経過（2回目連続 renew 失敗）→ フェイルセーフで停止＋リース解放
      await vi.advanceTimersByTimeAsync(5000);
      expect(playedAudios[1].paused).toBe(true);
      expect(invokeMock).toHaveBeenCalledWith(
        'release_tts_playback_turn',
        expect.objectContaining({
          leaseId: 'watch-lease-2',
          engine: 'speech_cpp',
        })
      );
    } finally {
      window.Audio = origAudio;
    }
  });

  it('Issue #119: 2体同時発話（Muse実体＋Geminiピア共有調停）でバージイン＆15秒超長文reply待機中に同時再生数が常に1以下であること', async () => {
    const playedAudios = [];
    let currentPlaying = 0;
    let maxConcurrentPlaying = 0;
    const origAudio = window.Audio;
    window.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.paused = false;
        this.counted = false;
        this.listeners = {};
        playedAudios.push(this);
      }
      addEventListener(type, fn) {
        this.listeners[type] = fn;
      }
      play() {
        if (!this.counted) {
          this.counted = true;
          currentPlaying += 1;
          if (currentPlaying > maxConcurrentPlaying) maxConcurrentPlaying = currentPlaying;
        }
        return Promise.resolve();
      }
      pause() {
        if (!this.paused) {
          this.paused = true;
          if (this.counted) {
            this.counted = false;
            currentPlaying = Math.max(0, currentPlaying - 1);
          }
        }
      }
      finishNormally() {
        if (this.counted) {
          this.counted = false;
          currentPlaying = Math.max(0, currentPlaying - 1);
        }
        if (this.listeners.ended) this.listeners.ended();
      }
    };

    // Muse 実体と Gemini ピアが共有するインメモリ調停器
    let activeLease = null; // { leaseId, clientId, priority, preempted }
    let leaseSeq = 0;
    const watchWaiters = new Map(); // leaseId -> resolve[]
    const acquireWaiters = []; // { clientId, priority, resolve }

    const wakeWatchers = (leaseId, payload) => {
      const list = watchWaiters.get(leaseId) || [];
      watchWaiters.delete(leaseId);
      for (const r of list) r(payload);
    };
    const grantNextIfFree = () => {
      if (activeLease || acquireWaiters.length === 0) return;
      const next = acquireWaiters.shift();
      leaseSeq += 1;
      activeLease = {
        leaseId: `dual-lease-${leaseSeq}`,
        clientId: next.clientId,
        priority: next.priority,
        preempted: false,
      };
      next.resolve({
        status: 'acquired',
        lease_id: activeLease.leaseId,
        expires_in_sec: 15,
        preempted: false,
        fallback_play: false,
      });
    };
    const coordAcquire = (clientId, priority) => {
      if (!activeLease && acquireWaiters.length === 0) {
        leaseSeq += 1;
        activeLease = {
          leaseId: `dual-lease-${leaseSeq}`,
          clientId,
          priority,
          preempted: false,
        };
        return Promise.resolve({
          status: 'acquired',
          lease_id: activeLease.leaseId,
          expires_in_sec: 15,
          preempted: false,
          fallback_play: false,
        });
      }
      if (priority === 'reply' && activeLease && activeLease.priority === 'monologue' && !activeLease.preempted) {
        activeLease.preempted = true;
        wakeWatchers(activeLease.leaseId, {
          status: 'preempted',
          preempted: true,
          expires_in_sec: 0.9,
        });
      }
      return new Promise((resolve) => {
        acquireWaiters.push({ clientId, priority, resolve });
      });
    };
    const coordRelease = (leaseId) => {
      if (activeLease && activeLease.leaseId === leaseId) {
        activeLease = null;
        wakeWatchers(leaseId, { status: 'expired', preempted: false, expires_in_sec: null });
        grantNextIfFree();
      }
    };

    try {
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: '2体同時発話ゼロ重なり検証',
        initialMessages: [{ role: 'assistant', text: '初期メッセージ' }],
      });
      let nextChatText = '初期メッセージ';
      const origImpl = invokeMock.getMockImplementation();

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 60,
              tts: {
                enabled: true,
                engine: 'speech_cpp',
                speech_model: 'irodori-tts-v5-mf:q8_0',
                speech_device: 'Vulkan1',
                endpoint_url: '',
                voice: 'secretary',
                caption: '',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
              },
            },
            quotes: {
              touch_reactions: ['むにゅ、独り言だよー。'],
              default_idle_quotes: ['待機中だよ！'],
            },
          };
        }
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: nextChatText }];
        if (cmd === 'get_avatar_state') {
          return { state: 'idle', statusText: 'リンク済み', chat_title: '2体同時発話ゼロ重なり検証' };
        }
        if (cmd === 'synthesize_tts_audio') {
          return 'data:audio/wav;base64,UklGRg==';
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return coordAcquire('muse', args.priority);
        }
        if (cmd === 'watch_tts_playback_turn') {
          if (!activeLease || activeLease.leaseId !== args.leaseId) {
            return { status: 'expired', preempted: false, expires_in_sec: null };
          }
          if (activeLease.preempted) {
            return { status: 'preempted', preempted: true, expires_in_sec: 0.9 };
          }
          return new Promise((resolve) => {
            const arr = watchWaiters.get(args.leaseId) || [];
            arr.push(resolve);
            watchWaiters.set(args.leaseId, arr);
          });
        }
        if (cmd === 'renew_tts_playback_turn') {
          if (!activeLease || activeLease.leaseId !== args.leaseId) {
            return { ok: false, preempted: false, expires_in_sec: null };
          }
          return { ok: true, preempted: activeLease.preempted, expires_in_sec: 12 };
        }
        if (cmd === 'release_tts_playback_turn') {
          coordRelease(args.leaseId);
          return true;
        }
        if (cmd === 'cancel_speech_tts') return [];
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // Phase 1: Muse が monologue 再生開始
      const avatarContainer = document.getElementById('avatar-container');
      avatarContainer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0, screenX: 100, screenY: 100 }));
      await vi.advanceTimersByTimeAsync(350);
      expect(playedAudios.length).toBe(1);
      expect(currentPlaying).toBe(1);

      // Phase 2: Gemini が 20 秒級の長文 reply を開始 → Muse の monologue が watch で即座にバージイン停止
      const geminiTurnPromise = coordAcquire('gemini', 'reply');
      await vi.advanceTimersByTimeAsync(30);
      const geminiTurn = await geminiTurnPromise;
      expect(geminiTurn.status).toBe('acquired');
      expect(playedAudios[0].paused).toBe(true);
      expect(currentPlaying).toBe(0);

      // Gemini が実再生開始（currentPlaying = 1）
      currentPlaying += 1;
      if (currentPlaying > maxConcurrentPlaying) maxConcurrentPlaying = currentPlaying;

      // Phase 3: Gemini 再生中に Muse へ reply が到着（18秒間 Gemini が話し続ける）
      nextChatText = 'Geminiの話が終わってから順番に喋るよ！重ならないことを確認するよ！';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(18000);

      // 18秒経過しても Gemini が保持中なので Muse の reply は被せて再生していないこと！
      expect(playedAudios.length).toBe(1);
      expect(maxConcurrentPlaying).toBe(1);

      // Phase 4: Gemini が20秒再生完了してリース解放 → Muse の reply が順番待ちから即時再生開始
      currentPlaying -= 1;
      coordRelease(geminiTurn.lease_id);
      await vi.advanceTimersByTimeAsync(50);

      expect(playedAudios.length).toBe(2);
      expect(currentPlaying).toBe(1);
      expect(maxConcurrentPlaying).toBe(1);

      // Muse の reply（2チャンク）をすべて正常終了してクリーンアップ
      playedAudios[1].finishNormally();
      await vi.advanceTimersByTimeAsync(50);
      expect(playedAudios.length).toBe(3);
      expect(currentPlaying).toBe(1);
      expect(maxConcurrentPlaying).toBe(1);

      playedAudios[2].finishNormally();
      await vi.advanceTimersByTimeAsync(50);
      expect(currentPlaying).toBe(0);
      expect(maxConcurrentPlaying).toBe(1);
    } finally {
      window.Audio = origAudio;
    }
  });

  it('Issue #118: PCM ストリーミングは 200ms プリバッファ到達で合成完了前に再生開始し、閉じ括弧付き句点後に 180ms 無音ポーズを挟み最終チャンクは 0ms とすること', async () => {
    const scheduledSources = [];
    const origAudioContext = window.AudioContext;
    const origWebkitAudioContext = window.webkitAudioContext;

    class MockAudioContext {
      constructor() {
        this.currentTime = 0;
        this.state = 'running';
        this.destination = { kind: 'destination' };
      }
      resume() {
        return Promise.resolve();
      }
      createGain() {
        return {
          gain: { value: 1 },
          connect() {},
          disconnect() {},
        };
      }
      createAnalyser() {
        return {
          fftSize: 512,
          smoothingTimeConstant: 0.45,
          connect() {},
          disconnect() {},
          getByteTimeDomainData(arr) {
            arr.fill(128);
          },
        };
      }
      createBuffer(channels, length, sampleRate) {
        const data = new Float32Array(length);
        return {
          numberOfChannels: channels,
          length,
          sampleRate,
          duration: length / sampleRate,
          getChannelData: () => data,
        };
      }
      createBufferSource() {
        const src = {
          buffer: null,
          startedAt: null,
          stopped: false,
          onended: null,
          connect() {},
          disconnect() {},
          start(when) {
            this.startedAt = when;
            scheduledSources.push(this);
          },
          stop() {
            this.stopped = true;
          },
          triggerEnded() {
            if (this.onended) this.onended();
          },
        };
        return src;
      }
    }

    const makePcmBase64 = (ms, sampleRate = 48000, amplitude = 1000) => {
      const samples = Math.round((sampleRate * ms) / 1000);
      const buf = new Uint8Array(samples * 2);
      const dv = new DataView(buf.buffer);
      for (let i = 0; i < samples; i++) {
        dv.setInt16(i * 2, amplitude, true);
      }
      let bin = '';
      for (let i = 0; i < buf.length; i++) bin += String.fromCharCode(buf[i]);
      return btoa(bin);
    };

    window.AudioContext = MockAudioContext;
    window.webkitAudioContext = MockAudioContext;

    try {
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: 'PCMストリーミング検証',
        initialMessages: [{ role: 'assistant', text: '初期メッセージ' }],
      });
      const pendingStreams = [];
      let nextChatText = '初期メッセージ';
      const origImpl = invokeMock.getMockImplementation();

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                engine: 'speech_cpp',
                speech_model: 'irodori-tts-v5-mf:q8_0',
                speech_device: 'Vulkan1',
                endpoint_url: '',
                voice: 'secretary',
                caption: '',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
              },
            },
            quotes: { touch_reactions: ['はーい！'], default_idle_quotes: ['待機中だよ！'] },
          };
        }
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: nextChatText }];
        if (cmd === 'get_avatar_state') {
          return { state: 'idle', statusText: 'リンク済み', chat_title: 'PCMストリーミング検証' };
        }
        if (cmd === 'synthesize_tts_stream') {
          return new Promise((resolve) => {
            pendingStreams.push({ args, resolve });
          });
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return {
            status: 'acquired',
            lease_id: 'stream-lease-1',
            expires_in_sec: 15,
            preempted: false,
            fallback_play: false,
          };
        }
        if (cmd === 'watch_tts_playback_turn') {
          return new Promise(() => {});
        }
        if (cmd === 'release_tts_playback_turn') return true;
        if (cmd === 'cancel_speech_tts') return [];
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 閉じ括弧付き句点「。」を含む 2 文（先頭チャンク上限 24 字超で 2 チャンク分割される長さ）を送信
      nextChatText = '「最初の少し長めのテスト文だよ。」次の確認用テスト文も続けて話すよ。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(3500);

      expect(pendingStreams.length).toBe(1);
      const s0 = pendingStreams[0];
      expect(s0.args.text).toBe('「最初の少し長めのテスト文だよ。」');

      // 100ms 分のみ到着 → 200ms プリバッファ未満なのでまだターン取得も再生開始もしない
      eventListeners['tts-pcm-chunk']({
        payload: { stream_id: s0.args.streamId, event_type: 'meta', sample_rate: 48000 },
      });
      eventListeners['tts-pcm-chunk']({
        payload: {
          stream_id: s0.args.streamId,
          event_type: 'chunk',
          sample_rate: 48000,
          seq: 0,
          pcm_b64: makePcmBase64(100),
        },
      });
      await vi.advanceTimersByTimeAsync(10);
      expect(invokeMock).not.toHaveBeenCalledWith('acquire_tts_playback_turn', expect.anything());
      expect(scheduledSources.length).toBe(0);

      // さらに 120ms 到着（合計 220ms >= 200ms）→ 合成完了前でもターン取得＆即時再生開始されること！
      eventListeners['tts-pcm-chunk']({
        payload: {
          stream_id: s0.args.streamId,
          event_type: 'chunk',
          sample_rate: 48000,
          seq: 1,
          pcm_b64: makePcmBase64(120),
        },
      });
      await vi.advanceTimersByTimeAsync(20);
      expect(invokeMock).toHaveBeenCalledWith(
        'acquire_tts_playback_turn',
        expect.objectContaining({ engine: 'speech_cpp', priority: 'reply', maxWaitSec: 60 })
      );
      expect(scheduledSources.length).toBe(2);
      expect(scheduledSources[0].buffer.sampleRate).toBe(48000);
      expect(scheduledSources[0].startedAt).toBeGreaterThanOrEqual(0.02);

      // 1文目ストリーム完了 → 「。」閉じ括弧透過で 180ms 無音バッファ（8640 samples）が連結され、2文目が開始
      eventListeners['tts-pcm-chunk']({
        payload: { stream_id: s0.args.streamId, event_type: 'end', total_pcm_bytes: 21120 },
      });
      s0.resolve({
        sample_rate: 48000,
        chunk_count: 2,
        total_pcm_bytes: 21120,
        audio_duration_ms: 220,
        elapsed_ms: 90,
        first_chunk_ms: 50,
        skipped: false,
      });
      await vi.advanceTimersByTimeAsync(20);

      // 3つ目のソースが 180ms 無音ポーズ（8640 samples, 全要素 0）であること
      expect(scheduledSources.length).toBe(3);
      expect(scheduledSources[2].buffer.length).toBe(Math.round(48000 * 0.18));
      expect(scheduledSources[2].buffer.getChannelData(0)[0]).toBe(0);

      // 2文目（最終チャンク）を完了 → 末尾に無音ポーズ（0ms）は追加されない
      expect(pendingStreams.length).toBe(2);
      const s1 = pendingStreams[1];
      expect(s1.args.text).toBe('次の確認用テスト文も続けて話すよ。');
      eventListeners['tts-pcm-chunk']({
        payload: {
          stream_id: s1.args.streamId,
          event_type: 'chunk',
          sample_rate: 48000,
          seq: 0,
          pcm_b64: makePcmBase64(150),
        },
      });
      s1.resolve({
        sample_rate: 48000,
        chunk_count: 1,
        total_pcm_bytes: 14400,
        audio_duration_ms: 150,
        elapsed_ms: 60,
        first_chunk_ms: 40,
        skipped: false,
      });
      await vi.advanceTimersByTimeAsync(20);
      expect(scheduledSources.length).toBe(4);

      // 全ソース終了でリースが解放されること
      for (const src of scheduledSources) src.triggerEnded();
      await vi.advanceTimersByTimeAsync(20);
      expect(invokeMock).toHaveBeenCalledWith(
        'release_tts_playback_turn',
        expect.objectContaining({ leaseId: 'stream-lease-1', engine: 'speech_cpp' })
      );
    } finally {
      window.AudioContext = origAudioContext;
      window.webkitAudioContext = origWebkitAudioContext;
    }
  });

  it('Issue #118: seq 欠落時は worker キャンセル後に一括 WAV へフォールバックし、RTFx<1.05 継続時はセッション中フォールバックすること', async () => {
    const playedFallbackAudios = [];
    const origAudio = window.Audio;
    const origAudioContext = window.AudioContext;
    const origWebkitAudioContext = window.webkitAudioContext;

    window.Audio = class MockAudio {
      constructor(src) {
        this.src = src;
        this.volume = 1;
        this.listeners = {};
        playedFallbackAudios.push(this);
      }
      addEventListener(type, fn) {
        this.listeners[type] = fn;
      }
      play() {
        return Promise.resolve();
      }
      pause() {}
    };

    class MockAudioContext {
      constructor() {
        this.currentTime = 0;
        this.state = 'running';
        this.destination = {};
      }
      createGain() {
        return { gain: { value: 1 }, connect() {}, disconnect() {} };
      }
      createBuffer(channels, length, sampleRate) {
        const data = new Float32Array(length);
        return { numberOfChannels: channels, length, sampleRate, duration: length / sampleRate, getChannelData: () => data };
      }
      createBufferSource() {
        return {
          buffer: null,
          onended: null,
          connect() {},
          disconnect() {},
          start() {
            queueMicrotask(() => {
              if (this.onended) this.onended();
            });
          },
          stop() {},
        };
      }
    }

    const tinyPcmB64 = btoa(String.fromCharCode(0, 0, 1, 0, 0, 0, 1, 0));
    window.AudioContext = MockAudioContext;
    window.webkitAudioContext = MockAudioContext;

    try {
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: 'フォールバック検証',
        initialMessages: [{ role: 'assistant', text: '初期メッセージ' }],
      });
      let nextChatText = '初期メッセージ';
      let mode = 'seq_mismatch';
      let streamCallCount = 0;
      const origImpl = invokeMock.getMockImplementation();

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                engine: 'speech_cpp',
                speech_model: 'irodori-tts-v5-mf:q8_0',
                speech_device: 'Vulkan1',
                endpoint_url: '',
                voice: 'secretary',
                caption: '',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
              },
            },
            quotes: { touch_reactions: ['はーい！'], default_idle_quotes: ['待機中だよ！'] },
          };
        }
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: nextChatText }];
        if (cmd === 'get_avatar_state') {
          return { state: 'idle', statusText: 'リンク済み', chat_title: 'フォールバック検証' };
        }
        if (cmd === 'synthesize_tts_stream') {
          streamCallCount += 1;
          if (mode === 'seq_mismatch') {
            eventListeners['tts-pcm-chunk']({
              payload: { stream_id: args.streamId, event_type: 'chunk', sample_rate: 48000, seq: 0, pcm_b64: tinyPcmB64 },
            });
            // seq=1 を飛ばして seq=2 を送出 → 欠落検知で cancel + WAV フォールバック
            eventListeners['tts-pcm-chunk']({
              payload: { stream_id: args.streamId, event_type: 'chunk', sample_rate: 48000, seq: 2, pcm_b64: tinyPcmB64 },
            });
            return { sample_rate: 48000, chunk_count: 2, total_pcm_bytes: 16, audio_duration_ms: 100, elapsed_ms: 50, skipped: false };
          }
          // slow RTFx (1000ms audio / 1500ms synth = 0.67 < 1.05)
          eventListeners['tts-pcm-chunk']({
            payload: { stream_id: args.streamId, event_type: 'chunk', sample_rate: 48000, seq: 0, pcm_b64: tinyPcmB64 },
          });
          eventListeners['tts-pcm-chunk']({
            payload: { stream_id: args.streamId, event_type: 'end', total_pcm_bytes: 96000 },
          });
          return { sample_rate: 48000, chunk_count: 1, total_pcm_bytes: 96000, audio_duration_ms: 1000, elapsed_ms: 1500, skipped: false };
        }
        if (cmd === 'synthesize_tts_audio') {
          return 'data:audio/wav;base64,UklGRg==';
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return { status: 'acquired', lease_id: 'fb-lease', expires_in_sec: 15, preempted: false, fallback_play: false };
        }
        if (cmd === 'watch_tts_playback_turn') return new Promise(() => {});
        if (cmd === 'release_tts_playback_turn') return true;
        if (cmd === 'cancel_speech_tts') return ['cancelled-req'];
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 1. seq 欠落 → worker cancel 送信＋一括 WAV フォールバックで再生されること
      nextChatText = 'シーケンス欠落のテストだよ。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(3500);

      expect(invokeMock).toHaveBeenCalledWith(
        'cancel_speech_tts',
        expect.objectContaining({ requestId: expect.any(String) })
      );
      expect(invokeMock).toHaveBeenCalledWith(
        'synthesize_tts_audio',
        expect.objectContaining({ engine: 'speech_cpp', text: 'シーケンス欠落のテストだよ。' })
      );
      expect(playedFallbackAudios.length).toBe(1);
      playedFallbackAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(50);

      // 2. RTFx 0.67 が 3 チャンク連続すると、4 チャンク目以降は自動的に一括 WAV 経路へ切り替わること
      mode = 'slow_rtfx';
      const streamCallsBefore = streamCallCount;
      nextChatText = '一文目の遅い発話です。二文目の遅い発話です。三文目の遅い発話です。四文目は一括へ切替です。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(3500);

      // 3 チャンク分のストリームで移動平均 RTFx < 1.05 を検知し、4 チャンク目は synthesize_tts_audio が呼ばれる
      expect(streamCallCount - streamCallsBefore).toBe(3);
      expect(invokeMock).toHaveBeenCalledWith(
        'synthesize_tts_audio',
        expect.objectContaining({ engine: 'speech_cpp', text: '四文目は一括へ切替です。' })
      );
    } finally {
      window.Audio = origAudio;
      window.AudioContext = origAudioContext;
      window.webkitAudioContext = origWebkitAudioContext;
    }
  });

  it('Issue #100: speech_cpp は感情タグを保持しつつ吹き出し表示から除去し、外部ブリッジはタグを全ストリップ、limit-danger や 0% OFF 時は感情枠を上書きしないこと', async () => {
    const origAudio = window.Audio;
    const playedAudios = [];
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
      pause() {}
    };

    try {
      // emotion_tags.js を window.MascotEmotionTags へロードした状態で起動
      window.eval(emotionTagsJs);
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: '感情演出検証',
        initialMessages: [{ role: 'assistant', text: '初期メッセージ' }],
      });
      let engineMode = 'speech_cpp';
      let emotionIntensity = 100;
      let usagePercent = 80;
      let nextChatText = '初期メッセージ';
      const origImpl = invokeMock.getMockImplementation();

      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_usage_limit') {
          return { percent: usagePercent, reset_text: 'リセット: 明日' };
        }
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                engine: engineMode,
                speech_model: 'irodori-tts-v5-mf:q8_0',
                speech_device: 'Vulkan1',
                endpoint_url: 'http://127.0.0.1:8080/tts',
                voice: 'secretary',
                caption: '',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
                emotion_expression_intensity: emotionIntensity,
              },
            },
            quotes: { touch_reactions: ['はーい！'], default_idle_quotes: ['待機中だよ！'] },
          };
        }
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: nextChatText }];
        if (cmd === 'get_avatar_state') {
          return { state: 'idle', statusText: 'リンク済み', chat_title: '感情演出検証' };
        }
        if (cmd === 'synthesize_tts_audio') {
          return 'data:audio/wav;base64,UklGRg==';
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return { status: 'acquired', lease_id: 'emo-lease-1', expires_in_sec: 15, preempted: false, fallback_play: false };
        }
        if (cmd === 'release_tts_playback_turn') return true;
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 1. speech_cpp + 強さ100%: [happy] が TTS へ保持され、吹き出し表示からは除去され、枠に感情色が点灯
      const avatarContainer = document.getElementById('avatar-container');
      const bubbleText = document.getElementById('mascot-bubble-text');
      nextChatText = '[happy] すごく嬉しいよ！';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(3500);

      expect(bubbleText.textContent).toBe('すごく嬉しいよ！');
      expect(invokeMock).toHaveBeenCalledWith(
        'synthesize_tts_audio',
        expect.objectContaining({ engine: 'speech_cpp', text: '[happy] すごく嬉しいよ！' })
      );
      expect(avatarContainer.dataset.emotionCategory).toBe('happy');
      expect(avatarContainer.style.borderColor).not.toBe('');

      playedAudios[0].listeners.ended();
      await vi.advanceTimersByTimeAsync(50);

      // 2. limit-danger（チャレンジ停止赤枠）中＋外部ブリッジ時はタグ全ストリップ＆赤枠保護（inline borderColor を上書きしない）
      engineMode = 'external';
      eventListeners['challenge-state-changed']({
        payload: { blocked: true, origin: 'automation', kind: 'captcha', reason: 'CAPTCHA検知' },
      });
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      nextChatText = '[surprised] びっくりしたよ！';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(3500);

      expect(invokeMock).toHaveBeenCalledWith(
        'synthesize_tts_audio',
        expect.objectContaining({ text: 'びっくりしたよ！' })
      );
      expect(avatarContainer.classList.contains('limit-danger')).toBe(true);
      expect(avatarContainer.style.borderColor).toBe('');

      playedAudios[1].listeners.ended();
      await vi.advanceTimersByTimeAsync(50);

      // 3. 強さ 0% (OFF) 設定時は limit-danger 解除後でも感情枠を付けない
      eventListeners['challenge-state-changed']({
        payload: { blocked: false, origin: '', kind: 'none', reason: '' },
      });
      avatarContainer.classList.remove('limit-danger');
      engineMode = 'speech_cpp';
      emotionIntensity = 0;
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      nextChatText = '[happy] オフ設定のテストだよ！';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(3500);
      expect(avatarContainer.style.borderColor).toBe('');
    } finally {
      window.Audio = origAudio;
      delete window.MascotEmotionTags;
    }
  });

  it('Issue #128 案4 Phase 1a: preview-emotion-expression は TTS・吹き出しを伴わずに表示プレビューし、感情符トグル OFF と強度 0% を反映すること', async () => {
    window.eval(emotionTagsJs);
    const { invokeMock, eventListeners } = bootMascotForChatTitle({
      initialChatTitle: '案4プレビュー検証',
      initialMessages: [{ role: 'assistant', text: '初期メッセージ' }],
    });
    try {
      await vi.advanceTimersByTimeAsync(2200);
      invokeMock.mockClear();

      const avatarContainer = document.getElementById('avatar-container');
      const lipsyncCanvas = document.getElementById('avatar-lipsync-canvas');
      const bubble = document.getElementById('mascot-bubble');

      // 1. happy プレビュー（感情符 ON / 強度 100%）→ TTS や吹き出しを起こさずに感情枠とキャンバスがアクティブ化
      expect(typeof eventListeners['preview-emotion-expression']).toBe('function');
      eventListeners['preview-emotion-expression']({
        payload: { category: 'happy', duration_ms: 1200, marks_enabled: true, intensity: 100 },
      });
      await vi.advanceTimersByTimeAsync(50);

      expect(avatarContainer.dataset.emotionCategory).toBe('happy');
      expect(avatarContainer.style.borderColor).not.toBe('');
      expect(lipsyncCanvas.classList.contains('is-active')).toBe(true);
      expect(bubble.classList.contains('visible')).toBe(false);
      expect(invokeMock).not.toHaveBeenCalledWith('synthesize_tts_audio', expect.anything());

      // 2. marks_enabled=false でも枠光・カテゴリ表示は維持されること
      eventListeners['preview-emotion-expression']({
        payload: { category: 'gentle', duration_ms: 1200, marks_enabled: false, intensity: 100 },
      });
      await vi.advanceTimersByTimeAsync(50);
      expect(avatarContainer.dataset.emotionCategory).toBe('gentle');
      expect(avatarContainer.style.borderColor).not.toBe('');

      // 3. intensity=0 では感情枠が付かないこと
      eventListeners['preview-emotion-expression']({
        payload: { category: 'surprised', duration_ms: 1200, marks_enabled: true, intensity: 0 },
      });
      await vi.advanceTimersByTimeAsync(50);
      expect(avatarContainer.style.borderColor).toBe('');

      // 4. neutral プレビューで速やかにクリーン復帰すること
      eventListeners['preview-emotion-expression']({
        payload: { category: 'neutral', duration_ms: 500, marks_enabled: true, intensity: 100 },
      });
      await vi.advanceTimersByTimeAsync(800);
      expect(avatarContainer.style.borderColor).toBe('');
    } finally {
      delete window.MascotEmotionTags;
    }
  });

  it('Issue #129 回帰: baseImg 描画不可時に目・口パーツだけを浮かさず、happy ベース切替直後も eye_close を重ねず、保存直後の pack 再読込完了を待つこと', async () => {
    window.eval(emotionTagsJs);
    const OrigImage = window.Image;
    let mockCloseBroken = true;
    let packCallCount = 0;
    let resolveDelayedPack = null;

    class MockLipsyncImage {
      constructor() {
        this.complete = false;
        this.naturalWidth = 0;
        this.naturalHeight = 0;
        this.width = 0;
        this.height = 0;
        this._src = '';
      }
      set src(val) {
        this._src = val;
        const isBroken = mockCloseBroken && String(val).includes('BROKEN_CLOSE');
        Promise.resolve().then(() => {
          this.complete = true;
          this.naturalWidth = isBroken ? 0 : 512;
          this.naturalHeight = isBroken ? 0 : 512;
          this.width = this.naturalWidth;
          this.height = this.naturalHeight;
          if (typeof this.onload === 'function') this.onload();
        });
      }
      get src() {
        return this._src;
      }
      decode() {
        return this.naturalWidth > 0 ? Promise.resolve() : Promise.reject(new Error('broken'));
      }
    }

    const drawnSrcs = [];
    const scaleCalls = [];
    const origProtoGetContext = window.HTMLCanvasElement.prototype.getContext;
    const fakeCtx = {
      clearRect: vi.fn(),
      save: vi.fn(),
      restore: vi.fn(),
      translate: vi.fn(),
      rotate: vi.fn(),
      scale: vi.fn((sx, sy) => scaleCalls.push([sx, sy])),
      drawImage: vi.fn((img) => {
        if (img && img.src) drawnSrcs.push(img.src);
      }),
      createRadialGradient: vi.fn(() => ({ addColorStop: vi.fn() })),
      createLinearGradient: vi.fn(() => ({ addColorStop: vi.fn() })),
      fillRect: vi.fn(),
      beginPath: vi.fn(),
      ellipse: vi.fn(),
      arc: vi.fn(),
      moveTo: vi.fn(),
      lineTo: vi.fn(),
      quadraticCurveTo: vi.fn(),
      bezierCurveTo: vi.fn(),
      closePath: vi.fn(),
      fill: vi.fn(),
      stroke: vi.fn(),
    };
    window.HTMLCanvasElement.prototype.getContext = () => fakeCtx;
    window.Image = MockLipsyncImage;

    try {
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: 'Issue129回帰',
        initialMessages: [{ role: 'assistant', text: '初期' }],
      });
      const origImpl = invokeMock.getMockImplementation();
      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_lipsync_pack') {
          packCallCount += 1;
          if (packCallCount === 1) {
            // 1回目: close.png が壊れて描画不可、eye_close.png は正常
            return {
              ready_mode: 'parts',
              close: 'data:image/png;base64,BROKEN_CLOSE',
              eye_close: 'data:image/png;base64,VALID_EYE_CLOSE',
              mouth_open: 'data:image/png;base64,VALID_MOUTH_OPEN',
              emotion_parts: {},
            };
          }
          // 2回目: settings-updated 経由の遅延リロード（close + emotion_happy_base ともに正常）
          return new Promise((resolve) => {
            resolveDelayedPack = () =>
              resolve({
                ready_mode: 'parts',
                close: 'data:image/png;base64,VALID_CLOSE',
                eye_close: 'data:image/png;base64,VALID_EYE_CLOSE',
                eye_half: 'data:image/png;base64,VALID_EYE_HALF',
                mouth_open: 'data:image/png;base64,VALID_MOUTH_OPEN',
                emotion_parts: {
                  emotion_happy_base: 'data:image/png;base64,VALID_HAPPY_BASE',
                },
              });
          });
        }
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(30);

      // 1. close.png が描画不可のとき、eye_close / mouth_open だけを透過キャンバスへ浮かせて描画しないこと
      drawnSrcs.length = 0;
      eventListeners['preview-emotion-expression']({
        payload: { category: 'happy', duration_ms: 500, marks_enabled: true, intensity: 100 },
      });
      await vi.advanceTimersByTimeAsync(120);
      expect(drawnSrcs.some((s) => s.includes('VALID_EYE_CLOSE'))).toBe(false);
      expect(drawnSrcs.some((s) => s.includes('VALID_MOUTH_OPEN'))).toBe(false);

      // 一度 neutral へ戻してクールダウン経過後に 2 回目の遷移を検証する
      eventListeners['preview-emotion-expression']({
        payload: { category: 'neutral', duration_ms: 500, marks_enabled: true, intensity: 100 },
      });
      await vi.advanceTimersByTimeAsync(1300);

      // 2. 保存直後の settings-updated (loadLipsyncPack 実行中) に preview を呼ぶと、新 pack 完了後に emotion_happy_base で描画されること
      mockCloseBroken = false;
      drawnSrcs.length = 0;
      scaleCalls.length = 0;
      eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(5);
      expect(typeof resolveDelayedPack).toBe('function');

      eventListeners['preview-emotion-expression']({
        payload: { category: 'happy', duration_ms: 1400, marks_enabled: true, intensity: 100 },
      });
      await vi.advanceTimersByTimeAsync(10);
      // まだ pack ロード中なので emotion_happy_base は未描画
      expect(drawnSrcs.some((s) => s.includes('VALID_HAPPY_BASE'))).toBe(false);

      // pack ロード完了 → 自動でプレビュー開始し、emotion_happy_base が描かれ、切替直後 (45〜90ms) も eye_close が重ならないこと
      resolveDelayedPack();
      await vi.advanceTimersByTimeAsync(350);
      expect(drawnSrcs.some((s) => s.includes('VALID_HAPPY_BASE'))).toBe(true);

      // emotion_happy_base 描画フレームに eye_close / eye_half が混入していないこと
      const firstHappyIdx = drawnSrcs.findIndex((s) => s.includes('VALID_HAPPY_BASE'));
      expect(firstHappyIdx).toBeGreaterThanOrEqual(0);
      const afterHappy = drawnSrcs.slice(firstHappyIdx);
      expect(afterHappy.some((s) => s.includes('VALID_EYE_CLOSE') || s.includes('VALID_EYE_HALF'))).toBe(false);

      // zoom 補間が effIntensity に応じて 1.00〜1.05 の間で滑らかに変化していること（開始直後から 1.05 固定スナップでないこと）
      expect(scaleCalls.length).toBeGreaterThan(0);
      expect(scaleCalls[0][0]).toBeLessThan(1.045);
      expect(Math.max(...scaleCalls.map(([sx]) => sx))).toBeGreaterThanOrEqual(1.045);

      // lipsync_demo=false（基本設定プレビュー）では mouth_open が描かれないこと
      expect(drawnSrcs.some((s) => s.includes('VALID_MOUTH_OPEN'))).toBe(false);

      // 3. lipsync_demo=true（STEP 2 実機確認）では冒頭 450ms は閉じ口、その後 mouth_open が描かれ、末尾 650ms は再び閉じ口へ戻ること
      await vi.advanceTimersByTimeAsync(2200);
      drawnSrcs.length = 0;
      eventListeners['preview-emotion-expression']({
        payload: { category: 'happy', duration_ms: 2600, marks_enabled: true, intensity: 100, lipsync_demo: true },
      });
      await vi.advanceTimersByTimeAsync(200);
      expect(drawnSrcs.some((s) => s.includes('VALID_HAPPY_BASE'))).toBe(true);
      expect(drawnSrcs.some((s) => s.includes('VALID_MOUTH_OPEN'))).toBe(false);

      await vi.advanceTimersByTimeAsync(900);
      expect(drawnSrcs.some((s) => s.includes('VALID_MOUTH_OPEN'))).toBe(true);

      await vi.advanceTimersByTimeAsync(1100);
      drawnSrcs.length = 0;
      await vi.advanceTimersByTimeAsync(200);
      expect(drawnSrcs.some((s) => s.includes('VALID_MOUTH_OPEN'))).toBe(false);
    } finally {
      window.HTMLCanvasElement.prototype.getContext = origProtoGetContext;
      window.Image = OrigImage;
      delete window.MascotEmotionTags;
    }
  });

  it('Issue #130: 同段落チャンクへの感情・TTS音声タグ引き継ぎ（改行・明示上書き・閉じタグ終了）と PCM ストリーミング実再生時刻への表情同期が機能すること', async () => {
    window.eval(emotionTagsJs);
    const OrigAudioCtx = window.AudioContext;
    const pcmChunkB64 = Buffer.from(new Int16Array(24000).buffer).toString('base64'); // 48kHz で 500ms

    const createdSources = [];
    class MockAudioContext {
      constructor() {
        this.state = 'running';
        this.currentTime = 0;
        this.destination = {};
      }
      resume() { return Promise.resolve(); }
      createGain() { return { gain: { value: 1 }, connect: vi.fn(), disconnect: vi.fn() }; }
      createBuffer(_ch, len, sr) {
        return { duration: len / sr, getChannelData: () => new Float32Array(len) };
      }
      createBufferSource() {
        const src = {
          buffer: null,
          onended: null,
          connect: vi.fn(),
          disconnect: vi.fn(),
          start: vi.fn(),
          stop: vi.fn(),
        };
        createdSources.push(src);
        return src;
      }
    }
    window.AudioContext = MockAudioContext;

    const synthTexts = [];
    let nextChatText = '初期メッセージ';
    try {
      const { invokeMock, eventListeners } = bootMascotForChatTitle({
        initialChatTitle: 'Issue130回帰',
        initialMessages: [{ role: 'assistant', text: '初期メッセージ' }],
      });
      const origImpl = invokeMock.getMockImplementation();
      invokeMock.mockImplementation(async (cmd, args) => {
        if (cmd === 'get_plugin_configs') {
          return {
            setting: {
              sound_enabled: false,
              bubble_display_duration_sec: 30,
              tts: {
                enabled: true,
                engine: 'speech_cpp',
                speech_model: 'irodori-tts-v5-mf:q8_0',
                volume: 80,
                timeout_sec: 30,
                coordination_enabled: true,
                emotion_expression_intensity: 100,
              },
            },
            quotes: {},
          };
        }
        if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: nextChatText }];
        if (cmd === 'get_avatar_state') {
          return { state: 'idle', statusText: 'リンク済み', chat_title: 'Issue130回帰' };
        }
        if (cmd === 'acquire_tts_playback_turn') {
          return { status: 'acquired', lease_id: 'lease-130', expires_in_sec: 15, preempted: false, fallback_play: false };
        }
        if (cmd === 'release_tts_playback_turn') return true;
        if (cmd === 'synthesize_tts_stream') {
          synthTexts.push(args.text);
          // 即座に 500ms 分の PCM チャンクと end を返す（先読み合成を再現）
          if (eventListeners['tts-pcm-chunk']) {
            eventListeners['tts-pcm-chunk']({
              payload: { stream_id: args.streamId, event_type: 'meta', sample_rate: 48000 },
            });
            eventListeners['tts-pcm-chunk']({
              payload: { stream_id: args.streamId, event_type: 'chunk', seq: 0, sample_rate: 48000, pcm_b64: pcmChunkB64 },
            });
            eventListeners['tts-pcm-chunk']({
              payload: { stream_id: args.streamId, event_type: 'end' },
            });
          }
          return { audio_duration_ms: 500, elapsed_ms: 100, skipped: false };
        }
        return origImpl(cmd, args);
      });

      await vi.advanceTimersByTimeAsync(2200);
      await eventListeners['settings-updated']();
      await vi.advanceTimersByTimeAsync(50);

      // 1. 同段落 2 文（[serious] 引き継ぎ）＋ 改行後の別段落（neutral リセット）
      const avatarContainer = document.getElementById('avatar-container');
      nextChatText = '[serious] もう一度いくよ。これは大事な確認だから、しっかり見てね。\n次の段落は通常に戻るよ。';
      document.getElementById('btn-refresh-all').click();
      await vi.advanceTimersByTimeAsync(2100);

      expect(synthTexts.length).toBe(3);
      expect(synthTexts[0]).toContain('[serious]');
      expect(synthTexts[1]).toContain('[serious]');
      expect(synthTexts[2]).not.toContain('[serious]');

      // 先読み合成が完了した直後（Chunk 1 再生開始時点）では Chunk 3 の neutral で上書きされず serious を維持していること
      expect(avatarContainer.dataset.emotionCategory).toBe('serious');

      // 再生完了時刻（Chunk 1: 500ms + 180ms + Chunk 2: 500ms + 180ms = 1360ms）経過後に Chunk 3 の neutral へ切り替わること
      await vi.advanceTimersByTimeAsync(1500);
      expect(avatarContainer.dataset.emotionCategory).toBe('neutral');

      // 全ソース完了してクリーンアップ
      createdSources.forEach((s) => { if (typeof s.onended === 'function') s.onended(); });
      await vi.advanceTimersByTimeAsync(50);
    } finally {
      window.AudioContext = OrigAudioCtx;
      delete window.MascotEmotionTags;
    }
  });

  it('Issue #131: gentle/sad は eyeHalfBias=0 でジト目にならず、感情ベース絵配置時は eyeHalfBias をスキップしつつ通常まばたきを維持する', () => {
    const emotionTagsCode = fs.readFileSync(path.resolve(__dirname, '../../src/emotion_tags.js'), 'utf-8');
    const mainCode = fs.readFileSync(path.resolve(__dirname, '../../src/main.js'), 'utf-8');
    try {
      new Function(emotionTagsCode)();
      const profiles = window.MascotEmotionTags.EMOTION_PROFILES;
      expect(profiles.gentle.eyeHalfBias).toBe(0);
      expect(profiles.sad.eyeHalfBias).toBe(0);
      // 感情ベース絵／感情目パーツ配置時の eyeHalfBias スキップガードと、直前の通常まばたき処理が存在すること
      expect(mainCode).toContain('if (lipsyncBlinkStartAt > 0)');
      expect(mainCode).toContain('const hasCustomFaceForHalf = Boolean(');
      expect(mainCode).toContain('if (!hasCustomFaceForHalf && intensity > 0 && (activeEmotionSpeaking || emotionPreviewActive) && prof && prof.eyeHalfBias > 0)');
    } finally {
      delete window.MascotEmotionTags;
    }
  });

  it('Issue #136 Phase 1: 待機状態でスレッド名が常時表示され、名前変更時のみ約1.2秒ハイライトし、null/前面時は非表示になること', async () => {
    const { eventListeners, state } = bootMascotForChatTitle({ initialChatTitle: null });

    await vi.advanceTimersByTimeAsync(150);
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    const badge = document.getElementById('avatar-thread-badge');
    const bubbleChat = document.getElementById('mascot-bubble-chat-name');
    const inputChat = document.getElementById('mascot-input-chat-name');
    expect(badge).toBeTruthy();

    // 1. chat_title が null のときは非表示
    expect(badge.classList.contains('hidden')).toBe(true);
    expect(badge.classList.contains('is-highlighted')).toBe(false);

    // 2. 初回同期（null -> スレッドA）では表示されるが光らない
    state.chatTitle = 'スレッドA';
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(badge.classList.contains('hidden')).toBe(false);
    expect(badge.textContent).toBe('スレッドA');
    expect(badge.title).toBe('スレッドA');
    expect(badge.classList.contains('is-highlighted')).toBe(false);
    // 既存の入力バー側チャット名表示も回帰しないこと
    expect(inputChat.textContent).toBe('スレッドA');

    // 3. 前の名前があり、別の名前に変わったときだけ約1.2秒ハイライトする
    const longTitle = 'とても長いスレッドタイトルで省略表示とtitle属性全文確認をするテストケース';
    state.chatTitle = longTitle;
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(badge.textContent).toBe(longTitle);
    expect(badge.title).toBe(longTitle);
    expect(badge.classList.contains('is-highlighted')).toBe(true);

    // 1200ms 経過後にハイライトが外れること
    await vi.advanceTimersByTimeAsync(1250);
    expect(badge.classList.contains('is-highlighted')).toBe(false);

    // 4. chat_title が null になったら非表示になり、null からの復帰では光らない
    state.chatTitle = null;
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(badge.classList.contains('hidden')).toBe(true);
    expect(badge.textContent).toBe('');
    expect(badge.hasAttribute('title')).toBe(false);

    state.chatTitle = '復帰後スレッド';
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(badge.classList.contains('hidden')).toBe(false);
    expect(badge.classList.contains('is-highlighted')).toBe(false);

    // 5. セッション画面が前面のときは重複表示せず、ハイライトもクリアされること
    eventListeners['session-visibility-changed']({ payload: true });
    expect(badge.classList.contains('hidden')).toBe(true);
    expect(badge.classList.contains('is-highlighted')).toBe(false);
    expect(inputChat.textContent).toBe('');
    expect(bubbleChat.classList.contains('hidden')).toBe(true);
  });

  it('Issue #136 Phase 2: バッジクリックで一覧ポップアップが開き、XSS安全な描画・isCurrent非通信クローズ・別スレッド切替・下書き保護・Escクローズが機能すること', async () => {
    const { invokeMock, state } = bootMascotForChatTitle({ initialChatTitle: '現在スレッド' });
    const switchCalls = [];
    let switchResponse = { success: true, method: 'click', id: 'thread-2', title: '切替先スレッド' };
    const xssTitle = '<img src=x onerror=alert(1)>悪意タイトル';
    const origImpl = invokeMock.getMockImplementation();
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'list_session_threads') {
        return {
          status: 'ok',
          threads: [
            { id: 'thread-1', title: '現在スレッド', isCurrent: true },
            { id: 'thread-2', title: xssTitle, isCurrent: false },
          ],
          currentTitle: '現在スレッド',
        };
      }
      if (cmd === 'switch_session_thread') {
        switchCalls.push(args);
        return switchResponse;
      }
      return origImpl ? origImpl(cmd, args) : {};
    });

    await vi.advanceTimersByTimeAsync(150);
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    const badge = document.getElementById('avatar-thread-badge');
    const popover = document.getElementById('mascot-thread-popover');
    const list = document.getElementById('mascot-thread-popover-list');
    const statusEl = document.getElementById('mascot-thread-popover-status');

    // 1. バッジクリックでポップアップが開き、XSS文字列がHTML解釈されずテキスト描画されること
    badge.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(popover.classList.contains('hidden')).toBe(false);
    expect(list.querySelectorAll('img').length).toBe(0);
    const items = list.querySelectorAll('button.mascot-thread-item');
    expect(items.length).toBe(2);
    expect(items[1].title).toBe(xssTitle);
    expect(items[1].textContent).toContain(xssTitle);

    // 2. isCurrent クリック時は switch_session_thread を呼ばず閉じること
    items[0].click();
    await vi.advanceTimersByTimeAsync(20);
    expect(switchCalls.length).toBe(0);
    expect(popover.classList.contains('hidden')).toBe(true);

    // 3. 再度開いて Esc キーで閉じること
    badge.click();
    await vi.advanceTimersByTimeAsync(50);
    expect(popover.classList.contains('hidden')).toBe(false);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(popover.classList.contains('hidden')).toBe(true);

    // 4. has_draft 失敗時はポップアップを閉じず案内を表示すること
    switchResponse = { success: false, reason: 'has_draft' };
    badge.click();
    await vi.advanceTimersByTimeAsync(50);
    list.querySelectorAll('button.mascot-thread-item')[1].click();
    await vi.advanceTimersByTimeAsync(50);
    expect(switchCalls.length).toBe(1);
    expect(switchCalls[0]).toEqual({ id: 'thread-2' });
    expect(popover.classList.contains('hidden')).toBe(false);
    expect(statusEl.textContent).toContain('未送信の下書き');

    // 5. 切替成功時はポップアップが閉じてタイトル更新＆ハイライトし、切替先過去ログを新着誤認しないこと
    switchResponse = { success: true, method: 'click', id: 'thread-2', title: '切替先スレッド' };
    list.querySelectorAll('button.mascot-thread-item')[1].click();
    await vi.advanceTimersByTimeAsync(50);
    expect(popover.classList.contains('hidden')).toBe(true);
    expect(badge.textContent).toBe('切替先スレッド');
    expect(badge.classList.contains('is-highlighted')).toBe(true);

    // 切替先スレッドの遷移中に空配列×2・質問DOM先行描画を挟んだ後に過去最新メッセージが返っても、吹き出し表示されないこと
    const mascotBubble = document.getElementById('mascot-bubble');
    mascotBubble.classList.add('hidden');
    state.messages = [];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    state.messages = [{ role: 'user', text: '過去の質問' }];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    state.messages = [
      { role: 'user', text: '過去の質問' },
      { role: 'assistant', text: '切替先スレッドの過去メッセージ' },
    ];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(mascotBubble.classList.contains('hidden')).toBe(true);

    // 切替後8秒以内にコードブロック等の遅延描画で過去メッセージ本文が変化しても、
    // ReferenceError を起こさずベースラインへ静かに吸収され、8秒経過後も吹き出し・未読バッジが誤点灯しないこと (Issue #139)
    const unreadBadge = document.getElementById('unread-badge');
    state.messages = [
      { role: 'user', text: '過去の質問' },
      { role: 'assistant', text: '切替先スレッドの過去メッセージ\nコードブロック遅延描画分' },
    ];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(50);
    expect(mascotBubble.classList.contains('hidden')).toBe(true);
    expect(unreadBadge.classList.contains('hidden')).toBe(true);

    // 8秒の保護ウィンドウ経過後に再ポーリングしても、吸収済みベースラインのため吹き出しも未読バッジも出ないこと
    await vi.advanceTimersByTimeAsync(9000);
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(2500);
    expect(mascotBubble.classList.contains('hidden')).toBe(true);
    expect(unreadBadge.classList.contains('hidden')).toBe(true);
  });

  it('Issue #145: 舞台参加中（stage-participation-changed）は単体吹き出し・未読バッジを抑止し、解除後も参加中の発言を再再生せず以降の新規発言のみ通常表示すること', async () => {
    const { eventListeners, state } = bootMascotForChatTitle({ initialChatTitle: 'テスト会話' });
    const mascotBubble = document.getElementById('mascot-bubble');
    const mascotBubbleText = document.getElementById('mascot-bubble-text');
    const unreadBadge = document.getElementById('unread-badge');

    // 初期ベースライン同期
    state.messages = [{ role: 'assistant', text: '初期メッセージ' }];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(150);
    mascotBubble.classList.add('hidden');

    // 1. 舞台参加イベント（active: true）受信
    expect(typeof eventListeners['stage-participation-changed']).toBe('function');
    eventListeners['stage-participation-changed']({
      payload: { active: true, lease_id: 'lease_test01', stage_name: 'AI on Stage' },
    });

    // 2. 舞台参加中に新しい応答が届いても単体吹き出し・未読バッジは一切出ないこと
    state.messages = [
      { role: 'assistant', text: '初期メッセージ' },
      { role: 'user', text: '舞台からのプロンプト' },
      { role: 'assistant', text: '舞台上での返答（単体では非表示にしたい）' },
    ];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(2500);
    expect(mascotBubble.classList.contains('hidden')).toBe(true);
    expect(unreadBadge.classList.contains('hidden')).toBe(true);

    // 3. 舞台退出イベント（active: false）受信後も、参加中の返答は再再生されないこと
    eventListeners['stage-participation-changed']({
      payload: { active: false, reason: 'stage_leave' },
    });
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(2500);
    expect(mascotBubble.classList.contains('hidden')).toBe(true);

    // 4. 退出後の通常会話での新規応答は正常に吹き出し表示されること
    state.messages = [
      ...state.messages,
      { role: 'user', text: 'おかえり' },
      { role: 'assistant', text: 'ただいま、デスクトップに戻ったよ！' },
    ];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(2500);
    expect(mascotBubble.classList.contains('hidden')).toBe(false);
    expect(mascotBubbleText.textContent).toContain('ただいま、デスクトップに戻ったよ！');
  });

  it('Issue #162: おやすみ時間帯判定の境界（日跨ぎ・start===end・不正値）と自動つぶやき抑止・直接タッチ許可が正しく機能すること', async () => {
    // 1. parseClockMinutes / isQuietHoursAt の純粋ロジック検証
    const src = fs.readFileSync(path.resolve(__dirname, '../../src/main.js'), 'utf-8');
    const startIdx = src.indexOf('function parseClockMinutes(');
    const endIdx = src.indexOf('function isWithinTimeRanges(');
    expect(startIdx).toBeGreaterThan(-1);
    expect(endIdx).toBeGreaterThan(startIdx);
    const helperCode = `${src.slice(startIdx, endIdx)}\nreturn { parseClockMinutes, isQuietHoursAt };`;
    const { isQuietHoursAt } = new Function(helperCode)();

    const at = (h, m) => new Date(2027, 0, 2, h, m, 0);
    // 日跨ぎ 22:00-07:00
    expect(isQuietHoursAt('22:00', '07:00', at(21, 59))).toBe(false);
    expect(isQuietHoursAt('22:00', '07:00', at(22, 0))).toBe(true);
    expect(isQuietHoursAt('22:00', '07:00', at(23, 30))).toBe(true);
    expect(isQuietHoursAt('22:00', '07:00', at(0, 0))).toBe(true);
    expect(isQuietHoursAt('22:00', '07:00', at(6, 59))).toBe(true);
    expect(isQuietHoursAt('22:00', '07:00', at(7, 0))).toBe(false);
    expect(isQuietHoursAt('22:00', '07:00', at(12, 0))).toBe(false);

    // 同日範囲 01:00-05:00
    expect(isQuietHoursAt('01:00', '05:00', at(0, 59))).toBe(false);
    expect(isQuietHoursAt('01:00', '05:00', at(1, 0))).toBe(true);
    expect(isQuietHoursAt('01:00', '05:00', at(4, 59))).toBe(true);
    expect(isQuietHoursAt('01:00', '05:00', at(5, 0))).toBe(false);

    // start === end は無効扱い (false)
    expect(isQuietHoursAt('00:00', '00:00', at(0, 0))).toBe(false);
    expect(isQuietHoursAt('22:00', '22:00', at(22, 0))).toBe(false);

    // 不正値は安全側 false
    expect(isQuietHoursAt('', '07:00', at(23, 0))).toBe(false);
    expect(isQuietHoursAt('25:00', '07:00', at(23, 0))).toBe(false);
    expect(isQuietHoursAt('22:99', '07:00', at(23, 0))).toBe(false);
    expect(isQuietHoursAt('invalid', '07:00', at(23, 0))).toBe(false);

    // 2. おやすみ時間帯 (23:30) における main.js 結合挙動:
    //    自動つぶやき・ライブつぶやき消費・自動ウェイクは抑止され、直接チャット返信は通常通り表示されること
    vi.setSystemTime(new Date(2027, 0, 2, 23, 30, 0));
    const { invokeMock, state } = bootMascotForChatTitle({ initialChatTitle: 'テスト会話' });
    const mascotBubble = document.getElementById('mascot-bubble');
    const mascotBubbleText = document.getElementById('mascot-bubble-text');

    state.messages = [
      { role: 'user', text: 'こんばんは' },
      { role: 'assistant', text: '初期メッセージ' },
    ];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(150);
    mascotBubble.classList.add('hidden');
    invokeMock.mockClear();

    // アイドル監視タイマーが進んでも、23:30（おやすみ時間帯）なので自動つぶやき・ライブウェイクは発火しない
    await vi.advanceTimersByTimeAsync(20000);
    expect(invokeMock).not.toHaveBeenCalledWith('send_live_quotes_wake', expect.anything());
    expect(invokeMock).not.toHaveBeenCalledWith('try_claim_monologue_bubble_turn', expect.anything());
    expect(mascotBubble.classList.contains('hidden')).toBe(true);

    // 一方、ユーザーとの直接チャット返信は 23:30 でも通常通り表示される
    state.messages = [
      ...state.messages,
      { role: 'user', text: '起きてる？' },
      { role: 'assistant', text: 'うん、直接の返信はちゃんと返すよ！' },
    ];
    document.getElementById('btn-refresh-all').click();
    await vi.advanceTimersByTimeAsync(2500);
    expect(mascotBubble.classList.contains('hidden')).toBe(false);
    expect(mascotBubbleText.textContent).toContain('うん、直接の返信はちゃんと返すよ！');
  });
});
