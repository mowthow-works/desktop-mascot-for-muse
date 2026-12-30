import { describe, it, expect, beforeEach, vi } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const bridgeCorePath = path.resolve(__dirname, '../../src-tauri/src/bridge_core.js');
const geminiAdapterPath = path.resolve(__dirname, '../../src-tauri/src/adapters/gemini_adapter.js');
const bridgeCoreCode = fs.readFileSync(bridgeCorePath, 'utf-8');
const geminiAdapterCode = fs.readFileSync(geminiAdapterPath, 'utf-8');

function mountGeminiBridge(url = 'https://gemini.google.com/app') {
  delete window.__MASCOT_BRIDGE__;
  delete window.__MASCOT_ADAPTER__;
  delete window.__MASCOT_REGISTER_ADAPTER__;
  delete window.__MASCOT_EXTERNAL_LINK_HOOKED__;
  delete window.__GEMINI_BRIDGE__;
  delete window.__GEMINI_LAST_SENT_AT__;
  delete window.__GEMINI_CONV_TITLE_CACHE__;

  window.history.replaceState({}, '', '/');
  Object.defineProperty(window, 'location', {
    configurable: true,
    value: new URL(url),
  });

  window.eval(bridgeCoreCode);
  window.eval(geminiAdapterCode);
  return window.__MASCOT_BRIDGE__;
}

describe('bridge_core.js + gemini_adapter.js Stage 3 Suite (Issue #97)', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
    document.title = 'Gemini';
  });

  it('12メソッド契約を完全に満たし、許可ホスト判定が gemini.google.com + accounts.google.com のみ許可すること', () => {
    const bridge = mountGeminiBridge('https://gemini.google.com/app');
    const contract = bridge.verifyContract();
    expect(contract.ok).toBe(true);
    expect(contract.provider).toBe('gemini');
    expect(contract.missing).toEqual([]);

    expect(bridge.isAllowedHost('gemini.google.com')).toBe(true);
    expect(bridge.isAllowedHost('accounts.google.com')).toBe(true);
    expect(bridge.isAllowedHost('myaccount.google.com')).toBe(true);
    expect(bridge.isAllowedHost('consent.google.com')).toBe(true);
    expect(bridge.isAllowedHost('accounts.youtube.com')).toBe(true);
    expect(bridge.isAllowedHost('www.google.com')).toBe(false);
    expect(bridge.isAllowedHost('muse.ai')).toBe(false);
    expect(bridge.isAllowedHost('example.com')).toBe(false);
    // exact host なりすまし・サブドメイン拒否テスト
    expect(bridge.isAllowedHost('myaccount.google.com.evil.example')).toBe(false);
    expect(bridge.isAllowedHost('evil-myaccount.google.com')).toBe(false);
    expect(bridge.isAllowedHost('sub.myaccount.google.com')).toBe(false);
    expect(bridge.isAllowedHost('consent.google.com.evil.example')).toBe(false);
    expect(bridge.isAllowedHost('sub.consent.google.com')).toBe(false);
    expect(bridge.isAllowedHost('accounts.youtube.com.evil.example')).toBe(false);
    expect(bridge.isAllowedHost('sub.accounts.youtube.com')).toBe(false);
    expect(bridge.isAllowedHost('accounts.google.com.evil.example')).toBe(false);
    expect(bridge.isAllowedHost('sub.accounts.google.com')).toBe(false);
  });

  it('モデル名抽出・擬似5状態判定・getMessagesMeta(pathname/url)・elicitations抽出が正しく動作すること', async () => {
    document.body.innerHTML = `
      <button data-test-id="bard-mode-menu-button" aria-label="モード選択ツールを開く（現在のモデル: Pro）">Pro</button>
      <div class="ql-editor" role="textbox" contenteditable="true"></div>
      <user-query>
        <div class="query-text">
          <p class="query-text-line">こんにちは</p>
          <p class="query-text-line">テストです</p>
        </div>
      </user-query>
      <model-response>
        <message-content>
          <div class="markdown">了解しました！</div>
          <div class="code-block-decoration"><button>コピー</button></div>
          <elicitations>
            <button class="elicitation-item">詳しく教えて</button>
            <button class="elicitation-item">別案を見る</button>
          </elicitations>
        </message-content>
      </model-response>
    `;
    const bridge = mountGeminiBridge('https://gemini.google.com/app/thread-xyz');

    const stIdle = await bridge.getAvatarState();
    expect(stIdle.state).toBe('idle');
    expect(stIdle.session_state).toBe('ready');
    expect(stIdle.model_name).toBe('Pro');

    const meta = await bridge.getMessagesMeta(5, true);
    expect(meta.total_count).toBe(2);
    expect(meta.user_count).toBe(1);
    expect(meta.assistant_count).toBe(1);
    expect(meta.pathname).toBe('/app/thread-xyz');
    expect(meta.url).toBe('https://gemini.google.com/app/thread-xyz');
    expect(meta.messages[0]).toEqual({ role: 'user', text: 'こんにちは\nテストです' });
    expect(meta.latest_assistant).toEqual({
      role: 'assistant',
      text: '了解しました！',
      options: ['詳しく教えて', '別案を見る'],
    });

    // 停止ボタン表示時は working / generating
    const stopBtn = document.createElement('button');
    stopBtn.setAttribute('aria-label', '回答を停止');
    document.body.appendChild(stopBtn);
    const stWorking = await bridge.getAvatarState();
    expect(stWorking.state).toBe('working');
    expect(stWorking.session_state).toBe('generating');

    // ツール実行表示時は making_something
    const toolEl = document.createElement('div');
    toolEl.className = 'tool-execution-panel';
    document.body.appendChild(toolEl);
    const stTool = await bridge.getAvatarState();
    expect(stTool.state).toBe('making_something');
  });

  it('detectChallenge: /sorry・可視 reCAPTCHA・2FA を検知し、不可視バッジ・会話本文・通常サインイン・同意画面で誤検知しないこと', () => {
    // 1. 通常チャット＋不可視 .grecaptcha-badge＋チャット本文内の単語 → 誤検知しない
    document.body.innerHTML = `
      <div class="ql-editor" role="textbox" contenteditable="true"></div>
      <div class="grecaptcha-badge">
        <iframe src="https://www.google.com/recaptcha/api2/anchor?size=invisible" title="reCAPTCHA"></iframe>
      </div>
      <model-response>
        <message-content>reCAPTCHA や Cloudflare Turnstile についての解説です。</message-content>
      </model-response>
    `;
    let bridge = mountGeminiBridge('https://gemini.google.com/app');
    expect(bridge.detectChallenge().detected).toBe(false);

    // 2. 0x0 不可視 iframe（実ブラウザ相当のレイアウト情報あり）→ 誤検知しない
    const origBodyRect = document.body.getBoundingClientRect;
    document.body.getBoundingClientRect = () => ({ width: 1024, height: 768, top: 0, left: 0, right: 1024, bottom: 768 });
    try {
      const tinyIframe = document.createElement('iframe');
      tinyIframe.src = 'https://www.google.com/recaptcha/api2/bframe';
      tinyIframe.getBoundingClientRect = () => ({ width: 1, height: 1, top: 0, left: 0, right: 1, bottom: 1 });
      document.body.appendChild(tinyIframe);
      expect(bridge.detectChallenge().detected).toBe(false);

      // 3. 可視・非ゼロサイズ (304x78) の reCAPTCHA iframe → 確実に検知
      const visibleIframe = document.createElement('iframe');
      visibleIframe.src = 'https://www.google.com/recaptcha/api2/anchor?size=normal';
      visibleIframe.getBoundingClientRect = () => ({ width: 304, height: 78, top: 100, left: 100, right: 404, bottom: 178 });
      document.body.appendChild(visibleIframe);
      const chCaptcha = bridge.detectChallenge();
      expect(chCaptcha.detected).toBe(true);
      expect(chCaptcha.kind).toBe('captcha');
    } finally {
      document.body.getBoundingClientRect = origBodyRect;
    }

    // 4. google.com/sorry → bot_check 検知
    document.body.innerHTML = '';
    bridge = mountGeminiBridge('https://www.google.com/sorry/index?continue=https://gemini.google.com');
    const chSorry = bridge.detectChallenge();
    expect(chSorry.detected).toBe(true);
    expect(chSorry.kind).toBe('bot_check');

    // 5. accounts.google.com 通常ログイン・パスワード・同意・speedbump → logged_out かつ challenge=false
    for (const normalUrl of [
      'https://accounts.google.com/v3/signin/identifier',
      'https://accounts.google.com/v3/signin/challenge/pwd',
      'https://accounts.google.com/signin/oauth/consent',
      'https://accounts.google.com/speedbump/gaplustos',
    ]) {
      document.body.innerHTML = '<input type="email" />';
      bridge = mountGeminiBridge(normalUrl);
      expect(bridge.detectChallenge().detected).toBe(false);
    }

    // 6. accounts.google.com 2FA (/challenge/totp) → mfa 検知
    document.body.innerHTML = '<input name="totpPin" type="tel" />';
    bridge = mountGeminiBridge('https://accounts.google.com/v3/signin/challenge/totp');
    const chMfa = bridge.detectChallenge();
    expect(chMfa.detected).toBe(true);
    expect(chMfa.kind).toBe('mfa');

    // 7. myaccount.google.com/verification/... → account_verify 検知、通常の myaccount ホームは誤検知しない
    document.body.innerHTML = '';
    bridge = mountGeminiBridge('https://myaccount.google.com/verification/selfie/precollection?hl=ja');
    const chVerify = bridge.detectChallenge();
    expect(chVerify.detected).toBe(true);
    expect(chVerify.kind).toBe('account_verify');

    bridge = mountGeminiBridge('https://myaccount.google.com/?utm_source=sign_in_no_continue');
    expect(bridge.detectChallenge().detected).toBe(false);
  });

  it('sendMessage は Quill 注入＋送信反映検証を行い、チャレンジ検知時・未ログイン時は即拒否すること', async () => {
    document.body.innerHTML = `
      <div class="ql-editor" role="textbox" contenteditable="true"></div>
      <button aria-label="プロンプトを送信">送信</button>
    `;
    const bridge = mountGeminiBridge('https://gemini.google.com/app');
    const sendBtn = document.querySelector('button[aria-label="プロンプトを送信"]');
    sendBtn.addEventListener('click', () => {
      const editor = document.querySelector('div.ql-editor');
      const sent = editor.textContent;
      editor.textContent = '';
      const uq = document.createElement('user-query');
      uq.innerHTML = `<div class="query-text"><p class="query-text-line">${sent}</p></div>`;
      document.body.appendChild(uq);
    });

    const res = await bridge.sendMessage('Stage 3 送信テスト', { postInjectWaitMs: 10, verifyIntervalMs: 10, verifyTimeoutMs: 200 });
    expect(res.success).toBe(true);
    expect(res.verified).toBe(true);

    // チャレンジ画面時は送信前に即拒否
    const sorryBridge = mountGeminiBridge('https://www.google.com/sorry/index');
    await expect(sorryBridge.sendMessage('blocked')).rejects.toThrow('CHALLENGE_DETECTED');
  });

  it('アカウント管理・同意ドメイン上では DOM フック・DOM 走査・入力操作を一切実行しないこと', async () => {
    for (const accountUrl of [
      'https://myaccount.google.com/?utm_source=sign_in_no_continue',
      'https://myaccount.google.com/verification/selfie/precollection?hl=ja',
      'https://consent.google.com/m?continue=https://gemini.google.com/app',
      'https://accounts.youtube.com/accounts/CheckConnection',
    ]) {
      document.body.innerHTML = '<a href="https://example.com">link</a><div class="ql-editor" role="textbox" contenteditable="true"></div>';
      const qsSpy = vi.spyOn(document, 'querySelector');
      const qsaSpy = vi.spyOn(document, 'querySelectorAll');
      const addEventSpy = vi.spyOn(document, 'addEventListener');

      try {
        const bridge = mountGeminiBridge(accountUrl);
        expect(window.__MASCOT_EXTERNAL_LINK_HOOKED__).toBeUndefined();

        const ch = bridge.detectChallenge();
        const isVerify = accountUrl.includes('/verification/');
        expect(ch.detected).toBe(isVerify);

        const health = await bridge.checkHealth();
        expect(health.session_state).toBe('logged_out');
        expect(health.chat_title).toBeNull();
        expect(health.r3_input.ok).toBe(false);

        const avatar = await bridge.getAvatarState();
        expect(avatar.session_state).toBe('logged_out');
        expect(avatar.chat_title).toBeNull();

        const limit = await bridge.fetchUsageLimit();
        expect(limit.session_state).toBe('logged_out');

        const ready = await bridge.checkChatReady('https://gemini.google.com/app');
        expect(ready.ready).toBe(false);

        const reloadSafety = bridge.inspectReloadSafety();
        expect(reloadSafety.isGenerating).toBe(false);

        const latest = await bridge.inspectLatestMessage();
        expect(latest.messageCount).toBe(0);

        await expect(bridge.getMessages(5)).rejects.toThrow('UNSUPPORTED_OR_UNAUTH');
        await expect(bridge.sendMessage('hello')).rejects.toThrow(
          isVerify ? 'CHALLENGE_DETECTED' : 'UNAUTH'
        );

        expect(qsSpy).not.toHaveBeenCalled();
        expect(qsaSpy).not.toHaveBeenCalled();
        expect(addEventSpy).not.toHaveBeenCalled();
      } finally {
        qsSpy.mockRestore();
        qsaSpy.mockRestore();
        addEventSpy.mockRestore();
      }
    }
  });

  it('extractChatTitle (Issue #94): 会話タイトル・折りたたみサイドバー／アンマウント後のキャッシュ維持・Gem名・新規チャット明示を正確に処理すること', async () => {
    // 1. トップバーの .conversation-title から会話タイトルを取得
    document.body.innerHTML = `
      <header>
        <div class="conversation-title">開発計画の相談</div>
      </header>
      <button data-test-id="bard-mode-menu-button">Pro</button>
      <div class="ql-editor" role="textbox" contenteditable="true"></div>
    `;
    let bridge = mountGeminiBridge('https://gemini.google.com/app/conv-100');
    expect(bridge.extractChatTitle()).toBe('開発計画の相談');
    const st1 = await bridge.getAvatarState();
    expect(st1.chat_title).toBe('開発計画の相談');
    const health1 = await bridge.checkHealth();
    expect(health1.chat_title).toBe('開発計画の相談');

    // 2. サイドバー開状態から会話IDをパッシブキャッシュし、後でサイドバーが DOM からアンマウントされてもタイトルを維持する
    document.body.innerHTML = `
      <nav>
        <a href="/app/conv-other">別の会話</a>
        <a href="/app/conv-94">安曇野市の天気予報</a>
      </nav>
      <div class="ql-editor" role="textbox" contenteditable="true"></div>
    `;
    bridge = mountGeminiBridge('https://gemini.google.com/app/conv-94');
    expect(bridge.extractChatTitle()).toBe('安曇野市の天気予報');

    // サイドバーを閉じて nav が DOM から消えても、キャッシュから復元されること
    document.body.innerHTML = `<div class="ql-editor" role="textbox" contenteditable="true"></div>`;
    expect(bridge.extractChatTitle()).toBe('安曇野市の天気予報');

    // 3. Gem 画面 (/gem/code-reviewer) で Gem 名を抽出
    document.body.innerHTML = `
      <div data-test-id="bot-name">コードレビュー Gem</div>
      <div class="ql-editor" role="textbox" contenteditable="true"></div>
    `;
    bridge = mountGeminiBridge('https://gemini.google.com/gem/code-reviewer');
    expect(bridge.extractChatTitle()).toBe('コードレビュー Gem');

    // 4. 新規チャット (/app) では汎用ラベル（Gemini / Pro）を除外しつつ「新しいチャット」を明示返却する
    document.body.innerHTML = `
      <header><div class="conversation-title">Gemini</div></header>
      <button data-test-id="bard-mode-menu-button">Pro</button>
      <div class="ql-editor" role="textbox" contenteditable="true"></div>
    `;
    bridge = mountGeminiBridge('https://gemini.google.com/app');
    expect(bridge.extractChatTitle()).toBe('新しいチャット');

    // 5. 非チャット画面 (/library) やキャッシュ無しの不明スレッドでは null を返す
    document.body.innerHTML = `<main>ライブラリ</main>`;
    bridge = mountGeminiBridge('https://gemini.google.com/library');
    expect(bridge.extractChatTitle()).toBeNull();

    // 6. logged_out 検知時にキャッシュが確実にクリアされること（アカウント切替時の残留防止）
    document.body.innerHTML = `
      <nav><a href="/app/conv-secret">プライベート会話</a></nav>
      <div class="ql-editor" role="textbox" contenteditable="true"></div>
    `;
    bridge = mountGeminiBridge('https://gemini.google.com/app/conv-secret');
    expect(bridge.extractChatTitle()).toBe('プライベート会話');
    expect(window.__GEMINI_CONV_TITLE_CACHE__['conv-secret']).toBe('プライベート会話');

    // ログアウト状態（入力欄なし＋ログインボタン）になるとキャッシュが空になること
    document.body.innerHTML = `<a href="https://accounts.google.com/ServiceLogin">ログイン</a>`;
    expect(bridge.extractChatTitle()).toBeNull();
    expect(window.__GEMINI_CONV_TITLE_CACHE__).toBeUndefined();
  });

  it('getMessagesMeta (Issue #113): Gemini Web のアラート送信失敗を検知し、会話本文内のエラー文言では誤爆しない', async () => {
    document.body.innerHTML = `
      <main>
        <user-query><div class="query-text">送信に失敗した場合の対応を教えて</div></user-query>
        <div class="ql-editor" role="textbox" contenteditable="true"></div>
      </main>
    `;
    const bridge = mountGeminiBridge('https://gemini.google.com/app/conv-113');
    const metaOk = await bridge.getMessagesMeta(5, false);
    expect(metaOk.delivery_status).toBe('ok');
    expect(metaOk.delivery_detail).toBeNull();

    // 会話外のスナックバー／アラートにエラーが出たら failed として検知する
    const alertEl = document.createElement('div');
    alertEl.setAttribute('role', 'alert');
    alertEl.textContent = '問題が発生しました。もう一度お試しください。';
    document.body.appendChild(alertEl);

    const metaFailed = await bridge.getMessagesMeta(5, false);
    expect(metaFailed.delivery_status).toBe('failed');
    expect(metaFailed.delivery_detail).toContain('問題が発生しました');
  });

  it('cleanup(nonce) (Issue #124): 別 nonce の応答タイトルや通常ページタイトルを上書き破壊しないこと', () => {
    const bridge = mountGeminiBridge('https://gemini.google.com/app/conv-124');
    window.__MASCOT_STORE__['nonce-old'] = 'encoded-old';
    window.__MASCOT_STORE__['nonce-new'] = 'encoded-new';

    // 1. 別 nonce の応答タイトルが表示中のときに古い nonce の cleanup が走っても上書きしない
    document.title = '__MASCOT_RES__:nonce-new:%7B%22ok%22%3Atrue%7D';
    bridge.cleanup('nonce-old');
    expect(window.__MASCOT_STORE__['nonce-old']).toBeUndefined();
    expect(document.title).toBe('__MASCOT_RES__:nonce-new:%7B%22ok%22%3Atrue%7D');

    // 2. 自身の nonce と一致するタイトルのみ既定タイトルへ戻す
    bridge.cleanup('nonce-new');
    expect(window.__MASCOT_STORE__['nonce-new']).toBeUndefined();
    expect(document.title).toBe('Gemini - Session');

    // 3. 通常ページタイトルは cleanup で上書きしない
    document.title = '会話タイトル - Google Gemini';
    bridge.cleanup('nonce-new');
    expect(document.title).toBe('会話タイトル - Google Gemini');
  });

  it('Issue #161: Gemini checkHealth が 500 サーバーエラーとログイン画面・通常画面を Muse DOM 非依存で分離判定すること', async () => {
    // 1. Gemini 本ドメインでの 500 サーバーエラー画面
    document.title = '500 Internal Server Error';
    document.body.innerHTML = `<main><h1>500</h1><p>Internal Server Error</p></main>`;
    const bridge500 = mountGeminiBridge('https://gemini.google.com/app');
    const errHealth = await bridge500.checkHealth();
    expect(errHealth.session_state).toBe('error');
    expect(errHealth.r3_input.ok).toBe(false);
    expect(errHealth.page_diag.page_error_kind).toBe('http_5xx');
    expect(errHealth.page_diag.is_explicit_login).toBe(false);

    // 2. Gemini の未ログイン画面（ログインボタンあり）は 500 扱いせず logged_out を維持
    document.title = 'Google Gemini';
    document.body.innerHTML = `<header><a href="https://accounts.google.com/ServiceLogin">ログイン</a></header><main><p>500 Internal Server Error</p></main>`;
    const bridgeLogin = mountGeminiBridge('https://gemini.google.com/app');
    const loginHealth = await bridgeLogin.checkHealth();
    expect(loginHealth.session_state).toBe('logged_out');
    expect(loginHealth.page_diag.is_explicit_login).toBe(true);
    expect(loginHealth.page_diag.page_error_kind).toBe('none');
  });
});
