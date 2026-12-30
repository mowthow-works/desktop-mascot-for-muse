/**
 * adapters/gemini_adapter.js
 *
 * Gemini Web (https://gemini.google.com/app) 専用の薄い DOM アダプタ実装。
 * 共通通信プロトコル・外部リンク遮断・ディスパッチャは bridge_core.js 側へ委譲し、
 * 本ファイルには Gemini 固有のセレクタ・Quill 3段注入・抽出・擬似5状態判定・
 * モデル名取得・Google 向けチャレンジ検知のみを閉じ込める。
 */

window.__GEMINI_CACHED_LIMIT__ = window.__GEMINI_CACHED_LIMIT__ || null;
window.__GEMINI_SESSION_VISIBLE__ = window.__GEMINI_SESSION_VISIBLE__ || false;
window.__GEMINI_FETCHING_LIMIT__ = window.__GEMINI_FETCHING_LIMIT__ || false;
window.__GEMINI_LAST_SENT_AT__ = window.__GEMINI_LAST_SENT_AT__ || 0;

/**
 * Gemini Web 用多重化セレクタ定義（M1〜M5 実測確定値 + 英語 UI フォールバック）
 */
const SELECTORS = {
  messageItems: [
    'user-query, model-response'
  ],
  chatInput: [
    'div.ql-editor[role="textbox"]:not(.ql-clipboard)',
    'rich-textarea [contenteditable="true"][role="textbox"]:not(.ql-clipboard)',
    '[role="textbox"][contenteditable="true"]:not(.ql-clipboard)'
  ],
  sendButton: [
    'button[aria-label="プロンプトを送信"]:not([disabled])',
    'button[aria-label="Send message"]:not([disabled])',
    'button[aria-label*="プロンプトを送信"]:not([disabled])',
    'button[aria-label*="Send" i]:not([disabled])',
    'button.send-button:not([disabled])'
  ],
  stopButton: [
    'button[aria-label="回答を停止"]',
    'button[aria-label*="停止"]',
    'button[aria-label*="Stop" i]'
  ],
  modelSelector: [
    'button[data-test-id="bard-mode-menu-button"]',
    'button[aria-label*="モード選択ツール"]',
    'button[aria-label*="mode" i]',
    'button[aria-label*="model" i]'
  ],
  thinkingIndicators: [
    '.thinking-dots-animation',
    'thinking-overlay[aria-busy="true"]',
    'model-thoughts[aria-busy="true"]'
  ],
  toolIndicators: [
    '[class*="tool-call" i]',
    '[class*="tool-execution" i]',
    'code-execution[aria-busy="true"]',
    '[data-test-id*="tool-execution" i]',
    '[data-test-id*="canvas-loading" i]'
  ],
  loggedOutLinks: [
    'a[data-test-id="sidenav-error-action-link"]'
  ]
};

function queryFirst(candidates, root = document) {
  for (const sel of candidates) {
    try {
      const el = root.querySelector(sel);
      if (el) return { el, selector: sel };
    } catch (_) {}
  }
  return { el: null, selector: null };
}

function queryAllFirst(candidates, root = document) {
  for (const sel of candidates) {
    try {
      const list = Array.from(root.querySelectorAll(sel));
      if (list.length > 0) return { list, selector: sel };
    } catch (_) {}
  }
  return { list: [], selector: null };
}

function isElementVisible(el) {
  if (!el) return false;
  let curr = el;
  while (curr && curr.nodeType === 1) {
    if (curr.hidden) return false;
    if (curr.getAttribute && curr.getAttribute('aria-hidden') === 'true') return false;
    if (curr.style && (curr.style.display === 'none' || curr.style.visibility === 'hidden')) return false;
    const style = typeof window.getComputedStyle === 'function' ? window.getComputedStyle(curr) : null;
    if (style && (style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0')) return false;
    if (curr === document.body) break;
    curr = curr.parentElement;
  }
  // 実ブラウザ（WebView2 等）でレイアウトが計算されている場合は 0x0 要素を不可視扱いする
  if (
    typeof el.getBoundingClientRect === 'function' &&
    document.body &&
    typeof document.body.getBoundingClientRect === 'function'
  ) {
    const bodyRect = document.body.getBoundingClientRect();
    if (bodyRect.width > 0 || bodyRect.height > 0) {
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return false;
    }
  }
  return true;
}

/**
 * CAPTCHA / Turnstile iframe・ウィジェット用の可視＋非ゼロサイズ判定。
 * 通常ページに常駐する不可視の reCAPTCHA v3 バッジ（.grecaptcha-badge 等）による誤検知を防ぐ。
 */
function isChallengeWidgetVisible(el) {
  if (!el) return false;
  if (isInsideChatContent(el)) return false;
  if (el.closest && el.closest('.grecaptcha-badge')) return false;
  const src = String(el.getAttribute && el.getAttribute('src') || '').toLowerCase();
  // reCAPTCHA v3 の不可視アンカー (size=invisible) は除外
  if (src.includes('recaptcha') && src.includes('size=invisible')) return false;
  if (!isElementVisible(el)) return false;

  // レイアウト計算済みの実ブラウザでは極小（16px 以下）の不可視トラッキング iframe を除外
  if (
    typeof el.getBoundingClientRect === 'function' &&
    document.body &&
    typeof document.body.getBoundingClientRect === 'function'
  ) {
    const bodyRect = document.body.getBoundingClientRect();
    if (bodyRect.width > 0 || bodyRect.height > 0) {
      const rect = el.getBoundingClientRect();
      if (rect.width <= 16 || rect.height <= 16) return false;
    }
  }
  return true;
}

function hasOpenDialog() {
  const dialogs = Array.from(document.querySelectorAll('[role="dialog"], [aria-modal="true"]'));
  return dialogs.some(isElementVisible);
}

function isInsideChatContent(el) {
  return !!el && !!el.closest('user-query, model-response, message-content, div.ql-editor, rich-textarea, textarea');
}

function isStopButtonElement(btn) {
  if (!btn) return false;
  const label = `${btn.getAttribute('aria-label') || ''} ${btn.getAttribute('title') || ''}`.trim();
  if (!label) return false;
  return /停止/.test(label) || /(?:^|[\s_-])stop(?:$|[\s_-])/i.test(label);
}

/**
 * 回答生成中の停止ボタンが有効・可視状態で存在するか検出する (M1 実測: aria-label="回答を停止")
 */
function findActiveStopButton() {
  for (const sel of SELECTORS.stopButton) {
    try {
      const candidates = document.querySelectorAll(sel);
      for (const btn of candidates) {
        if (btn.disabled || btn.getAttribute('aria-disabled') === 'true') continue;
        if (!isElementVisible(btn)) continue;
        if (isStopButtonElement(btn)) return btn;
      }
    } catch (_) {}
  }
  const buttons = document.querySelectorAll('button[aria-label], button[title]');
  for (const btn of buttons) {
    if (btn.disabled || btn.getAttribute('aria-disabled') === 'true') continue;
    if (!isElementVisible(btn)) continue;
    if (isStopButtonElement(btn)) return btn;
  }
  return null;
}

/**
 * 思考中インジケータ（M2 実測: .thinking-dots-animation, 可視 thinking-overlay 等）
 */
function isThinkingActive() {
  for (const sel of SELECTORS.thinkingIndicators) {
    try {
      const nodes = document.querySelectorAll(sel);
      for (const node of nodes) {
        if (isElementVisible(node)) return true;
      }
    } catch (_) {}
  }
  return false;
}

/**
 * ツール実行インジケータ（Canvas / コード実行 / 外部ツール実行中）
 */
function isToolExecutionActive() {
  for (const sel of SELECTORS.toolIndicators) {
    try {
      const nodes = document.querySelectorAll(sel);
      for (const node of nodes) {
        if (isElementVisible(node)) return true;
      }
    } catch (_) {}
  }
  return false;
}

function isPrimaryGeminiHost(hostname = '') {
  const h = String(
    hostname || (typeof window !== 'undefined' && window.location && window.location.hostname) || ''
  ).toLowerCase();
  return h === 'gemini.google.com' || h.endsWith('.gemini.google.com');
}

function isGoogleAccountOrConsentHost(hostname = '') {
  const h = String(
    hostname || (typeof window !== 'undefined' && window.location && window.location.hostname) || ''
  ).toLowerCase();
  return (
    h === 'myaccount.google.com' ||
    h === 'consent.google.com' ||
    h === 'accounts.youtube.com'
  );
}

/**
 * 現在選択中の Gemini モデル名を取得する（M5 実測: button[data-test-id="bard-mode-menu-button"]）
 * 日本語 UI 前提＋英語フォールバック
 */
function extractModelName() {
  if (!isPrimaryGeminiHost()) return null;
  try {
    const { el } = queryFirst(SELECTORS.modelSelector);
    if (!el) return null;

    // 1. aria-label 内の明示表記（例: "モード選択ツールを開く（現在のモデル: Neon）"）
    const aria = (el.getAttribute('aria-label') || '').trim();
    if (aria) {
      const jpMatch = aria.match(/現在のモデル\s*[:：]\s*([^）)]+)/);
      if (jpMatch && jpMatch[1] && jpMatch[1].trim()) {
        return jpMatch[1].trim();
      }
      const enMatch = aria.match(/current\s+(?:model|mode)\s*[:：]\s*([^）)]+)/i);
      if (enMatch && enMatch[1] && enMatch[1].trim()) {
        return enMatch[1].trim();
      }
    }

    // 2. ボタン自身の表示テキスト（例: "Neon", "Pro", "Thinking", "自動モード"）
    const clone = el.cloneNode(true);
    clone.querySelectorAll('mat-icon, svg, .cdk-visually-hidden, .sr-only').forEach((n) => n.remove());
    const text = (clone.textContent || '').replace(/\s+/g, ' ').trim();
    if (text && text.length <= 40) {
      return text;
    }
  } catch (_) {}
  return null;
}

/**
 * Google / Gemini 向けの確認画面（CAPTCHA / 異常トラフィック / 2FA / 本人確認）検知。
 *
 * 原則:
 * - 会話バブル（user-query / model-response / message-content / エディタ）内の単語は一切判定に使わない。
 * - reCAPTCHA / Turnstile iframe は可視性・サイズを確認し、不可視バッジ（.grecaptcha-badge 等）を除外する。
 * - Google の通常ログイン・同意画面・speedbump 系（/signin/identifier, /challenge/pwd, /speedbump, /signin/oauth, consent 等）は
 *   赤枠 ChallengeGate ではなく logged_out（手動操作待ち）として扱う。
 */
function detectGeminiChallenge() {
  const href = (typeof window !== 'undefined' && window.location && window.location.href) || '';
  const host = ((typeof window !== 'undefined' && window.location && window.location.hostname) || '').toLowerCase();
  const path = ((typeof window !== 'undefined' && window.location && window.location.pathname) || '').toLowerCase();

  const none = {
    detected: false,
    kind: 'none',
    reason: '',
    url: href,
    matched_selector: ''
  };

  try {
    // 1. Google 異常トラフィック確認ページ (/sorry)
    if (
      (host === 'www.google.com' || host === 'google.com' || host.endsWith('.google.com')) &&
      (path === '/sorry' || path.startsWith('/sorry/'))
    ) {
      return {
        detected: true,
        kind: 'bot_check',
        reason: 'Google 異常トラフィック確認画面（/sorry）を検知しました',
        url: href,
        matched_selector: 'url:/sorry'
      };
    }

    // 1.5. myaccount.google.com / consent.google.com / accounts.youtube.com 上では
    //      DOM 抽出・走査を一切行わず、URL パスのみで判定する（アカウント管理画面への非接触原則）
    if (isGoogleAccountOrConsentHost(host)) {
      if (host === 'myaccount.google.com' && (path === '/verification' || path.startsWith('/verification/'))) {
        return {
          detected: true,
          kind: 'account_verify',
          reason: 'Google 本人確認画面（myaccount.google.com/verification）を検知しました',
          url: href,
          matched_selector: `url:${path}`
        };
      }
      return none;
    }

    // 2. 可視 CAPTCHA フォーム・チャレンジウィジェット（チャット本文・不可視バッジは除外）
    const captchaSelectors = [
      { sel: '#captcha-form, form[action*="/sorry"]', kind: 'captcha', reason: 'Google CAPTCHA 確認フォームを検知しました' },
      { sel: 'iframe[src*="recaptcha"], iframe[title*="recaptcha" i], .g-recaptcha', kind: 'captcha', reason: 'reCAPTCHA ウィジェットを検知しました' },
      { sel: 'iframe[src*="hcaptcha"], .h-captcha', kind: 'captcha', reason: 'hCaptcha ウィジェットを検知しました' },
      { sel: 'iframe[src*="challenges.cloudflare.com"], .cf-turnstile, #challenge-running, #cf-challenge-running', kind: 'bot_check', reason: 'Cloudflare チャレンジ画面を検知しました' }
    ];
    for (const rule of captchaSelectors) {
      let nodes = [];
      try {
        nodes = Array.from(document.querySelectorAll(rule.sel));
      } catch (_) {
        nodes = [];
      }
      for (const node of nodes) {
        if (isChallengeWidgetVisible(node)) {
          return {
            detected: true,
            kind: rule.kind,
            reason: rule.reason,
            url: href,
            matched_selector: rule.sel
          };
        }
      }
    }

    // 3. accounts.google.com 上の 2FA / 本人確認チャレンジ
    //    通常サインイン・パスワード入力・同意・speedbump 系は logged_out（手動操作待ち）として除外
    if (host === 'accounts.google.com') {
      const isConsentOrSpeedbumpOrNormalLogin =
        path.includes('/speedbump') ||
        path.includes('/signin/oauth') ||
        path.includes('/consent') ||
        path.includes('/interstitials/privacy') ||
        path.includes('/accountchooser') ||
        path.includes('/signin/identifier') ||
        path.includes('/signin/v2/identifier') ||
        path.includes('/challenge/pwd') ||
        path.includes('/signin/v2/sl/pwd');

      if (!isConsentOrSpeedbumpOrNormalLogin) {
        if (
          path.includes('/challenge/totp') ||
          path.includes('/challenge/dp') ||
          path.includes('/challenge/ipp') ||
          path.includes('/challenge/iap') ||
          path.includes('/challenge/az') ||
          path.includes('/challenge/sk') ||
          path.includes('/challenge/bc')
        ) {
          return {
            detected: true,
            kind: 'mfa',
            reason: 'Google 2段階認証（2FA）画面を検知しました',
            url: href,
            matched_selector: `url:${path}`
          };
        }

        if (path.includes('/challenge/captcha')) {
          return {
            detected: true,
            kind: 'captcha',
            reason: 'Google ログイン CAPTCHA 確認画面を検知しました',
            url: href,
            matched_selector: `url:${path}`
          };
        }

        if (path.includes('/challenge/') || path.includes('/signin/rejected')) {
          return {
            detected: true,
            kind: 'account_verify',
            reason: 'Google 本人確認・セキュリティ確認画面を検知しました',
            url: href,
            matched_selector: `url:${path}`
          };
        }

        // 構造要素ベースの 2FA / 本人確認入力欄検知
        const mfaSelectors = [
          'input[name="totpPin"]',
          'input[id="totpPin"]',
          'input[name="idvPin"]',
          'form[action*="/challenge/"]'
        ];
        for (const sel of mfaSelectors) {
          const el = document.querySelector(sel);
          if (el && !isInsideChatContent(el) && isElementVisible(el)) {
            return {
              detected: true,
              kind: 'mfa',
              reason: 'Google 2段階認証・確認コード入力欄を検知しました',
              url: href,
              matched_selector: sel
            };
          }
        }
      }
    }
  } catch (_) {}

  return none;
}

/**
 * セッション状態判定（M5 実測: 未ログインでも div.ql-editor は存在するため、ログイン導線で判定）
 * @returns {'logged_out' | 'generating' | 'ready'}
 */
function detectSessionState() {
  try {
    if (!isPrimaryGeminiHost()) {
      return 'logged_out';
    }

    // 1. サイドバーの未ログイン専用エラーリンク
    for (const sel of SELECTORS.loggedOutLinks) {
      const el = document.querySelector(sel);
      if (el && isElementVisible(el)) {
        return 'logged_out';
      }
    }

    // 2. ヘッダー・サイドバーの可視「ログイン」「Sign in」ボタン／リンク（チャット本文内は除外）
    const authControls = document.querySelectorAll('button, a');
    for (const el of authControls) {
      if (isInsideChatContent(el)) continue;
      if (!isElementVisible(el)) continue;
      const text = (el.textContent || '').replace(/\s+/g, ' ').trim();
      if (/^(?:ログイン|サインイン|sign\s*in|log\s*in)$/i.test(text)) {
        return 'logged_out';
      }
    }

    // 3. 生成中判定
    if (findActiveStopButton() || isThinkingActive() || isToolExecutionActive()) {
      return 'generating';
    }

    // 4. 入力欄が存在すれば待機状態
    const { el: inputEl } = queryFirst(SELECTORS.chatInput);
    if (inputEl) {
      return 'ready';
    }

    // 入力欄がなく読み込み完了していればセッション切れ扱い
    if (document.readyState === 'complete') {
      return 'logged_out';
    }
  } catch (_) {}
  return 'ready';
}

/**
 * Quill エディタ (div.ql-editor) の現在テキストを改行保持で読み取る
 */
function readEditorText(editor) {
  if (!editor) return '';
  if ('value' in editor && typeof editor.value === 'string') {
    return editor.value;
  }
  const paragraphs = Array.from(editor.querySelectorAll(':scope > p'));
  if (paragraphs.length > 0) {
    return paragraphs.map((p) => (p.textContent || '').replace(/\u200B/g, '')).join('\n');
  }
  if (typeof editor.innerText === 'string' && editor.innerText.length > 0) {
    return editor.innerText.replace(/\r\n/g, '\n');
  }
  return (editor.textContent || '').replace(/\r\n/g, '\n');
}

/**
 * テキストがエディタへ崩れず反映されたか検証する (M4: 長文・改行・コードブロック保護)
 */
function isInjectedTextPreserved(editor, expectedText) {
  const actual = readEditorText(editor);
  const normExpected = expectedText.replace(/\r\n/g, '\n');
  const normActual = actual.replace(/\r\n/g, '\n');
  if (!normActual.trim()) return false;
  if (normActual === normExpected || normActual.trim() === normExpected.trim()) return true;

  const expectedNewlines = (normExpected.match(/\n/g) || []).length;
  const actualNewlines = (normActual.match(/\n/g) || []).length;
  if (expectedNewlines > 0 && actualNewlines < Math.floor(expectedNewlines * 0.8)) {
    return false;
  }
  return normActual.trim().length >= Math.floor(normExpected.trim().length * 0.9);
}

/**
 * キャレットをエディタ内へ維持したまま選択・クリアする（Quill の Selection を壊さないため removeChild は使わない）
 */
function focusAndSelectEditorContent(editor) {
  try {
    if (typeof editor.focus === 'function') {
      editor.focus({ preventScroll: true });
    }
    if (typeof window.getSelection === 'function' && typeof document.createRange === 'function') {
      const sel = window.getSelection();
      if (sel) {
        const range = document.createRange();
        range.selectNodeContents(editor);
        sel.removeAllRanges();
        sel.addRange(range);
      }
    }
  } catch (_) {}
}

/**
 * Trusted Types 安全なエディタ内容クリア（Tier 3 DOM 直接構築時のみノードを除去）
 */
function clearEditorContent(editor, removeNodes = false) {
  focusAndSelectEditorContent(editor);
  try {
    if (readEditorText(editor).length > 0 && typeof document.execCommand === 'function') {
      document.execCommand('delete', false, null);
    }
  } catch (_) {}
  if (removeNodes) {
    while (editor.firstChild) {
      editor.removeChild(editor.firstChild);
    }
  }
}

/**
 * Quill エディタへ長文＋改行＋コードブロックを安全に注入する（非同期検証付き 3 段フォールバック）
 */
async function injectTextIntoGeminiEditor(editor, text) {
  const normalized = text.replace(/\r\n/g, '\n');

  // Tier 1: execCommand('insertText')
  clearEditorContent(editor, false);
  focusAndSelectEditorContent(editor);
  let inserted = false;
  try {
    if (typeof document.execCommand === 'function') {
      inserted = document.execCommand('insertText', false, normalized);
    }
  } catch (_) {
    inserted = false;
  }
  if (inserted) {
    await new Promise((r) => setTimeout(r, 30));
  }
  if (isInjectedTextPreserved(editor, normalized)) {
    return 'execCommand';
  }

  // Tier 2: ClipboardEvent('paste') 合成
  clearEditorContent(editor, false);
  focusAndSelectEditorContent(editor);
  let dispatchedPaste = false;
  try {
    if (typeof DataTransfer === 'function' && typeof ClipboardEvent === 'function') {
      const dt = new DataTransfer();
      dt.setData('text/plain', normalized);
      const pasteEvent = new ClipboardEvent('paste', {
        bubbles: true,
        cancelable: true,
        clipboardData: dt
      });
      editor.dispatchEvent(pasteEvent);
      dispatchedPaste = true;
    }
  } catch (_) {}
  if (dispatchedPaste) {
    await new Promise((r) => setTimeout(r, 60));
  }
  if (isInjectedTextPreserved(editor, normalized)) {
    return 'paste';
  }

  // Tier 3: Trusted Types 安全な <p> 行ノード構築
  clearEditorContent(editor, true);
  const lines = normalized.split('\n');
  for (const line of lines) {
    const p = document.createElement('p');
    if (line.length === 0) {
      p.appendChild(document.createElement('br'));
    } else {
      p.textContent = line;
    }
    editor.appendChild(p);
  }
  if (editor.classList) {
    editor.classList.remove('ql-blank');
  }
  editor.dispatchEvent(new Event('input', { bubbles: true }));
  editor.dispatchEvent(new Event('change', { bubbles: true }));
  return 'dom_paragraphs';
}

/**
 * <user-query> から重複テキストを除去してユーザー発言本文を抽出する (M3 実測)
 */
function extractUserQueryText(el) {
  if (!el) return '';
  const primaryQueryText = el.querySelector('.query-text');
  const lineScope = primaryQueryText || el;
  const lineNodes = Array.from(lineScope.querySelectorAll('.query-text-line'));
  if (lineNodes.length > 0) {
    return lineNodes
      .map((p) => (p.textContent || '').replace(/\r\n/g, '\n'))
      .join('\n')
      .replace(/^[\r\n]+|[\r\n]+$/g, '');
  }

  const clone = (primaryQueryText || el).cloneNode(true);
  clone.querySelectorAll('.cdk-visually-hidden, .sr-only, button, [role="button"], mat-icon').forEach((n) => n.remove());
  const raw = (typeof clone.innerText === 'string' && clone.innerText.length > 0)
    ? clone.innerText
    : (clone.textContent || '');
  const trimmed = raw
    .replace(/\r\n/g, '\n')
    .replace(/^[\s\uFEFF\xA0\u3000]+|[\s\uFEFF\xA0\u3000]+$/g, '');

  if (trimmed.length >= 2 && trimmed.length % 2 === 0) {
    const half = trimmed.length / 2;
    if (trimmed.slice(0, half) === trimmed.slice(half)) {
      return trimmed.slice(0, half);
    }
  }
  const lines = trimmed.split('\n');
  if (lines.length >= 2 && lines.length % 2 === 0) {
    const mid = lines.length / 2;
    const firstHalf = lines.slice(0, mid).join('\n').trim();
    const secondHalf = lines.slice(mid).join('\n').trim();
    if (firstHalf && firstHalf === secondHalf) {
      return firstHalf;
    }
  }
  return trimmed;
}

/**
 * <model-response> からノイズを除外して応答本文とフォローアップ選択肢を抽出する (M3 実測)
 */
function extractModelResponse(el) {
  if (!el) return { text: '', options: [] };
  const contentRoot = el.querySelector('message-content') || el.querySelector('.markdown') || el;

  const options = [];
  const chipBtns = Array.from(contentRoot.querySelectorAll('elicitations button.elicitation-item, elicitations button'));
  for (const btn of chipBtns) {
    const cloneBtn = btn.cloneNode(true);
    cloneBtn.querySelectorAll('mat-icon, svg, .cdk-visually-hidden, .sr-only').forEach((n) => n.remove());
    const label = (cloneBtn.textContent || '').replace(/\s+/g, ' ').trim();
    if (label.length >= 1 && label.length <= 120 && !options.includes(label)) {
      options.push(label);
    }
  }

  const clone = contentRoot.cloneNode(true);
  clone
    .querySelectorAll(
      'elicitations, .code-block-decoration, thinking-overlay, model-thoughts, ' +
      'sources-list, source-footnote, message-actions, .response-container-header, ' +
      '.response-container-footer, .cdk-visually-hidden, .sr-only, button, mat-icon'
    )
    .forEach((n) => n.remove());

  const raw = (typeof clone.innerText === 'string' && clone.innerText.length > 0)
    ? clone.innerText
    : (clone.textContent || '');

  const text = raw
    .replace(/\r\n/g, '\n')
    .replace(/^[\s\uFEFF\xA0\u3000]+/, '')
    .replace(/[\s\uFEFF\xA0\u3000]+$/, '');

  return { text, options };
}

function isDomainOrSub(host, domain) {
  return host === domain || host.endsWith(`.${domain}`);
}

/**
 * 現在開いている Gemini の会話タイトルまたは Gem 名を抽出する (Issue #94)
 * - Gemini 本ドメイン以外（アカウント管理・ログイン等）では DOM に一切接触せず null を返す
 * - 安定して取得できない場合や新規未開始チャットでは null を返す（無理な推測はしない）
 */
function extractGeminiChatTitle(modelName = null) {
  if (!isPrimaryGeminiHost()) {
    try { delete window.__GEMINI_CONV_TITLE_CACHE__; } catch (_) {}
    return null;
  }
  try {
    if (detectSessionState() === 'logged_out') {
      try { delete window.__GEMINI_CONV_TITLE_CACHE__; } catch (_) {}
      return null;
    }

    const modelLower = (modelName || '').trim().toLowerCase();
    const GENERIC_LABELS = new Set([
      'gemini', 'google gemini', 'gemini - session', 'menu', 'メニュー',
      'settings', '設定', '新しいチャット', 'new chat', 'recent', '最近',
      'gems', 'gem マネージャー', 'gem manager', 'pro', 'flash', 'thinking',
      '高速モード', '思考モード', '自動モード'
    ]);

    const extractCleanText = (el) => {
      if (!el) return '';
      const clone = el.cloneNode(true);
      clone.querySelectorAll('mat-icon, svg, .cdk-visually-hidden, .sr-only, [aria-hidden="true"]').forEach(n => n.remove());
      return (clone.textContent || '').replace(/\s+/g, ' ').trim();
    };

    const isValidTitle = (el, text, { allowHidden = false } = {}) => {
      if (!text || text.length < 1 || text.length > 100) return false;
      if (text.startsWith('__MASCOT_') || text.startsWith('__MUSE_')) return false;
      const lower = text.toLowerCase();
      if (GENERIC_LABELS.has(lower)) return false;
      if (modelLower && lower === modelLower) return false;
      if (el) {
        if (!allowHidden && !isElementVisible(el)) return false;
        if (isInsideChatContent(el)) return false;
        if (el.closest('[role="dialog"], [aria-modal="true"]')) return false;
      }
      return true;
    };

    const pathname = ((typeof window !== 'undefined' && window.location && window.location.pathname) || '').trim();
    const normPath = pathname.replace(/\/+$/, '');
    const convMatch = pathname.match(/\/(?:app|gem\/[^/]+)\/([a-zA-Z0-9_-]{6,})/);
    const activeConvId = convMatch ? convMatch[1] : null;

    // サイドバーが開いている間に会話ID→タイトルをパッシブキャッシュ（後でサイドバーを閉じても維持）
    const titleCache = (window.__GEMINI_CONV_TITLE_CACHE__ = window.__GEMINI_CONV_TITLE_CACHE__ || {});
    const cacheTitle = (convId, title) => {
      if (!convId || !title) return;
      const keys = Object.keys(titleCache);
      if (keys.length >= 200 && !(convId in titleCache)) {
        delete titleCache[keys[0]];
      }
      titleCache[convId] = title;
    };
    try {
      const navLinks = document.querySelectorAll('a[href*="/app/"], a[href*="/gem/"]');
      for (const link of navLinks) {
        const href = link.getAttribute('href') || '';
        const m = href.match(/\/(?:app|gem\/[^/]+)\/([a-zA-Z0-9_-]{6,})/);
        if (!m) continue;
        const t = extractCleanText(link);
        if (isValidTitle(link, t, { allowHidden: true })) {
          cacheTitle(m[1], t);
        }
      }
    } catch (_) {}

    // 1. トップバーのアクティブ会話タイトル（狭幅・サイドバー折りたたみ時でも可視の場合）
    const topBarSelectors = [
      'top-bar-actions [data-test-id="conversation-title"]',
      'top-bar-actions .conversation-title',
      'conversation-actions-menu .conversation-title',
      '[data-test-id="conversation-title"]',
      'header .conversation-title',
    ];
    for (const sel of topBarSelectors) {
      let nodes = [];
      try { nodes = Array.from(document.querySelectorAll(sel)); } catch (_) {}
      for (const el of nodes) {
        // サイドバー内の会話一覧アイテムは優先度2で選択中のみ拾うため除外
        if (el.closest('side-navigation-content, mat-sidenav, nav, [data-test-id="conversations-list"]')) continue;
        const text = extractCleanText(el);
        if (isValidTitle(el, text)) {
          if (activeConvId) cacheTitle(activeConvId, text);
          return text;
        }
      }
    }

    // 2. 現在の URL (/app/<convId> または /gem/<gemId>/<convId>) に一致する選択中サイドナビ項目またはキャッシュ
    if (activeConvId) {
      const selectedNavSelectors = [
        `a[href*="${activeConvId}"] .conversation-title`,
        `a[href*="${activeConvId}"]`,
        '[data-test-id="conversation"].selected .conversation-title',
        '.conversation.selected .conversation-title',
        '[aria-current="page"] .conversation-title',
      ];
      for (const sel of selectedNavSelectors) {
        let nodes = [];
        try { nodes = Array.from(document.querySelectorAll(sel)); } catch (_) {}
        for (const el of nodes) {
          const text = extractCleanText(el);
          if (isValidTitle(el, text, { allowHidden: true })) {
            cacheTitle(activeConvId, text);
            return text;
          }
        }
      }
      // サイドバー折りたたみ等で「最近のチャット」が DOM からアンマウントされた場合はキャッシュから復元
      if (titleCache[activeConvId]) {
        return titleCache[activeConvId];
      }
    }

    // 3. Gem 専用ページ (/gem/<id>) の Gem 名
    if (/\/gem\/[^/]+/i.test(pathname)) {
      const gemTitleSelectors = [
        '[data-test-id="bot-name"]',
        '[data-test-id="gem-name"]',
        'bot-info h1',
        '.bot-name',
        '.gem-title',
      ];
      for (const sel of gemTitleSelectors) {
        let nodes = [];
        try { nodes = Array.from(document.querySelectorAll(sel)); } catch (_) {}
        for (const el of nodes) {
          const text = extractCleanText(el);
          if (isValidTitle(el, text)) return text;
        }
      }
    }

    // 4. 新規チャット画面 (/app または /) で入力欄が存在する場合は「新しいチャット」を明示返却
    const isNewChatRoute = normPath === '' || normPath === '/' || /^\/app$/i.test(normPath) || /^\/u\/\d+\/app$/i.test(normPath);
    if (isNewChatRoute && queryFirst(SELECTORS.chatInput).el) {
      return '新しいチャット';
    }

    return null;
  } catch (_) {
    return null;
  }
}

function inspectGeminiPageDiagnostics(hasInput, challenge, explicitLoggedOut) {
  let urlPath = '';
  let protocol = '';
  let hostname = '';
  let pathname = '';
  try {
    if (typeof window !== 'undefined' && window.location) {
      protocol = (window.location.protocol || '').toLowerCase();
      hostname = (window.location.hostname || '').toLowerCase();
      pathname = (window.location.pathname || '').toString();
      if (protocol === 'http:' || protocol === 'https:') {
        urlPath = `${window.location.origin}${pathname}`.slice(0, 120);
      } else {
        urlPath = `${protocol}//${hostname}${pathname}`.slice(0, 120);
      }
    }
  } catch (_) {}

  const docTitle = (typeof document !== 'undefined' && document.title ? String(document.title) : '')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 80);
  const readyState = (typeof document !== 'undefined' && typeof document.readyState === 'string')
    ? document.readyState
    : 'unknown';

  let httpStatus = null;
  try {
    if (typeof performance !== 'undefined' && typeof performance.getEntriesByType === 'function') {
      const navEntries = performance.getEntriesByType('navigation');
      if (navEntries && navEntries.length > 0 && typeof navEntries[0].responseStatus === 'number' && navEntries[0].responseStatus > 0) {
        httpStatus = navEntries[0].responseStatus;
      }
    }
  } catch (_) {}

  const isBrowserErr =
    protocol === 'chrome-error:' || protocol === 'edge-error:' || urlPath.startsWith('about:neterror');

  // 1. 最優先ガード: ChallengeGate / 2FA 検知中はエラーページ扱いしない
  if (challenge && challenge.detected) {
    return {
      url_path: urlPath,
      doc_title: docTitle,
      ready_state: readyState,
      http_status: httpStatus,
      is_explicit_login: false,
      page_error_kind: 'none'
    };
  }

  // 2. WebView2 エラーページは非本ドメインでも chrome_error として分離
  if (isBrowserErr) {
    return {
      url_path: urlPath,
      doc_title: docTitle,
      ready_state: readyState,
      http_status: httpStatus,
      is_explicit_login: false,
      page_error_kind: 'chrome_error'
    };
  }

  // 3. Gemini の認証・ログアウト画面は最優先で保護
  const isAuthHost = !isPrimaryGeminiHost();
  const isExplicitLogin = isAuthHost || !!explicitLoggedOut;
  if (isExplicitLogin || hasInput) {
    return {
      url_path: urlPath,
      doc_title: docTitle,
      ready_state: readyState,
      http_status: httpStatus,
      is_explicit_login: isExplicitLogin,
      page_error_kind: 'none'
    };
  }

  // 4. Gemini 本ドメイン上で入力欄なし・未ログイン表示なし・未チャレンジ時の明確な 5xx のみ検知
  let pageErrorKind = 'none';
  if (typeof httpStatus === 'number' && httpStatus >= 500 && httpStatus <= 599) {
    pageErrorKind = 'http_5xx';
  } else {
    const titleIs5xx =
      /\b(500|502|503|504)\b/i.test(docTitle) ||
      /(internal server error|bad gateway|service unavailable|gateway timeout|server error|サーバーエラー|内部サーバーエラー)/i.test(docTitle);
    let bodyIs5xx = false;
    if (!titleIs5xx && typeof document !== 'undefined' && document.body) {
      const rawBody = (document.body.innerText || document.body.textContent || '').replace(/\s+/g, ' ').trim();
      if (rawBody.length > 0 && rawBody.length <= 2000) {
        const snippet = rawBody.slice(0, 600);
        bodyIs5xx =
          /\b(500|502|503|504)\b[\s\S]{0,80}(error|internal|server|gateway|unavailable|エラー|問題|申し訳)/i.test(snippet) ||
          /(internal server error|bad gateway|service unavailable|gateway timeout|サーバーエラー|内部サーバーエラー)/i.test(snippet);
      }
    }
    if (titleIs5xx || bodyIs5xx) {
      pageErrorKind = 'http_5xx';
    }
  }

  return {
    url_path: urlPath,
    doc_title: docTitle,
    ready_state: readyState,
    http_status: httpStatus,
    is_explicit_login: false,
    page_error_kind: pageErrorKind
  };
}

function hasExplicitGeminiLoggedOutUi() {
  try {
    if (!isPrimaryGeminiHost()) return true;
    for (const sel of SELECTORS.loggedOutLinks) {
      const el = document.querySelector(sel);
      if (el && isElementVisible(el)) return true;
    }
    const authControls = document.querySelectorAll('button, a');
    for (const el of authControls) {
      if (isInsideChatContent(el)) continue;
      if (!isElementVisible(el)) continue;
      const text = (el.textContent || '').replace(/\s+/g, ' ').trim();
      if (/^(?:ログイン|サインイン|sign\s*in|log\s*in)$/i.test(text)) {
        return true;
      }
    }
  } catch (_) {}
  return false;
}

const geminiAdapter = {
  providerKey: 'gemini',
  sessionTitle: 'Gemini - Session',
  defaultOrigin: 'https://gemini.google.com/',

  isAllowedHost(hostname) {
    const h = String(hostname || '').toLowerCase();
    return (
      isDomainOrSub(h, 'gemini.google.com') ||
      h === 'accounts.google.com' ||
      h === 'myaccount.google.com' ||
      h === 'consent.google.com' ||
      h === 'accounts.youtube.com'
    );
  },

  detectChallenge() {
    return detectGeminiChallenge();
  },

  extractModelName,
  detectSessionState,

  extractAvatarName() {
    return null;
  },

  extractChatTitle() {
    if (!isPrimaryGeminiHost()) return null;
    return extractGeminiChatTitle(extractModelName());
  },

  async getAvatarState() {
    try {
      const challenge = detectGeminiChallenge();
      if (!isPrimaryGeminiHost()) {
        return {
          state: 'idle',
          statusText: '未ログイン',
          is_generating: false,
          session_state: 'logged_out',
          model_name: null,
          chat_title: null,
          challenge,
          source: 'gemini_non_primary_host'
        };
      }
      const modelName = extractModelName();
      const stopBtn = findActiveStopButton();
      const thinking = isThinkingActive();
      const toolActive = isToolExecutionActive();
      const sessionState = detectSessionState();
      const chatTitle = sessionState === 'logged_out' ? null : extractGeminiChatTitle(modelName);

      if (toolActive) {
        return {
          state: 'making_something',
          statusText: 'ツールを実行中...',
          is_generating: true,
          session_state: 'generating',
          model_name: modelName,
          chat_title: chatTitle,
          challenge,
          source: 'gemini_tool'
        };
      }

      if (stopBtn || thinking) {
        return {
          state: 'working',
          statusText: thinking && !stopBtn ? '思考中...' : '回答を生成中...',
          is_generating: true,
          session_state: 'generating',
          model_name: modelName,
          chat_title: chatTitle,
          challenge,
          source: stopBtn ? 'gemini_stop_btn' : 'gemini_thinking'
        };
      }

      const lastSentAt = Number(window.__GEMINI_LAST_SENT_AT__) || 0;
      if (lastSentAt > 0 && (Date.now() - lastSentAt) < 2500) {
        return {
          state: 'waking',
          statusText: '送信中...',
          is_generating: true,
          session_state: 'generating',
          model_name: modelName,
          chat_title: chatTitle,
          challenge,
          source: 'gemini_waking'
        };
      }

      return {
        state: 'idle',
        statusText: sessionState === 'logged_out' ? '未ログイン' : '待機中',
        is_generating: false,
        session_state: sessionState,
        model_name: modelName,
        chat_title: chatTitle,
        challenge,
        source: 'gemini_idle'
      };
    } catch (_) {
      return {
        state: 'idle',
        statusText: '',
        is_generating: false,
        session_state: 'ready',
        model_name: null,
        chat_title: null,
        challenge: { detected: false, kind: 'none', reason: '', url: '', matched_selector: '' },
        source: 'error'
      };
    }
  },

  async checkHealth() {
    const initialChallenge = detectGeminiChallenge();
    if (!isPrimaryGeminiHost()) {
      const pageDiag = inspectGeminiPageDiagnostics(false, initialChallenge, false);
      const isErr = pageDiag.page_error_kind === 'chrome_error';
      return {
        avatar_name: null,
        avatar_state: 'idle',
        model_name: null,
        chat_title: null,
        session_state: isErr ? 'error' : 'logged_out',
        avatar_src: '',
        challenge: initialChallenge,
        page_diag: pageDiag,
        r1_avatar: { ok: false, selector: 'local-video-pack' },
        r2_messages: { ok: false, count: 0, selector: 'non-primary-host' },
        r3_input: { ok: false, selector: 'non-primary-host' },
        r5_limit: { ok: false, cached: false, selector: 'none' }
      };
    }
    const mFound = queryAllFirst(SELECTORS.messageItems);
    const iFound = queryFirst(SELECTORS.chatInput);
    const modelName = extractModelName();
    const avatarStateInfo = await this.getAvatarState();
    const challenge = avatarStateInfo.challenge || initialChallenge;
    const explicitLoggedOut = hasExplicitGeminiLoggedOutUi();
    const pageDiag = inspectGeminiPageDiagnostics(!!iFound.el, challenge, explicitLoggedOut);
    let sessionState = avatarStateInfo.session_state || detectSessionState();
    if (!explicitLoggedOut && !iFound.el && (pageDiag.page_error_kind === 'http_5xx' || pageDiag.page_error_kind === 'chrome_error')) {
      sessionState = 'error';
    }
    const chatTitle = avatarStateInfo && 'chat_title' in avatarStateInfo
      ? avatarStateInfo.chat_title
      : null;

    return {
      avatar_name: null,
      avatar_state: avatarStateInfo.state,
      model_name: modelName,
      chat_title: chatTitle,
      session_state: sessionState,
      avatar_src: '',
      challenge,
      page_diag: pageDiag,
      r1_avatar: {
        ok: false,
        selector: 'local-video-pack'
      },
      r2_messages: {
        ok: sessionState !== 'logged_out' && sessionState !== 'error' && (mFound.list.length > 0 || !!iFound.el),
        count: mFound.list.length,
        selector: mFound.selector || 'none'
      },
      r3_input: {
        ok: sessionState !== 'logged_out' && sessionState !== 'error' && !!iFound.el,
        selector: iFound.selector || 'none'
      },
      r5_limit: {
        ok: !!modelName || sessionState === 'ready' || sessionState === 'generating',
        cached: false,
        selector: modelName ? 'bard-mode-menu-button' : 'none'
      }
    };
  },

  async getAvatarVideoBase64() {
    throw new Error('UNSUPPORTED_DOM: Gemini Web にはアバター動画要素がありません（ローカル動画を使用します）');
  },

  collectAllMessages() {
    if (!isPrimaryGeminiHost()) {
      throw new Error('UNSUPPORTED_OR_UNAUTH: Gemini 本ドメイン以外ではメッセージ抽出を実行しません');
    }
    const { list: messageEls } = queryAllFirst(SELECTORS.messageItems);
    const { el: inputEl } = queryFirst(SELECTORS.chatInput);
    const sessionState = detectSessionState();

    if (messageEls.length === 0 && (!inputEl || sessionState === 'logged_out')) {
      throw new Error('UNSUPPORTED_OR_UNAUTH: Gemini チャットの画面構造が見つからないか未ログイン状態です');
    }

    const messages = [];
    for (const el of messageEls) {
      const tag = (el.tagName || '').toLowerCase();
      if (tag === 'user-query') {
        const text = extractUserQueryText(el);
        if (text.length > 0) {
          messages.push({ role: 'user', text });
        }
      } else if (tag === 'model-response') {
        const { text, options } = extractModelResponse(el);
        if (text.length > 0) {
          const msgObj = { role: 'assistant', text };
          if (options.length > 0) {
            msgObj.options = options;
          }
          messages.push(msgObj);
        }
      }
    }
    return messages;
  },

  async getMessages(limit = 5) {
    const messages = this.collectAllMessages();
    const parsedLimit = Number(limit) || 5;
    return messages.slice(-parsedLimit);
  },

  /**
   * 末尾ユーザーメッセージの配信状態検知（Gemini Web 向け共通契約マッピング, Issue #113）
   */
  detectDeliveryStatus(allMessages) {
    if (!Array.isArray(allMessages) || allMessages.length === 0) {
      return { delivery_status: 'ok', delivery_detail: null };
    }
    const lastMsg = allMessages[allMessages.length - 1];
    if (!lastMsg || lastMsg.role !== 'user') {
      return { delivery_status: 'ok', delivery_detail: null };
    }

    const isInsideConversation = (node) => {
      if (!node || typeof node.closest !== 'function') return false;
      return !!node.closest('user-query, model-response');
    };

    try {
      const alertEls = Array.from(
        document.querySelectorAll(
          '[role="alert"], .mat-mdc-snack-bar-container, .mdc-snackbar__label, .error-message, [data-test-id*="error" i]'
        )
      );
      const failPattern = /(送信できませんでした|送信に失敗|配信が確認されていません|エラーが発生しました|問題が発生しました|ネットワーク.*エラー|failed\s+to\s+send|couldn't\s+send|something\s+went\s+wrong|unable\s+to\s+send|network\s+error)/i;
      for (const el of alertEls) {
        if (!el || !isElementVisible(el) || isInsideConversation(el)) continue;
        const txt = (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim();
        if (txt && txt.length <= 200 && failPattern.test(txt)) {
          return { delivery_status: 'failed', delivery_detail: txt.slice(0, 80) };
        }
      }
    } catch (_) {}

    try {
      const userQueries = document.querySelectorAll('user-query');
      const lastUserEl = userQueries.length > 0 ? userQueries[userQueries.length - 1] : null;
      if (lastUserEl) {
        if (
          lastUserEl.getAttribute('aria-busy') === 'true' ||
          lastUserEl.querySelector('[aria-busy="true"], [data-status="sending"]')
        ) {
          return { delivery_status: 'sending', delivery_detail: 'user-query:sending' };
        }
      }
    } catch (_) {}

    return { delivery_status: 'ok', delivery_detail: null };
  },

  async getMessagesMeta(limit = 5, includeMessages = false) {
    const allMessages = this.collectAllMessages();
    const parsedLimit = Number(limit) || 5;

    let assistantCount = 0;
    let userCount = 0;
    let lastUserIndex = -1;
    let lastAssistantIndex = -1;
    let latestAssistant = null;

    for (let i = 0; i < allMessages.length; i++) {
      const m = allMessages[i];
      if (m.role === 'user') {
        userCount += 1;
        lastUserIndex = i;
      } else if (m.role === 'assistant') {
        assistantCount += 1;
        lastAssistantIndex = i;
        latestAssistant = m;
      }
    }

    const pathname = (typeof window !== 'undefined' && window.location && window.location.pathname) || '';
    const url = (typeof window !== 'undefined' && window.location && window.location.href) || '';
    const delivery = this.detectDeliveryStatus(allMessages);
    const isGenerating = !!findActiveStopButton() || isThinkingActive() || isToolExecutionActive();

    return {
      total_count: allMessages.length,
      assistant_count: assistantCount,
      user_count: userCount,
      last_user_index: lastUserIndex,
      last_assistant_index: lastAssistantIndex,
      latest_assistant: latestAssistant,
      messages: includeMessages ? allMessages.slice(-parsedLimit) : [],
      pathname,
      url,
      delivery_status: delivery.delivery_status,
      delivery_detail: delivery.delivery_detail,
      is_generating: isGenerating
    };
  },

  async inspectLatestMessage() {
    const challenge = detectGeminiChallenge();
    if (!isPrimaryGeminiHost()) {
      return {
        url: window.location.href,
        pathname: window.location.pathname,
        modelName: null,
        sessionState: 'logged_out',
        challenge,
        stopButtonActive: false,
        thinkingActive: false,
        toolActive: false,
        messageCount: 0,
        recent: []
      };
    }
    const { list: messageEls } = queryAllFirst(SELECTORS.messageItems);
    const modelName = extractModelName();
    const sessionState = detectSessionState();
    return {
      url: window.location.href,
      pathname: window.location.pathname,
      modelName,
      sessionState,
      challenge,
      stopButtonActive: !!findActiveStopButton(),
      thinkingActive: isThinkingActive(),
      toolActive: isToolExecutionActive(),
      messageCount: messageEls.length,
      recent: this.collectAllMessages().slice(-5)
    };
  },

  async sendMessage(text, options = {}) {
    if (!text || typeof text !== 'string' || !text.trim()) {
      throw new Error('Message text is empty');
    }

    const challenge = detectGeminiChallenge();
    if (challenge && challenge.detected) {
      throw new Error(`CHALLENGE_DETECTED: ${challenge.reason || '確認画面を検知しました'}`);
    }

    if (!isPrimaryGeminiHost()) {
      throw new Error('UNAUTH: Gemini 本ドメイン以外では自動入力・送信を行いません');
    }

    if (detectSessionState() === 'logged_out') {
      throw new Error('UNAUTH: Gemini Web にログインしていません');
    }

    const { el: editor } = queryFirst(SELECTORS.chatInput);
    if (!editor) {
      throw new Error('UNSUPPORTED_DOM: 未対応の画面構造です（入力欄が見つかりません）');
    }

    const beforeUserCount = document.querySelectorAll('user-query').length;
    const beforeTotalCount = queryAllFirst(SELECTORS.messageItems).list.length;
    const beforePathname = (typeof window !== 'undefined' && window.location && window.location.pathname) || '';

    // 送信直前の診断メタ情報（会話本文・自由文言は一切含めない・Issue #134）
    const preVisibilityState = typeof document.visibilityState === 'string' ? document.visibilityState : 'unknown';
    const preHasFocus = typeof document.hasFocus === 'function' ? !!document.hasFocus() : false;
    const preSessionState = detectSessionState();
    let preStateEnum = 'unknown';
    try {
      if (typeof this.getAvatarState === 'function') {
        const st = await Promise.race([
          Promise.resolve(this.getAvatarState()),
          new Promise((resolve) => setTimeout(() => resolve(null), 250))
        ]);
        if (st && typeof st.state === 'string') {
          preStateEnum = st.state;
        }
      }
    } catch (_) {}

    try {
      window.dispatchEvent(new Event('online'));
    } catch (_) {}
    try {
      window.dispatchEvent(new Event('focus'));
    } catch (_) {}
    try {
      document.dispatchEvent(new Event('visibilitychange'));
    } catch (_) {}

    const injectMethod = await injectTextIntoGeminiEditor(editor, text);

    const postInjectWaitMs = Math.max(10, Number(options?.postInjectWaitMs) || 180);
    await new Promise((r) => setTimeout(r, postInjectWaitMs));

    // 送信ボタン探索（停止ボタンは絶対に押さない）
    let clickedSend = false;
    const { el: sendBtn } = queryFirst(SELECTORS.sendButton);
    const sendBtnDisabledAtCheck = sendBtn && !isStopButtonElement(sendBtn) ? !!sendBtn.disabled : null;
    if (sendBtn && !isStopButtonElement(sendBtn) && !sendBtn.disabled && isElementVisible(sendBtn)) {
      sendBtn.click();
      clickedSend = true;
    } else {
      editor.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true })
      );
    }

    window.__GEMINI_LAST_SENT_AT__ = Date.now();
    try {
      window.dispatchEvent(new Event('focus'));
    } catch (_) {}

    // 送信反映検証（タイムアウトしても二重送信防止のため絶対に自動再送信しない）
    const verifyIntervalMs = Math.max(10, Number(options?.verifyIntervalMs) || 200);
    const verifyTimeoutMs = Math.max(verifyIntervalMs, Number(options?.verifyTimeoutMs) || 5000);
    const maxSteps = Math.ceil(verifyTimeoutMs / verifyIntervalMs);

    for (let i = 0; i < maxSteps; i++) {
      await new Promise((r) => setTimeout(r, verifyIntervalMs));
      const afterUserCount = document.querySelectorAll('user-query').length;
      const afterTotalCount = queryAllFirst(SELECTORS.messageItems).list.length;
      const currentEditorText = readEditorText(editor).trim();
      const stopNow = !!findActiveStopButton();
      const currentPathname = (typeof window !== 'undefined' && window.location && window.location.pathname) || '';

      if (
        afterUserCount > beforeUserCount ||
        afterTotalCount > beforeTotalCount ||
        currentEditorText === '' ||
        stopNow ||
        (beforePathname && currentPathname && currentPathname !== beforePathname)
      ) {
        return {
          success: true,
          verified: true,
          injectMethod,
          clickedSend,
          sendMethod: clickedSend ? 'button' : 'enter',
          waitedMs: postInjectWaitMs,
          preVisibilityState,
          preHasFocus,
          preStateEnum,
          preSessionState,
          sendBtnDisabledAtCheck,
          textLength: text.length,
          textSent: text
        };
      }
    }

    throw new Error(
      `SEND_VERIFY_FAILED: 送信後にメッセージの反映を確認できませんでした（二重送信防止のため再送信しません） (pre_vis=${preVisibilityState}, pre_focus=${preHasFocus}, pre_state=${preStateEnum}, pre_session=${preSessionState}, btn_disabled=${sendBtnDisabledAtCheck}, send_method=${clickedSend ? 'button' : 'enter'}, waited_ms=${postInjectWaitMs})`
    );
  },

  async fetchUsageLimit() {
    const modelName = extractModelName();
    const sessionState = detectSessionState();
    return {
      plan_name: modelName || 'Gemini',
      model_name: modelName,
      session_state: sessionState,
      used_percent: null,
      remaining_percent: null,
      reset_text: sessionState === 'logged_out'
        ? '未ログイン（セッション画面でログインしてください。ブラウザエラーが出る場合は通常ブラウザで Google アカウント状態をご確認ください）'
        : ''
    };
  },

  async checkChatReady(expectedUrl) {
    const getNormPath = (u) => {
      try {
        const parsed = new URL(u);
        return (parsed.origin + parsed.pathname).replace(/\/+$/, '').toLowerCase();
      } catch (_) {
        return (u || '').trim().split('?')[0].split('#')[0].replace(/\/+$/, '').toLowerCase();
      }
    };
    const currentNorm = getNormPath(window.location.href);
    let urlMatched = true;
    if (expectedUrl) {
      const expNorm = getNormPath(expectedUrl);
      urlMatched = currentNorm === expNorm;
    }
    if (!isPrimaryGeminiHost()) {
      return {
        ready: false,
        urlMatched,
        sessionState: 'logged_out',
        currentUrl: window.location.href
      };
    }
    const { el: editor } = queryFirst(SELECTORS.chatInput);
    const docReady = document.readyState === 'complete' || document.readyState === 'interactive';
    const sessionState = detectSessionState();
    const ready = docReady && !!editor && sessionState !== 'logged_out';

    return {
      ready,
      urlMatched,
      sessionState,
      currentUrl: window.location.href
    };
  },

  inspectReloadSafety() {
    if (!isPrimaryGeminiHost()) {
      return {
        isGenerating: false,
        hasDraft: false,
        draftLength: 0,
        isDialogOpen: false,
        visibilityState: typeof document.visibilityState === 'string' ? document.visibilityState : 'unknown',
        hasFocus: typeof document.hasFocus === 'function' ? !!document.hasFocus() : false,
        currentUrl: window.location.href
      };
    }
    const isGenerating = !!findActiveStopButton() || isThinkingActive() || isToolExecutionActive();
    const { el: editor } = queryFirst(SELECTORS.chatInput);
    const trimmedDraft = readEditorText(editor).trim();
    const isDialogOpen = hasOpenDialog();
    const visibilityState = typeof document.visibilityState === 'string' ? document.visibilityState : 'unknown';
    const hasFocus = typeof document.hasFocus === 'function' ? !!document.hasFocus() : false;
    return {
      isGenerating,
      hasDraft: trimmedDraft.length > 0,
      draftLength: trimmedDraft.length,
      isDialogOpen,
      visibilityState,
      hasFocus,
      currentUrl: window.location.href
    };
  },

  /**
   * サイドバーから既存の Gemini 会話スレッド（/app/<id> のみ、/gem/ は除外）をオンデマンド取得する (Issue #136 Phase 2)
   */
  listThreads(options = {}) {
    if (detectSessionState() === 'logged_out') {
      return { status: 'logged_out', threads: [], currentTitle: null };
    }
    if (!isPrimaryGeminiHost()) {
      return { status: 'error', threads: [], currentTitle: null };
    }
    const maxItems = Math.max(1, Math.min(20, Number(options?.maxItems) || 15));
    const currentOrigin = window.location.origin;
    const currentPath = (window.location.pathname || '').replace(/\/+$/, '');
    const parseAppThreadId = (rawHref) => {
      if (!rawHref || typeof rawHref !== 'string') return null;
      try {
        const u = new URL(rawHref, currentOrigin);
        if (u.origin !== currentOrigin) return null;
        if (u.protocol !== 'https:' && u.protocol !== 'http:') return null;
        // /gem/ は新規会話になり得るため除外し、既存スレッド /app/<id> のみに限定
        const m = u.pathname.match(/^\/app\/([A-Za-z0-9_-]{4,128})\/?$/);
        if (!m) return null;
        return { id: m[1], pathname: `/app/${m[1]}` };
      } catch (_) {
        return null;
      }
    };

    const links = Array.from(
      document.querySelectorAll(
        'side-navigation-content a[href*="/app/"], [data-test-id="conversations-list"] a[href*="/app/"], nav a[href*="/app/"]'
      )
    );
    const seen = new Set();
    const collected = [];
    for (const a of links) {
      const parsed = parseAppThreadId(a.getAttribute('href') || a.href);
      if (!parsed || seen.has(parsed.id)) continue;
      const titleEl = a.querySelector('.conversation-title, [data-test-id="conversation-title"]');
      const rawTitle = ((titleEl ? titleEl.textContent : a.textContent) || '').replace(/\s+/g, ' ').trim();
      if (!rawTitle) continue;
      const isCurrent =
        a.getAttribute('aria-current') === 'page' ||
        a.classList.contains('selected') ||
        parsed.pathname === currentPath;
      seen.add(parsed.id);
      collected.push({ id: parsed.id, title: rawTitle, isCurrent });
    }

    const currentTitle = typeof this.getChatTitle === 'function' ? this.getChatTitle() : null;
    let result = collected.slice(0, maxItems);
    if (!result.some((t) => t.isCurrent)) {
      const currentInAll = collected.find((t) => t.isCurrent);
      if (currentInAll) {
        result = [currentInAll, ...result.slice(0, maxItems - 1)];
      } else {
        const curParsed = parseAppThreadId(window.location.href);
        if (curParsed && currentTitle) {
          result = [{ id: curParsed.id, title: currentTitle, isCurrent: true }, ...result.slice(0, maxItems - 1)];
        }
      }
    }

    return {
      status: result.length > 0 ? 'ok' : 'empty',
      sidebarEmpty: collected.length === 0,
      threads: result,
      currentTitle
    };
  },

  /**
   * 指定された Gemini スレッド ID（/app/<id>）へ切り替える (Issue #136 Phase 2)
   */
  async switchThread(threadId) {
    if (detectSessionState() === 'logged_out') {
      return { success: false, reason: 'logged_out' };
    }
    if (!isPrimaryGeminiHost()) {
      return { success: false, reason: 'invalid_origin' };
    }
    if (typeof threadId !== 'string' || !/^[A-Za-z0-9_-]{4,128}$/.test(threadId.trim())) {
      return { success: false, reason: 'invalid_id' };
    }
    const id = threadId.trim();
    const safety = this.inspectReloadSafety();
    if (safety.hasDraft) {
      return { success: false, reason: 'has_draft' };
    }
    if (safety.isGenerating) {
      return { success: false, reason: 'generating' };
    }

    const currentOrigin = window.location.origin;
    const links = Array.from(
      document.querySelectorAll(
        'side-navigation-content a[href*="/app/"], [data-test-id="conversations-list"] a[href*="/app/"], nav a[href*="/app/"]'
      )
    );
    for (const a of links) {
      try {
        const u = new URL(a.getAttribute('href') || a.href, currentOrigin);
        if (u.origin !== currentOrigin) continue;
        const m = u.pathname.match(/^\/app\/([A-Za-z0-9_-]{4,128})\/?$/);
        if (m && m[1] === id) {
          const titleEl = a.querySelector('.conversation-title, [data-test-id="conversation-title"]');
          const targetTitle = ((titleEl ? titleEl.textContent : a.textContent) || '').replace(/\s+/g, ' ').trim() || null;
          a.click();
          return { success: true, method: 'click', id, title: targetTitle };
        }
      } catch (_) {}
    }

    // DOM にリンクが無い場合のみ、id から厳密検証済みの同一オリジン /app/<id> URL を組み立てて遷移
    try {
      const targetUrl = new URL(`/app/${id}`, currentOrigin);
      if (
        (targetUrl.protocol === 'https:' || targetUrl.protocol === 'http:') &&
        targetUrl.origin === currentOrigin &&
        targetUrl.pathname === `/app/${id}`
      ) {
        window.location.assign(targetUrl.href);
        return { success: true, method: 'navigate', id, title: null };
      }
    } catch (_) {}

    return { success: false, reason: 'not_found' };
  }
};

if (typeof window !== 'undefined' && typeof window.__MASCOT_REGISTER_ADAPTER__ === 'function') {
  window.__MASCOT_REGISTER_ADAPTER__(geminiAdapter);
}
window.__GEMINI_BRIDGE__ = window.__MASCOT_BRIDGE__ || geminiAdapter;
