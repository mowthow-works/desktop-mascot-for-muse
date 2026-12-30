import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const bridgeCorePath = path.resolve(__dirname, '../../src-tauri/src/bridge_core.js');
const museAdapterPath = path.resolve(__dirname, '../../src-tauri/src/adapters/muse_adapter.js');
const bridgeScriptContent =
  fs.readFileSync(bridgeCorePath, 'utf-8') + '\n' + fs.readFileSync(museAdapterPath, 'utf-8');

describe('bridge_core.js + muse_adapter.js DOM Scraping & Guardrails Suite', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
    document.title = 'Muse AI';
    delete window.__MASCOT_BRIDGE__;
    delete window.__MASCOT_ADAPTER__;
    delete window.__MASCOT_STORE__;
    delete window.__MASCOT_SESSION_VISIBLE__;
    delete window.__MASCOT_EXTERNAL_LINK_HOOKED__;
    delete window.__MASCOT_REGISTER_ADAPTER__;
    delete window.__MUSE_BRIDGE__;
    delete window.__MUSE_STORE__;
    delete window.__MUSE_CACHED_LIMIT__;
    delete window.__MUSE_CACHED_AVATAR_NAME__;
    delete window.__MUSE_BLOB_STATE_MAP__;
    delete window.__MUSE_SESSION_VISIBLE__;
    delete window.__MUSE_FETCHING_LIMIT__;
    if (window.__MUSE_PASSIVE_WATCHER__) {
      clearInterval(window.__MUSE_PASSIVE_WATCHER__);
      delete window.__MUSE_PASSIVE_WATCHER__;
    }
    // Load bridge_core.js + adapters/muse_adapter.js into window
    const fn = new Function(bridgeScriptContent);
    fn();
  });

  afterEach(() => {
    if (window.__MUSE_PASSIVE_WATCHER__) {
      clearInterval(window.__MUSE_PASSIVE_WATCHER__);
      delete window.__MUSE_PASSIVE_WATCHER__;
    }
  });

  it('extractAvatarName: リンク済みの直前行からアバター名を正確に抽出する', () => {
    document.body.innerHTML = `
      <aside class="avatar-dock">
        <div>
          <video src="blob:https://muse.ai/1234"></video>
          <div>
            <span>ラッキー</span>
            <span>リンク済み</span>
          </div>
        </div>
      </aside>
    `;
    const el = document.querySelector('aside > div');
    // jsdom does not implement innerText layout line breaks automatically unless mocked or structured
    Object.defineProperty(el, 'innerText', {
      value: 'ラッキー\nリンク済み',
      configurable: true,
    });

    const name = window.__MUSE_BRIDGE__.extractAvatarName();
    expect(name).toBe('ラッキー');
  });

  it('getAvatarState (Issue #35, #42): チャット本文内のキーワードを誤検出せず、アバター周辺のステータスのみを検出する', async () => {
    document.body.innerHTML = `
      <div class="avatar-header">
        <video data-hatch-media-owner="avatar-layer" src=""></video>
        <span class="status-label">リンク済み</span>
      </div>
      <main>
        <div class="group/msg">
          <div class="prose">現在バッチ処理が動作中です。しばらく待機中になります。</div>
        </div>
      </main>
    `;

    const stateIdle = await window.__MUSE_BRIDGE__.getAvatarState();
    expect(stateIdle.state).toBe('idle');
    expect(stateIdle.statusText).toBe('リンク済み');

    // アバター下のステータスが「考え中...」に変化した場合
    document.querySelector('.status-label').textContent = '考え中...';
    const stateWorking = await window.__MUSE_BRIDGE__.getAvatarState();
    expect(stateWorking.state).toBe('working');
    expect(stateWorking.statusText).toBe('考え中...');

    // 「コードを作成中」に変化した場合
    document.querySelector('.status-label').textContent = 'コードを作成中';
    const stateMaking = await window.__MUSE_BRIDGE__.getAvatarState();
    expect(stateMaking.state).toBe('making_something');
    expect(stateMaking.statusText).toBe('コードを作成中');
  });

  it('getMessages (Issue #32): 選択肢ボタンを抽出し、システムボタン（コピー・評価等）を除外し、本文末尾の重複を除去する', async () => {
    document.body.innerHTML = `
      <main>
        <div class="group/msg" id="msg-1">
          <span class="sr-only">自分:</span>
          <div class="prose">どの案がいいかな？</div>
        </div>
        <div class="group/msg" id="msg-2">
          <span class="sr-only">アシスタントメッセージ:</span>
          <div class="prose">2つのプランを用意しました！どちらにしますか？A案で進めるB案で進める</div>
          <div class="actions">
            <button aria-label="コピー">コピー</button>
            <button aria-label="いいね">Good</button>
            <button class="suggestion-chip">A案で進める</button>
            <button class="suggestion-chip">B案で進める</button>
          </div>
        </div>
        <textarea placeholder="メッセージを入力"></textarea>
      </main>
    `;

    // Configure innerText for jsdom
    const msg1Prose = document.querySelector('#msg-1 .prose');
    Object.defineProperty(msg1Prose, 'innerText', { value: 'どの案がいいかな？', configurable: true });
    const msg2Prose = document.querySelector('#msg-2 .prose');
    Object.defineProperty(msg2Prose, 'innerText', {
      value: '2つのプランを用意しました！どちらにしますか？\nA案で進める\nB案で進める',
      configurable: true,
    });

    const messages = await window.__MUSE_BRIDGE__.getMessages(5);
    expect(messages).toHaveLength(2);
    expect(messages[0]).toEqual({
      role: 'user',
      text: 'どの案がいいかな？',
    });
    expect(messages[1]).toEqual({
      role: 'assistant',
      text: '2つのプランを用意しました！どちらにしますか？',
      options: ['A案で進める', 'B案で進める'],
    });
  });

  it('fetchUsageLimit (Issue #33, #43): 使用済み%またはプログレスバーから残り%を正確に算出する', async () => {
    document.body.innerHTML = `
      <div role="dialog">
        <span class="text-body text-text-primary">Proプラン</span>
        <div role="progressbar" aria-valuenow="35"></div>
        <p>35% 使用済み</p>
        <p>1週間の上限は11月14日にリセットされます</p>
      </div>
    `;
    Object.defineProperty(document.body, 'innerText', {
      value: 'Proプラン\n35% 使用済み\n1週間の上限は11月14日にリセットされます',
      configurable: true,
    });

    const limit = await window.__MUSE_BRIDGE__.fetchUsageLimit(true);
    expect(limit.plan_name).toBe('Proプラン');
    expect(limit.used_percent).toBe(35);
    expect(limit.remaining_percent).toBe(65);
    expect(limit.reset_text).toBe('1週間の上限は11月14日にリセットされます');
  });

  it('fetchUsageLimit (Issue #34): AI回答生成中（停止ボタン存在時）は自動画面遷移を行わずフォールバックまたはキャッシュを返す', async () => {
    window.__MUSE_CACHED_LIMIT__ = {
      plan_name: '無料プラン',
      used_percent: 20,
      remaining_percent: 80,
      reset_text: 'キャッシュ済みリセット日',
    };

    let settingsClicked = false;
    document.body.innerHTML = `
      <button aria-label="設定" id="btn-settings">設定</button>
      <button aria-label="回答を停止">停止</button>
    `;
    Object.defineProperty(document.body, 'innerText', { value: '', configurable: true });
    document.getElementById('btn-settings').addEventListener('click', () => {
      settingsClicked = true;
    });

    // passiveOnly = false で呼んでも、停止ボタンがあるためクリック遷移しないこと
    const res = await window.__MUSE_BRIDGE__.fetchUsageLimit(false);
    expect(settingsClicked).toBe(false);
    expect(res.remaining_percent).toBe(80);
  });

  it('checkChatReady (Issue #46): URL正規化比較と入力欄の有効状態を判定する', async () => {
    document.body.innerHTML = `<textarea placeholder="メッセージを入力"></textarea>`;
    const currentHref = window.location.href;

    const readySame = await window.__MUSE_BRIDGE__.checkChatReady(currentHref + '/?__pwa=1#hash');
    expect(readySame.ready).toBe(true);
    expect(readySame.urlMatched).toBe(true);

    const readyDiff = await window.__MUSE_BRIDGE__.checkChatReady('https://muse.ai/chat/other-thread-999');
    expect(readyDiff.ready).toBe(true);
    expect(readyDiff.urlMatched).toBe(false);
  });

  it('fetchUsageLimit (Issue #49): 設定クリック後に非同期でモーダル・一般タブ・利用枠DOMが遅延描画される場合でもポーリング待機で確実に取得しモーダルを閉じる', async () => {
    let settingsClicked = false;
    let generalTabClicked = false;
    let modalClosed = false;

    document.body.innerHTML = `
      <main>
        <button title="設定" id="btn-settings">⚙️</button>
        <textarea placeholder="メッセージを入力"></textarea>
      </main>
      <div id="modal-root"></div>
    `;

    const settingsBtn = document.getElementById('btn-settings');
    settingsBtn.addEventListener('click', () => {
      if (settingsClicked) return;
      settingsClicked = true;
      // 60ms 後にモーダルと「一般」タブが非同期出現
      setTimeout(() => {
        const modalRoot = document.getElementById('modal-root');
        modalRoot.innerHTML = `
          <div role="dialog" id="settings-dialog">
            <button role="tab" id="tab-general">一般</button>
            <button aria-label="閉じる" id="btn-close-modal">×</button>
            <div id="tab-panel">読み込み中...</div>
          </div>
        `;
        const tabGeneral = document.getElementById('tab-general');
        tabGeneral.addEventListener('click', () => {
          if (generalTabClicked) return;
          generalTabClicked = true;
          // タブクリックからさらに 120ms 後に API レスポンスによる利用枠が非同期描画
          setTimeout(() => {
            const panel = document.getElementById('tab-panel');
            if (panel) {
              panel.innerHTML = `
                <span class="text-body text-text-primary">無料プラン</span>
                <div><span>42%</span> <span>使用済み</span></div>
                <p>1週間の上限は11月20日にリセットされます</p>
              `;
            }
          }, 120);
        });

        const closeBtn = document.getElementById('btn-close-modal');
        closeBtn.addEventListener('click', () => {
          modalClosed = true;
        });
      }, 60);
    });

    const res = await window.__MUSE_BRIDGE__.fetchUsageLimit(false, {
      pollIntervalMs: 30,
      maxTabWaitMs: 500,
      maxLimitWaitMs: 1000,
      closeWaitMs: 20,
      navWaitMs: 20,
    });

    expect(settingsClicked).toBe(true);
    expect(generalTabClicked).toBe(true);
    expect(modalClosed).toBe(true);
    expect(res.plan_name).toBe('無料プラン');
    expect(res.used_percent).toBe(42);
    expect(res.remaining_percent).toBe(58);
    expect(res.reset_text).toBe('1週間の上限は11月20日にリセットされます');
    expect(window.__MUSE_CACHED_LIMIT__).toEqual(res);
  });

  it('scanDomForLimit (Issue #49): プログレスバーのstyle幅や分割ノードから利用枠を正確に抽出する', () => {
    document.body.innerHTML = `
      <div role="dialog">
        <span class="plan-badge">Free Plan</span>
        <div class="progress-track">
          <div class="progress-fill" style="width: 28%;"></div>
        </div>
        <div>残り 72%</div>
        <div>リセット: 11月21日</div>
      </div>
    `;

    const res = window.__MUSE_BRIDGE__.scanDomForLimit();
    expect(res).not.toBeNull();
    expect(res.plan_name).toBe('Free Plan');
    expect(res.remaining_percent).toBe(72);
    expect(res.used_percent).toBe(28);
    expect(res.reset_text).toBe('リセット: 11月21日');
  });

  it('fetchUsageLimit (Issue #49 ガードレール): 既に設定ダイアログが開いている状態では値を読み取るのみで絶対に勝手に閉じない', async () => {
    let closeClicked = false;
    let escapeDispatched = false;

    document.body.innerHTML = `
      <div role="dialog" id="user-opened-dialog">
        <button aria-label="閉じる" id="btn-close-dialog">×</button>
        <div id="dialog-content">設定メニュー表示中...</div>
      </div>
    `;

    document.getElementById('btn-close-dialog').addEventListener('click', () => {
      closeClicked = true;
    });
    const onKeyDown = (e) => {
      if (e.key === 'Escape') escapeDispatched = true;
    };
    document.addEventListener('keydown', onKeyDown);

    // 50ms 後にユーザーが一般タブを開いて利用枠が描画されたケース
    setTimeout(() => {
      const content = document.getElementById('dialog-content');
      if (content) {
        content.innerHTML = `<p>25% 使用済み</p>`;
      }
    }, 50);

    const res = await window.__MUSE_BRIDGE__.fetchUsageLimit(false, {
      pollIntervalMs: 25,
      maxTabWaitMs: 300,
    });

    document.removeEventListener('keydown', onKeyDown);

    expect(res.used_percent).toBe(25);
    expect(res.remaining_percent).toBe(75);
    expect(closeClicked).toBe(false);
    expect(escapeDispatched).toBe(false);
  });

  it('fetchUsageLimit (Issue #49 ガードレール): バックグラウンドポーリング中にセッション画面が表示された場合、即座に中断してモーダルを勝手に閉じない', async () => {
    let settingsClicked = false;
    let closeClicked = false;
    let escapeDispatched = false;

    document.body.innerHTML = `
      <main>
        <button aria-label="設定" id="btn-settings">⚙️</button>
        <textarea placeholder="メッセージを入力"></textarea>
      </main>
      <div id="modal-root"></div>
    `;

    document.getElementById('btn-settings').addEventListener('click', () => {
      settingsClicked = true;
      document.getElementById('modal-root').innerHTML = `
        <div role="dialog">
          <button aria-label="閉じる" id="btn-close-modal">×</button>
          <div id="tab-panel">読み込み中...</div>
        </div>
      `;
      document.getElementById('btn-close-modal').addEventListener('click', () => {
        closeClicked = true;
      });
      // ポーリング途中の 40ms 後にユーザーがセッション画面を開いた（__MUSE_SESSION_VISIBLE__ = true）
      setTimeout(() => {
        window.__MUSE_SESSION_VISIBLE__ = true;
      }, 40);
    });

    const onKeyDown = (e) => {
      if (e.key === 'Escape') escapeDispatched = true;
    };
    document.addEventListener('keydown', onKeyDown);

    await window.__MUSE_BRIDGE__.fetchUsageLimit(false, {
      pollIntervalMs: 25,
      maxTabWaitMs: 300,
      maxLimitWaitMs: 300,
    });

    document.removeEventListener('keydown', onKeyDown);

    expect(settingsClicked).toBe(true);
    expect(closeClicked).toBe(false);
    expect(escapeDispatched).toBe(false);
  });

  it('inspectReloadSafety (Issue #52): 生成中（停止ボタン）および未送信下書きの有無を正確に判定する', () => {
    document.body.innerHTML = `
      <main>
        <textarea placeholder="メッセージを入力"></textarea>
      </main>
    `;
    const ta = document.querySelector('textarea');

    // 1. 何も入力されておらず停止ボタンも無い場合
    let safety = window.__MUSE_BRIDGE__.inspectReloadSafety();
    expect(safety.isGenerating).toBe(false);
    expect(safety.hasDraft).toBe(false);
    expect(safety.draftLength).toBe(0);

    // 2. 空白のみの場合は下書きなし扱い
    ta.value = '   \n  ';
    safety = window.__MUSE_BRIDGE__.inspectReloadSafety();
    expect(safety.hasDraft).toBe(false);

    // 3. 未送信の下書きがある場合
    ta.value = 'まだ送っていない質問';
    safety = window.__MUSE_BRIDGE__.inspectReloadSafety();
    expect(safety.hasDraft).toBe(true);
    expect(safety.draftLength).toBe(10);

    // 4. 下書きを消して停止ボタンが現れた場合（回答生成中）
    ta.value = '';
    const stopBtn = document.createElement('button');
    stopBtn.setAttribute('aria-label', '回答の生成を停止');
    document.querySelector('main').appendChild(stopBtn);
    safety = window.__MUSE_BRIDGE__.inspectReloadSafety();
    expect(safety.isGenerating).toBe(true);
    expect(safety.hasDraft).toBe(false);
  });

  it('外部リンククリックおよび window.open を検知して __MUSE_OPEN_URL__ タイトル通知を発行する (Issue #54)', () => {
    document.title = 'Muse AI - Session';
    document.body.innerHTML = `
      <main>
        <a id="ext-link" href="https://example.com/docs" target="_blank"><span>外部リンク</span></a>
        <a id="int-link" href="https://muse.ai/thread/abc">内部リンク</a>
        <a id="oauth-link" href="https://accounts.google.com/o/oauth2/auth">Googleログイン</a>
      </main>
    `;

    // 内部リンクはフックしない
    const intEvent = new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 });
    document.getElementById('int-link').dispatchEvent(intEvent);
    expect(intEvent.defaultPrevented).toBe(false);
    expect(document.title).toBe('Muse AI - Session');

    // OAuthリンクもフックしない
    const oauthEvent = new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 });
    document.getElementById('oauth-link').dispatchEvent(oauthEvent);
    expect(oauthEvent.defaultPrevented).toBe(false);
    expect(document.title).toBe('Muse AI - Session');

    // 外部リンク（子要素 <span> クリック）はフックして __MUSE_OPEN_URL__ を設定する
    const extSpan = document.querySelector('#ext-link span');
    const extEvent = new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 });
    extSpan.dispatchEvent(extEvent);
    expect(extEvent.defaultPrevented).toBe(true);
    expect(document.title).toBe('__MASCOT_OPEN_URL__:https://example.com/docs');

    // window.open でも外部URLなら __MUSE_OPEN_URL__ を設定して null を返す
    document.title = 'Muse AI - Session';
    const opened = window.open('https://github.com/mowthow-works', '_blank');
    expect(opened).toBeNull();
    expect(document.title).toBe('__MASCOT_OPEN_URL__:https://github.com/mowthow-works');
  });

  it('getAvatarState (Issue #57): アバター親要素フォールバックでアバター名（ラッキー等）を statusText に誤抽出しない', async () => {
    document.body.innerHTML = `
      <aside class="avatar-dock">
        <div id="avatar-box">
          <video src="blob:https://muse.ai/avatar-1"></video>
          <div>52%</div>
          <div>ラッキー</div>
        </div>
      </aside>
    `;
    const box = document.getElementById('avatar-box');
    Object.defineProperty(box, 'innerText', {
      value: '52%\nラッキー',
      configurable: true,
    });
    const video = document.querySelector('video');
    video.__reactProps$test = { avatarState: 'working' };

    const res = await window.__MUSE_BRIDGE__.getAvatarState();
    expect(res.state).toBe('working');
    expect(res.statusText).toBe('');
  });

  it('getAvatarState (Issue #58): 親要素フォールバックで main チャット欄を含む上位要素のチャット本文を誤抽出しない', async () => {
    document.body.innerHTML = `
      <div id="layout-root">
        <div id="avatar-wrap">
          <div id="avatar-box">
            <video src="blob:https://muse.ai/avatar-2"></video>
            <div>ラッキー</div>
          </div>
        </div>
        <main>
          <div class="group/msg">
            <div class="prose">- リフォームとのダブリ：なしと確認</div>
          </div>
        </main>
      </div>
    `;
    const layoutRoot = document.getElementById('layout-root');
    Object.defineProperty(layoutRoot, 'innerText', {
      value: 'ラッキー\n- リフォームとのダブリ：なしと確認',
      configurable: true,
    });
    const video = document.querySelector('video');
    video.__reactProps$test = { avatarState: 'working' };

    const res = await window.__MUSE_BRIDGE__.getAvatarState();
    expect(res.state).toBe('working');
    expect(res.statusText).toBe('');
  });

  it('fetchUsageLimit / inspectReloadSafety (Issue #63): Desktop 等の部分一致や無効な停止ボタンを生成中と誤検出しない', async () => {
    let settingsClicked = false;
    document.body.innerHTML = `
      <button aria-label="Desktop mode">Desktop</button>
      <button aria-label="Stop generating" disabled>Stop</button>
      <button aria-label="Stop response" style="display: none">Stop</button>
      <button aria-label="設定" id="btn-settings">設定</button>
    `;
    Object.defineProperty(document.body, 'innerText', { value: '', configurable: true });
    document.getElementById('btn-settings').addEventListener('click', () => {
      settingsClicked = true;
      const dlg = document.createElement('div');
      dlg.setAttribute('role', 'dialog');
      dlg.innerHTML = '<div role="progressbar" aria-valuenow="25"></div><span>25% 使用済み</span>';
      document.body.appendChild(dlg);
      Object.defineProperty(document.body, 'innerText', { value: '25% 使用済み', configurable: true });
    });

    const safety = window.__MUSE_BRIDGE__.inspectReloadSafety();
    expect(safety.isGenerating).toBe(false);

    const res = await window.__MUSE_BRIDGE__.fetchUsageLimit(false, {
      pollIntervalMs: 10,
      maxTabWaitMs: 50,
      maxLimitWaitMs: 50,
      closeWaitMs: 10,
      navWaitMs: 10,
    });
    expect(settingsClicked).toBe(true);
    expect(res.used_percent).toBe(25);
    expect(res.remaining_percent).toBe(75);
  });

  it('fetchUsageLimit (Issue #63): 2段階メニュー（設定ボタン → ポップオーバー内「設定」 → 設定モーダル）を辿って利用枠を取得する', async () => {
    document.body.innerHTML = `<button aria-label="設定" id="btn-settings">設定</button>`;
    Object.defineProperty(document.body, 'innerText', { value: '', configurable: true });

    let subSettingsClicked = false;
    document.getElementById('btn-settings').addEventListener('click', () => {
      const popover = document.createElement('div');
      popover.setAttribute('role', 'dialog');
      popover.id = 'popover-menu';
      popover.innerHTML = `
        <button>キーボードショートカット</button>
        <button>アプリをダウンロード</button>
        <button>問題を報告</button>
        <button id="btn-sub-settings">設定</button>
      `;
      document.body.appendChild(popover);

      document.getElementById('btn-sub-settings').addEventListener('click', () => {
        subSettingsClicked = true;
        popover.remove();
        const modal = document.createElement('div');
        modal.setAttribute('role', 'dialog');
        modal.innerHTML = `
          <button role="tab" id="tab-general">一般</button>
          <button aria-label="閉じる" id="btn-close">×</button>
        `;
        document.body.appendChild(modal);
        document.getElementById('tab-general').addEventListener('click', () => {
          const content = document.createElement('div');
          content.innerHTML = '<div role="progressbar" aria-valuenow="21"></div><span>21% 使用済み</span>';
          modal.appendChild(content);
          Object.defineProperty(document.body, 'innerText', { value: '21% 使用済み', configurable: true });
        });
        document.getElementById('btn-close').addEventListener('click', () => modal.remove());
      });
    });

    const res = await window.__MUSE_BRIDGE__.fetchUsageLimit(false, {
      pollIntervalMs: 10,
      maxTabWaitMs: 80,
      maxLimitWaitMs: 80,
      closeWaitMs: 10,
      navWaitMs: 10,
    });
    expect(subSettingsClicked).toBe(true);
    expect(res.used_percent).toBe(21);
    expect(res.remaining_percent).toBe(79);
  });

  it('fetchUsageLimit (Issue #67): role="dialog"無しのポップオーバーや「設定Ctrl+,」表記の2段階メニューにも対応する', async () => {
    document.body.innerHTML = `<button aria-label="設定" id="btn-settings">設定</button>`;
    Object.defineProperty(document.body, 'innerText', { value: '', configurable: true });

    let subSettingsClicked = false;
    document.getElementById('btn-settings').addEventListener('click', () => {
      const popover = document.createElement('div');
      popover.className = 'popover-content';
      popover.innerHTML = `
        <button>キーボードショートカット<span>Ctrl+/</span></button>
        <button>アプリをダウンロード</button>
        <button>問題を報告</button>
        <button id="btn-sub-settings">設定<span>Ctrl+,</span></button>
      `;
      document.body.appendChild(popover);

      document.getElementById('btn-sub-settings').addEventListener('click', () => {
        subSettingsClicked = true;
        popover.remove();
        const modal = document.createElement('div');
        modal.setAttribute('role', 'dialog');
        modal.innerHTML = `
          <button role="tab" id="tab-general">一般</button>
          <button aria-label="閉じる" id="btn-close">×</button>
        `;
        document.body.appendChild(modal);
        document.getElementById('tab-general').addEventListener('click', () => {
          const content = document.createElement('div');
          content.innerHTML = '<div role="progressbar" aria-valuenow="29"></div><span>29% 使用済み</span>';
          modal.appendChild(content);
          Object.defineProperty(document.body, 'innerText', { value: '29% 使用済み', configurable: true });
        });
        document.getElementById('btn-close').addEventListener('click', () => modal.remove());
      });
    });

    const res = await window.__MUSE_BRIDGE__.fetchUsageLimit(false, {
      pollIntervalMs: 10,
      maxTabWaitMs: 80,
      maxLimitWaitMs: 80,
      closeWaitMs: 10,
      navWaitMs: 10,
    });
    expect(subSettingsClicked).toBe(true);
    expect(res.used_percent).toBe(29);
    expect(res.remaining_percent).toBe(71);
  });

  it('scanDomForLimit / fetchUsageLimit (Issue #71): チャット本文や設定外プログレスバーを誤抽出せず設定モーダルから正しく取得する', async () => {
    let settingsClicked = false;
    document.body.innerHTML = `
      <main>
        <div class="group/msg">
          <div class="prose">
            <p>現在の表示では 93%使用済み（残り 7%）になっています。</p>
            <p>リセット → 残量は 99% が正解</p>
            <div role="progressbar" aria-valuenow="93"></div>
          </div>
        </div>
        <div class="upload-progress" role="progressbar" aria-valuenow="93"></div>
        <button aria-label="設定" id="btn-settings">設定</button>
        <textarea placeholder="メッセージを入力"></textarea>
      </main>
    `;
    Object.defineProperty(document.body, 'innerText', {
      value: '93%使用済み\n残り 7%\nリセット → 残量は 99% が正解',
      configurable: true,
    });

    // チャット画面の段階では設定外 DOM を一切拾わず null を返すこと
    expect(window.__MUSE_BRIDGE__.scanDomForLimit()).toBeNull();

    document.getElementById('btn-settings').addEventListener('click', () => {
      settingsClicked = true;
      const modal = document.createElement('div');
      modal.setAttribute('role', 'dialog');
      modal.innerHTML = `
        <button role="tab" id="tab-general">一般</button>
        <button aria-label="閉じる" id="btn-close">×</button>
      `;
      document.body.appendChild(modal);
      document.getElementById('tab-general').addEventListener('click', () => {
        const panel = document.createElement('div');
        panel.innerHTML = `
          <span class="text-body text-text-primary">無料プラン</span>
          <div>1%使用済み</div>
          <div>1週間の上限は11月28日にリセットされます</div>
        `;
        modal.appendChild(panel);
      });
      document.getElementById('btn-close').addEventListener('click', () => modal.remove());
    });

    const res = await window.__MUSE_BRIDGE__.fetchUsageLimit(false, {
      pollIntervalMs: 10,
      maxTabWaitMs: 80,
      maxLimitWaitMs: 80,
      closeWaitMs: 10,
      navWaitMs: 10,
    });
    expect(settingsClicked).toBe(true);
    expect(res.plan_name).toBe('無料プラン');
    expect(res.used_percent).toBe(1);
    expect(res.remaining_percent).toBe(99);
    expect(res.reset_text).toBe('1週間の上限は11月28日にリセットされます');
  });

  it('scanDomForLimit (Issue #71): 明示テキストをプログレスバーより優先し、フォールバック時は親要素のラベルを正しく判定する', () => {
    // 1. ダイアログ内に明示テキストと別値のプログレスバーが共存する場合、明示テキストを優先
    document.body.innerHTML = `
      <div role="dialog">
        <span class="text-body text-text-primary">無料プラン</span>
        <div role="progressbar" aria-valuenow="7"></div>
        <div>1%使用済み</div>
        <div>1週間の上限は11月28日にリセットされます</div>
      </div>
    `;
    const explicitRes = window.__MUSE_BRIDGE__.scanDomForLimit();
    expect(explicitRes).not.toBeNull();
    expect(explicitRes.used_percent).toBe(1);
    expect(explicitRes.remaining_percent).toBe(99);

    // 2. 明示テキストが無い場合はプログレスバーへフォールバックし、bar自身ではなく親要素の「残り」を判定する
    document.body.innerHTML = `
      <div role="dialog">
        <span class="text-body text-text-primary">無料プラン</span>
        <div class="usage-box">
          <span>残り</span>
          <div role="progressbar" aria-valuenow="99"></div>
        </div>
      </div>
    `;
    const fallbackRes = window.__MUSE_BRIDGE__.scanDomForLimit();
    expect(fallbackRes).not.toBeNull();
    expect(fallbackRes.remaining_percent).toBe(99);
    expect(fallbackRes.used_percent).toBe(1);
  });

  it('fetchUsageLimit (Issue #71): ダイアログ外の「閉じる」ボタンをダイアログ開状態と誤判定しない', async () => {
    let settingsClicked = false;
    document.body.innerHTML = `
      <aside>
        <button aria-label="閉じる" id="btn-sidebar-close">×</button>
      </aside>
      <main>
        <button aria-label="設定" id="btn-settings">設定</button>
        <textarea placeholder="メッセージを入力"></textarea>
      </main>
    `;

    document.getElementById('btn-settings').addEventListener('click', () => {
      settingsClicked = true;
      const modal = document.createElement('div');
      modal.setAttribute('role', 'dialog');
      modal.innerHTML = `
        <button role="tab" id="tab-general">一般</button>
        <button aria-label="閉じる" id="btn-close">×</button>
      `;
      document.body.appendChild(modal);
      document.getElementById('tab-general').addEventListener('click', () => {
        const panel = document.createElement('div');
        panel.innerHTML = `
          <span class="text-body text-text-primary">無料プラン</span>
          <div>1%使用済み</div>
          <div>1週間の上限は11月28日にリセットされます</div>
        `;
        modal.appendChild(panel);
      });
      document.getElementById('btn-close').addEventListener('click', () => modal.remove());
    });

    const safety = window.__MUSE_BRIDGE__.inspectReloadSafety();
    expect(safety.isDialogOpen).toBe(false);

    const res = await window.__MUSE_BRIDGE__.fetchUsageLimit(false, {
      pollIntervalMs: 10,
      maxTabWaitMs: 80,
      maxLimitWaitMs: 80,
      closeWaitMs: 10,
      navWaitMs: 10,
    });
    expect(settingsClicked).toBe(true);
    expect(res.used_percent).toBe(1);
    expect(res.remaining_percent).toBe(99);
    expect(window.__MUSE_LAST_LIMIT_TRACE__).not.toContain('dialog_open_fallback');
  });

  it('getAvatarState (Issue #77): サイドバーの履歴スレッドタイトルや離れた位置の要素をステータス誤抽出せず、アバター直下の正規ステータスのみ抽出する', async () => {
    document.body.innerHTML = `
      <aside>
        <div class="sidebar-avatar-box">
          <video data-hatch-media-owner="avatar-layer" src=""></video>
          <div>ラッキー</div>
        </div>
        <nav>
          <ul>
            <li role="listitem"><a href="/thread/1"><span>M5Stack エミュレータ作成の冒険</span></a></li>
            <li role="listitem"><a href="/thread/2"><span>エラー調査と確認メモ</span></a></li>
          </ul>
        </nav>
        <div class="far-away-status">コードを作成中</div>
      </aside>
    `;

    // 1. サイドバー履歴に「作成」「調査」「確認」が入っていても誤抽出せず idle のまま
    const resIdle = await window.__MUSE_BRIDGE__.getAvatarState();
    expect(resIdle.state).toBe('idle');
    expect(resIdle.statusText).toBe('');

    // 2. 幾何学的位置が離れている要素（アバター下端から 300px 離れた場所）は除外し、アバター直下のみ抽出する
    const video = document.querySelector('video');
    const farEl = document.querySelector('.far-away-status');
    const avatarBox = document.querySelector('.sidebar-avatar-box');
    const realStatus = document.createElement('span');
    realStatus.className = 'real-status';
    realStatus.textContent = '作業中';
    avatarBox.appendChild(realStatus);

    video.getBoundingClientRect = () => ({ left: 20, top: 20, right: 140, bottom: 140, width: 120, height: 120 });
    farEl.getBoundingClientRect = () => ({ left: 20, top: 450, right: 140, bottom: 470, width: 120, height: 20 });
    realStatus.getBoundingClientRect = () => ({ left: 40, top: 150, right: 120, bottom: 170, width: 80, height: 20 });

    const resWorking = await window.__MUSE_BRIDGE__.getAvatarState();
    expect(resWorking.state).toBe('working');
    expect(resWorking.statusText).toBe('作業中');
  });

  it('installExternalLinkInterceptor (Issue #85): facebook.com/aymh/redirect-cycle や auth.meta.com では外部ブラウザを起動せず、一般外部リンクのみ __MUSE_OPEN_URL__ を通知する', () => {
    document.title = 'Muse AI - Session';
    document.body.innerHTML = `
      <a id="fb-aymh" href="https://www.facebook.com/aymh/redirect-cycle/?t=6&rcs=ATo806d3wC1vcNNPssa">FB Redirect</a>
      <a id="meta-auth" href="https://auth.meta.com/login">Meta Auth</a>
      <a id="ext-link" href="https://github.com/mowthow-works/desktop-mascot-for-muse">GitHub</a>
    `;

    document.getElementById('fb-aymh').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }));
    expect(document.title).toBe('Muse AI - Session');

    document.getElementById('meta-auth').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }));
    expect(document.title).toBe('Muse AI - Session');

    window.open('https://www.facebook.com/aymh/redirect-cycle/?t=6&rcs=dummy', '_blank');
    expect(document.title).toBe('Muse AI - Session');

    document.getElementById('ext-link').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }));
    expect(document.title).toBe('__MASCOT_OPEN_URL__:https://github.com/mowthow-works/desktop-mascot-for-muse');
  });

  it('getMessagesMeta (Issue #86): limit を超える件数でも DOM 総件数と末尾 user/assistant インデックスを正確に返す', async () => {
    const items = [
      { role: 'user', text: '1つ目' },
      { role: 'assistant', text: 'うん' },
      { role: 'user', text: '2つ目' },
      { role: 'assistant', text: '了解' },
      { role: 'user', text: '同じ質問' },
      { role: 'assistant', text: 'うん' },
      { role: 'user', text: '同じ質問' },
    ];
    document.body.innerHTML = `
      <main>
        ${items
          .map((m, idx) => {
            const label = m.role === 'user' ? '自分:' : 'アシスタントメッセージ:';
            return `<div class="group/msg" id="m-${idx}"><span class="sr-only">${label}</span><div class="prose">${m.text}</div></div>`;
          })
          .join('')}
        <textarea placeholder="メッセージを入力"></textarea>
      </main>
    `;
    items.forEach((m, idx) => {
      const prose = document.querySelector(`#m-${idx} .prose`);
      Object.defineProperty(prose, 'innerText', { value: m.text, configurable: true });
    });

    const metaLight = await window.__MUSE_BRIDGE__.getMessagesMeta(3);
    expect(metaLight.total_count).toBe(7);
    expect(metaLight.user_count).toBe(4);
    expect(metaLight.assistant_count).toBe(3);
    expect(metaLight.last_user_index).toBe(6);
    expect(metaLight.last_assistant_index).toBe(5);
    expect(metaLight.latest_assistant.text).toBe('うん');
    expect(metaLight.messages).toEqual([]);

    const metaWithList = await window.__MUSE_BRIDGE__.getMessagesMeta(3, true);
    expect(metaWithList.messages.length).toBe(3);
    expect(metaWithList.messages[2].text).toBe('同じ質問');
  });

  it('Stage 2 (Issue #95): __MASCOT_BRIDGE__ は12メソッド契約を満たし、未知アクションを fail-closed で処理する', async () => {
    const contract = window.__MASCOT_BRIDGE__.verifyContract();
    expect(contract.ok).toBe(true);
    expect(contract.provider).toBe('muse');
    expect(contract.missing).toEqual([]);

    // 欠落メソッド検知の検証
    const partial = window.__MASCOT_BRIDGE__.verifyContract({ isAllowedHost: () => true });
    expect(partial.ok).toBe(false);
    expect(partial.missing.length).toBe(11);

    // 未知アクションはページへ例外を投げず __MASCOT_RES__ に ok: false を返す
    await expect(
      window.__MASCOT_BRIDGE__.executeAction('unknown_dangerous_action', {}, 'n-unknown')
    ).resolves.toBeUndefined();
    expect(document.title.startsWith('__MASCOT_RES__:n-unknown:')).toBe(true);
    const decoded = JSON.parse(
      decodeURIComponent(document.title.slice('__MASCOT_RES__:n-unknown:'.length))
    );
    expect(decoded.ok).toBe(false);
    expect(decoded.error).toContain('UNKNOWN_ACTION');
  });

  it('Stage 2 (Issue #95): detectChallenge は構造的 DOM のみを検知し、チャット本文内の単語（verify/captcha）を誤検知しない', () => {
    // 1. チャット本文に verify / captcha の文字や引用があっても誤検知しない
    document.body.innerHTML = `
      <main>
        <div class="group/msg">
          <div class="prose">Please verify your account or solve captcha if asked.</div>
        </div>
        <textarea placeholder="メッセージを入力"></textarea>
      </main>
    `;
    const safeRes = window.__MASCOT_BRIDGE__.detectChallenge();
    expect(safeRes.detected).toBe(false);

    // 2. チャット外の reCAPTCHA iframe を確実に検知する
    document.body.innerHTML = `
      <div class="security-modal">
        <iframe src="https://www.google.com/recaptcha/api2/anchor?k=test"></iframe>
      </div>
    `;
    const capRes = window.__MASCOT_BRIDGE__.detectChallenge();
    expect(capRes.detected).toBe(true);
    expect(capRes.kind).toBe('captcha');
    expect(capRes.matched_selector).toContain('recaptcha');

    // 3. Cloudflare Turnstile を確実に検知する
    document.body.innerHTML = `
      <form id="challenge-form">
        <input type="hidden" name="cf-turnstile-response" value="" />
      </form>
    `;
    const cfRes = window.__MASCOT_BRIDGE__.detectChallenge();
    expect(cfRes.detected).toBe(true);
    expect(cfRes.kind).toBe('bot_check');

    // 4. Meta 2FA / checkpoint フォームを確実に検知する
    document.body.innerHTML = `
      <form action="/checkpoint/block/">
        <input name="approvals_code" />
      </form>
    `;
    const mfaRes = window.__MASCOT_BRIDGE__.detectChallenge();
    expect(mfaRes.detected).toBe(true);
    expect(mfaRes.kind).toBe('mfa');
  });

  it('extractChatTitle / getAvatarState / checkHealth (Issue #94): サイドチャット名・メインチャット・非ルート不明・未ログインを正確に判定する', async () => {
    const origPath = window.location.pathname + window.location.search;
    try {
      // 1. サイドチャット画面: 左上の戻るボタン隣接ピルからチャット名を抽出し、本文・アバター名・ステータスを誤抽出しない
      window.history.replaceState({}, '', '/?__pwa=1');
      document.body.innerHTML = `
        <header class="top-bar">
          <div class="left-nav">
            <button aria-label="戻る" id="btn-back"><svg></svg></button>
            <div class="sidechat-pill"><svg></svg><span>撮影用 デモ の サイドチャット</span></div>
          </div>
          <div class="avatar-header">
            <video data-hatch-media-owner="avatar-layer" src=""></video>
            <span>ラッキー</span>
            <span>リンク済み</span>
          </div>
        </header>
        <main>
          <div class="group/msg">
            <div class="prose"><h1>本文内の見出しはチャット名ではない</h1></div>
          </div>
          <textarea placeholder="メッセージを入力"></textarea>
        </main>
      `;

      expect(window.__MASCOT_BRIDGE__.extractChatTitle()).toBe('撮影用 デモ の サイドチャット');
      const sideState = await window.__MASCOT_BRIDGE__.getAvatarState();
      expect(sideState.chat_title).toBe('撮影用 デモ の サイドチャット');
      const sideHealth = await window.__MASCOT_BRIDGE__.checkHealth();
      expect(sideHealth.chat_title).toBe('撮影用 デモ の サイドチャット');

      // 2. メインチャット画面（ルート URL + チャット UI 存在 + サイドチャット見出し無し） -> 'メインチャット'
      document.body.innerHTML = `
        <header class="top-bar">
          <div class="avatar-header">
            <video data-hatch-media-owner="avatar-layer" src=""></video>
            <span>ラッキー</span>
            <span>リンク済み</span>
          </div>
        </header>
        <main>
          <div class="group/msg"><div class="prose">こんにちは！</div></div>
          <textarea placeholder="メッセージを入力"></textarea>
        </main>
      `;
      expect(window.__MASCOT_BRIDGE__.extractChatTitle()).toBe('メインチャット');
      const mainState = await window.__MASCOT_BRIDGE__.getAvatarState();
      expect(mainState.chat_title).toBe('メインチャット');

      // 3. 非ルート URL (/thread/room-42) でアクティブナビ項目があれば抽出（兄弟の非表示/曜日・日時ラベルは除外）、無ければ誤ってメインチャットにせず null
      window.history.replaceState({}, '', '/thread/room-42');
      document.body.innerHTML = `
        <aside>
          <nav>
            <button aria-current="page">
              <span class="truncate">設計レビュー用スレッド</span>
              <span class="text-muted">土</span>
              <span style="display: none;">非表示メタ</span>
            </button>
          </nav>
        </aside>
        <main><textarea placeholder="メッセージを入力"></textarea></main>
      `;
      expect(window.__MASCOT_BRIDGE__.extractChatTitle()).toBe('設計レビュー用スレッド');

      // .truncate が無い構造でも、独立した末尾の曜日/時刻ノードは除去しつつタイトル末尾の文字（「粘土」等）は削らない
      document.body.innerHTML = `
        <aside>
          <nav>
            <a href="/thread/room-42" aria-current="page">
              <span>撮影用 デモ の サイドチャット</span>
              <span>土</span>
            </a>
          </nav>
        </aside>
        <main><textarea placeholder="メッセージを入力"></textarea></main>
      `;
      expect(window.__MASCOT_BRIDGE__.extractChatTitle()).toBe('撮影用 デモ の サイドチャット');

      document.body.innerHTML = `
        <aside>
          <nav>
            <a href="/thread/room-42" aria-current="page">粘土</a>
          </nav>
        </aside>
        <main><textarea placeholder="メッセージを入力"></textarea></main>
      `;
      expect(window.__MASCOT_BRIDGE__.extractChatTitle()).toBe('粘土');

      document.body.innerHTML = `<main><textarea placeholder="メッセージを入力"></textarea></main>`;
      expect(window.__MASCOT_BRIDGE__.extractChatTitle()).toBeNull();

      // 4. 設定画面 (/settings) または未ログイン（チャット UI なし） -> null
      window.history.replaceState({}, '', '/settings');
      document.body.innerHTML = `<main><textarea placeholder="メッセージを入力"></textarea></main>`;
      expect(window.__MASCOT_BRIDGE__.extractChatTitle()).toBeNull();

      window.history.replaceState({}, '', '/');
      document.body.innerHTML = `<main><button>ログイン</button></main>`;
      expect(window.__MASCOT_BRIDGE__.extractChatTitle()).toBeNull();
    } finally {
      window.history.replaceState({}, '', origPath || '/');
    }
  });

  it('getMessagesMeta (Issue #113): 吹き出し外フッターの「送信中」「配信が確認されていません」を正確に検知し、本文内の単語では誤爆しない', async () => {
    // 1. 吹き出し本文に「送信中」「配信が確認されていません」を書いても、フッターが通常時刻なら ok
    document.body.innerHTML = `
      <main>
        <div class="group/msg" id="u1">
          <span class="sr-only">自分:</span>
          <div class="hatch-chat-groupable-bubble">送信中や配信が確認されていませんの件を相談したい</div>
          <div class="msg-footer"><span>15:09</span></div>
        </div>
      </main>
    `;
    const u1Bubble = document.querySelector('#u1 .hatch-chat-groupable-bubble');
    Object.defineProperty(u1Bubble, 'innerText', {
      value: '送信中や配信が確認されていませんの件を相談したい',
      configurable: true,
    });
    const metaNormal = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaNormal.delivery_status).toBe('ok');
    expect(metaNormal.delivery_detail).toBeNull();

    // 2. 吹き出し外フッターに「送信中」がある -> sending
    document.querySelector('#u1 .msg-footer span').textContent = '送信中';
    const metaSending = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaSending.delivery_status).toBe('sending');
    expect(metaSending.delivery_detail).toBe('送信中');

    // 3. フッターが「配信が確認されていません」に遷移 -> unconfirmed
    document.querySelector('#u1 .msg-footer span').textContent = '配信が確認されていません';
    const metaUnconfirmed = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaUnconfirmed.delivery_status).toBe('unconfirmed');
    expect(metaUnconfirmed.delivery_detail).toContain('配信が確認されていません');

    // 4. その後アシスタント返信が末尾に追加されたら ok に戻る
    const asst = document.createElement('div');
    asst.className = 'group/msg';
    asst.innerHTML = `<span class="sr-only">アシスタントメッセージ:</span><div class="prose">返信が届きました！</div>`;
    Object.defineProperty(asst.querySelector('.prose'), 'innerText', {
      value: '返信が届きました！',
      configurable: true,
    });
    document.querySelector('main').appendChild(asst);
    const metaReplied = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaReplied.delivery_status).toBe('ok');
  });

  it('sendMessage (Issue #113): 長文入力後に sendBtn が遅れて有効化される場合でもポーリング待機してボタン送信し、非奪取イベントを送出する', async () => {
    document.body.innerHTML = `
      <main>
        <textarea placeholder="メッセージを入力"></textarea>
        <button aria-label="送信" disabled>送信</button>
      </main>
    `;
    const ta = document.querySelector('textarea');
    const btn = document.querySelector('button[aria-label="送信"]');

    const firedEvents = [];
    const onOnline = () => firedEvents.push('online');
    const onFocus = () => firedEvents.push('focus');
    const onVis = () => firedEvents.push('visibilitychange');
    window.addEventListener('online', onOnline);
    window.addEventListener('focus', onFocus);
    document.addEventListener('visibilitychange', onVis);

    let clicked = false;
    // 長文入力時の React 遅延を模擬（220ms 後に sendBtn が有効化される）
    ta.addEventListener('input', () => {
      setTimeout(() => {
        btn.disabled = false;
      }, 220);
    });
    btn.addEventListener('click', () => {
      clicked = true;
      ta.value = '';
    });

    try {
      const longText = 'テスト長文。'.repeat(200);
      const res = await window.__MASCOT_BRIDGE__.sendMessage(longText, {
        minWaitMs: 30,
        sendBtnWaitMs: 1000,
        pollStepMs: 30,
      });
      expect(res.success).toBe(true);
      expect(res.verified).toBe(true);
      expect(res.sendMethod).toBe('button');
      expect(res.textLength).toBe(longText.length);
      expect(clicked).toBe(true);
      expect(firedEvents).toContain('online');
      expect(firedEvents).toContain('focus');
      expect(firedEvents).toContain('visibilitychange');
    } finally {
      window.removeEventListener('online', onOnline);
      window.removeEventListener('focus', onFocus);
      document.removeEventListener('visibilitychange', onVis);
    }
  });

  it('Issue #136 Phase 2: bridge_core 転送と Muse React サイドバー抽出（本文リンク除外・経過時間除外・非表示not_found）が機能すること', async () => {
    document.body.innerHTML = `
      <div id="sidebar" style="width:260px;height:600px;">
        <div id="heading">サイドチャット</div>
        <button id="sb-main">メインチャット</button>
        <button id="sb-1"><span>メイン2</span><span>1h</span></button>
        <button id="sb-2"><span>Muse mascot 開発を確認</span><span>47m</span></button>
      </div>
      <main>
        <div class="prose"><a href="/thread/in-body-link-999">本文内リンク</a></div>
      </main>
    `;
    const mockRect = (el, r) => {
      el.getBoundingClientRect = () => ({ left: r.left, top: r.top, width: r.width, height: r.height, right: r.left + r.width, bottom: r.top + r.height });
    };
    mockRect(document.getElementById('sidebar'), { left: 0, top: 0, width: 260, height: 600 });
    mockRect(document.getElementById('heading'), { left: 20, top: 40, width: 120, height: 24 });
    mockRect(document.getElementById('sb-main'), { left: 20, top: 10, width: 180, height: 32 });
    mockRect(document.getElementById('sb-1'), { left: 20, top: 80, width: 180, height: 32 });
    mockRect(document.getElementById('sb-2'), { left: 20, top: 120, width: 180, height: 32 });

    // 1. bridge_core 経由で listThreads が転送され、本文内リンクを拾わず React サイドバーから経過時間を除いて抽出すること
    const listed = await window.__MASCOT_BRIDGE__.listThreads();
    expect(listed.status).toBe('ok');
    expect(listed.sidebarEmpty).toBe(false);
    const titles = listed.threads.map((t) => t.title);
    expect(titles).toContain('メインチャット');
    expect(titles).toContain('メイン2');
    expect(titles).toContain('Muse mascot 開発を確認');
    expect(titles).not.toContain('本文内リンク');
    expect(titles.some((t) => t.includes('1h') || t.includes('47m'))).toBe(false);

    // 2. bridge_core 経由で switchThread が転送され、対象要素をクリックしてクリーンなタイトルを返すこと
    const targetItem = listed.threads.find((t) => t.title === 'Muse mascot 開発を確認');
    expect(targetItem).toBeTruthy();
    let sb2Clicked = false;
    document.getElementById('sb-2').addEventListener('click', () => { sb2Clicked = true; });
    const switched = await window.__MASCOT_BRIDGE__.switchThread(targetItem.id);
    expect(switched.success).toBe(true);
    expect(switched.title).toBe('Muse mascot 開発を確認');
    expect(sb2Clicked).toBe(true);

    // 3. 対象要素が非表示の場合はクリックせず not_found を返すこと
    document.getElementById('sb-2').style.display = 'none';
    sb2Clicked = false;
    const hiddenSwitch = await window.__MASCOT_BRIDGE__.switchThread(targetItem.id);
    expect(hiddenSwitch.success).toBe(false);
    expect(hiddenSwitch.reason).toBe('not_found');
    expect(sb2Clicked).toBe(false);
  });

  it('Issue #134 案1: getMessagesMeta が停止ボタン基準の is_generating を返し、sendMessage が preStateEnum / preSessionState を返すこと', async () => {
    document.body.innerHTML = `
      <main>
        <textarea placeholder="メッセージを入力"></textarea>
        <button aria-label="送信">送信</button>
      </main>
    `;
    const metaIdle = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaIdle.is_generating).toBe(false);

    const stopBtn = document.createElement('button');
    stopBtn.setAttribute('aria-label', '停止');
    stopBtn.textContent = '停止';
    document.querySelector('main').appendChild(stopBtn);
    const metaGen = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaGen.is_generating).toBe(true);

    // 送信テスト: getAvatarState 経由で preStateEnum が unknown にならず idle として返ること
    stopBtn.remove();
    const ta = document.querySelector('textarea');
    const sendBtn = document.querySelector('button[aria-label="送信"]');
    sendBtn.addEventListener('click', () => {
      ta.value = '';
    });
    const res = await window.__MASCOT_BRIDGE__.sendMessage('診断ログテスト', { minWaitMs: 0, pollStepMs: 10 });
    expect(res.success).toBe(true);
    expect(res.preSessionState).toBe('ready');
    expect(res.preStateEnum).toBe('idle');
  });

  it('Issue #147: findActiveStopButton が不可視祖先や入力欄外のナビ/サイドバー内ボタンを除外し、stop_button_diag を返すこと', async () => {
    document.body.innerHTML = `
      <header><button aria-label="同期を停止">停止</button></header>
      <aside><button aria-label="停止">停止</button></aside>
      <nav><button aria-label="Stop">Stop</button></nav>
      <main>
        <div style="display: none"><button aria-label="回答を停止">停止</button></div>
        <div aria-hidden="true"><button aria-label="生成を停止">停止</button></div>
        <form>
          <textarea placeholder="メッセージを入力"></textarea>
          <button aria-label="送信">送信</button>
        </form>
      </main>
    `;

    const metaIgnored = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaIgnored.is_generating).toBe(false);
    expect(metaIgnored.stop_button_diag).toBeNull();

    // 入力フォーム内に可視の停止ボタンが出たときのみ true になり、診断情報に has_send / label が含まれること
    const form = document.querySelector('form');
    const stopBtn = document.createElement('button');
    stopBtn.setAttribute('aria-label', '回答を停止');
    form.appendChild(stopBtn);

    const metaActive = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaActive.is_generating).toBe(true);
    expect(metaActive.stop_button_diag).toContain('label=回答を停止');
    expect(metaActive.stop_button_diag).toContain('in_main=true');
    expect(metaActive.stop_button_diag).toContain('same_form=true');
    expect(metaActive.stop_button_diag).toContain('has_send=true');
  });

  it('Issue #147 A: 配信が確認されていません がアイコン付き要素や親兄弟フッターにある場合も即 unconfirmed を返すこと（本文内は除外）', async () => {
    const defineInnerText = (el, text) => {
      Object.defineProperty(el, 'innerText', { value: text, configurable: true });
    };

    // 1. 親要素の直後兄弟にフッターがある構造（停止ボタンが同時に残っていても検知）
    document.body.innerHTML = `
      <main>
        <div class="msg-row">
          <div class="group/msg">
            <span class="sr-only">自分:</span>
            <div class="prose">テスト送信本文</div>
          </div>
        </div>
        <div class="delivery-footer">配信が確認されていません</div>
        <form>
          <textarea placeholder="メッセージを入力"></textarea>
          <button aria-label="停止">停止</button>
        </form>
      </main>
    `;
    defineInnerText(document.querySelector('.prose'), 'テスト送信本文');
    const metaSib = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaSib.delivery_status).toBe('unconfirmed');
    expect(metaSib.delivery_detail).toContain('配信が確認されていません');

    // 2. アイコン(<svg>)付きの要素内にある構造
    document.body.innerHTML = `
      <main>
        <div class="group/msg">
          <span class="sr-only">自分:</span>
          <div class="prose">テスト送信本文</div>
          <div class="status-with-icon"><svg></svg>配信が確認されていません</div>
        </div>
      </main>
    `;
    defineInnerText(document.querySelector('.prose'), 'テスト送信本文');
    const metaIcon = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaIcon.delivery_status).toBe('unconfirmed');

    // 3. 吹き出し本文（.prose）内に書かれた場合は誤爆しないこと
    document.body.innerHTML = `
      <main>
        <div class="group/msg">
          <span class="sr-only">自分:</span>
          <div class="prose">配信が確認されていませんという文字をテスト中</div>
        </div>
      </main>
    `;
    defineInnerText(document.querySelector('.prose'), '配信が確認されていませんという文字をテスト中');
    const metaBody = await window.__MASCOT_BRIDGE__.getMessagesMeta(5, false);
    expect(metaBody.delivery_status).toBe('ok');
  });

  it('Issue #148: カスタムアバターの blob 動画サイズが旧 making_something 帯域(406KB)でも blob_size 誤判定せず idle を返すこと', async () => {
    document.body.innerHTML = `
      <main>
        <video data-hatch-media-owner="avatar-layer" src="blob:https://muse.ai/custom-avatar-idle"></video>
      </main>
    `;
    const origFetch = globalThis.fetch;
    let fetchCalled = false;
    globalThis.fetch = async () => {
      fetchCalled = true;
      return {
        ok: true,
        blob: async () => ({ size: 406030 }),
      };
    };
    try {
      const res = await window.__MASCOT_BRIDGE__.getAvatarState();
      expect(res.state).toBe('idle');
      expect(res.source).not.toBe('blob_size');
      expect(fetchCalled).toBe(false);
    } finally {
      globalThis.fetch = origFetch;
    }
  });

  it('Issue #161: checkHealth が 500 サーバーエラー画面を error/http_5xx として検知し、明示的なログイン画面やチャレンジ画面と確実に分離すること', async () => {
    // 1. HTTP 500 エラー画面（入力欄なし・ログインフォームなし）
    document.title = '500 Internal Server Error';
    document.body.innerHTML = `<main><h1>500</h1><p>Internal Server Error</p></main>`;
    const errHealth = await window.__MASCOT_BRIDGE__.checkHealth();
    expect(errHealth.session_state).toBe('error');
    expect(errHealth.r3_input.ok).toBe(false);
    expect(errHealth.page_diag.page_error_kind).toBe('http_5xx');
    expect(errHealth.page_diag.is_explicit_login).toBe(false);

    // 2. 明示的なログイン画面（500 という文字が含まれてもログイン画面が優先され logged_out / none になること）
    document.title = 'Muse にログイン';
    document.body.innerHTML = `<main><input type="password" /><button>ログイン</button><p>500 Internal Server Error</p></main>`;
    const loginHealth = await window.__MASCOT_BRIDGE__.checkHealth();
    expect(loginHealth.session_state).toBe('logged_out');
    expect(loginHealth.page_diag.is_explicit_login).toBe(true);
    expect(loginHealth.page_diag.page_error_kind).toBe('none');

    // 3. チャット入力欄が正常に存在する場合は http_5xx 誤爆しないこと
    document.title = 'Muse';
    document.body.innerHTML = `<main><textarea placeholder="メッセージ"></textarea><p>500 Internal Server Error のログ調査</p></main>`;
    const okHealth = await window.__MASCOT_BRIDGE__.checkHealth();
    expect(okHealth.session_state).toBe('ready');
    expect(okHealth.r3_input.ok).toBe(true);
    expect(okHealth.page_diag.page_error_kind).toBe('none');
  });
});
