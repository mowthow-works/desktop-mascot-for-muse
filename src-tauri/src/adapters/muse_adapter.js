/**
 * adapters/muse_adapter.js
 *
 * Muse (https://muse.ai/?__pwa=1) 専用の薄い DOM アダプタ実装。
 * 共通通信プロトコル・外部リンク遮断・ディスパッチャは bridge_core.js 側へ委譲し、
 * 本ファイルには Muse 固有のセレクタ・抽出・送信・状態判定・利用枠・チャレンジ検知のみを閉じ込める。
 */

window.__MUSE_CACHED_LIMIT__ = window.__MUSE_CACHED_LIMIT__ || null;
window.__MUSE_SESSION_VISIBLE__ = window.__MUSE_SESSION_VISIBLE__ || false;
window.__MUSE_FETCHING_LIMIT__ = window.__MUSE_FETCHING_LIMIT__ || false;

/**
 * §17.2 セレクタの多重化定義
 * アクセシビリティ向け属性 (aria-label, placeholder, .sr-only) を最優先し、
 * 変更されやすいクラス名 (hatch-*, group/msg) は予備候補として定義。
 */
const SELECTORS = {
  avatarVideo: [
    'video[src^="blob:"]',
    'video'
  ],
  messageItems: [
    '[class*="group/msg"]',
    'main [ data-message-id ]'
  ],
  messageBubble: [
    '.prose',
    '[class*="hatch-chat-groupable-bubble"]'
  ],
  chatInput: [
    'textarea[placeholder*="メッセージ"]',
    'textarea[aria-label*="メッセージ"]',
    '[role="textbox"][aria-label*="メッセージ"]',
    'main textarea',
    'textarea:not([readonly])'
  ],
  sendButton: [
    'button[aria-label="送信"]:not([disabled])',
    'button[aria-label*="送信"]:not([disabled])',
    'button[aria-label*="send" i]:not([disabled])',
    'button[type="submit"]:not([disabled])'
  ],
  settingsButton: [
    'button[aria-label="設定"]',
    'button[aria-label*="設定"]',
    'button[title*="設定"]',
    'a[aria-label="設定"]',
    'a[aria-label*="設定"]',
    'a[title*="設定"]',
    'button[aria-label*="settings" i]',
    'button[title*="settings" i]',
    'a[aria-label*="settings" i]',
    'a[title*="settings" i]',
    'button.hatch-dock-reveal-item[aria-label*="設定"]',
    '[role="button"][aria-label*="設定"]',
    '[role="button"][aria-label*="settings" i]',
    '[data-testid*="settings" i]'
  ],
  chatNavButton: [
    'button[aria-label="チャット"]',
    'button[aria-label*="チャット"]',
    'a[aria-label="チャット"]',
    'a[aria-label*="チャット"]',
    'button[aria-label*="chat" i]',
    'a[aria-label*="chat" i]'
  ],
  modalCloseButton: [
    '[role="dialog"] button[aria-label="閉じる"]',
    '[role="dialog"] button[aria-label*="閉じる"]',
    '[role="dialog"] button[aria-label*="close" i]',
    'button[aria-label="閉じる"]',
    'button[aria-label*="close" i]'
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
  // フォールバック: sr-only で「自分:」「アシスタントメッセージ:」を持つ要素の親
  try {
    const srSpans = Array.from(root.querySelectorAll('span.sr-only')).filter(s => {
      const t = (s.textContent || '').trim();
      return t.startsWith('自分:') || t.startsWith('アシスタントメッセージ:');
    });
    if (srSpans.length > 0) {
      return {
        list: srSpans.map(s => s.parentElement).filter(Boolean),
        selector: 'span.sr-only->parentElement'
      };
    }
  } catch (_) {}
  return { list: [], selector: null };
}

/**
 * 要素自身および全祖先が可視状態かを確認する（Issue #147）
 */
function isElementAncestorVisible(el) {
  let cur = el;
  while (cur && cur.nodeType === 1) {
    if (cur.hidden || cur.getAttribute('aria-hidden') === 'true') return false;
    const style = typeof window.getComputedStyle === 'function' ? window.getComputedStyle(cur) : null;
    if (style) {
      if (style.display === 'none' || style.visibility === 'hidden') return false;
      if (style.opacity !== '' && parseFloat(style.opacity) === 0) return false;
    }
    cur = cur.parentElement;
  }
  return true;
}

/**
 * 入力欄（composer）と無関係なナビ/サイドバー/ヘッダー/ダイアログ内のボタンか判定する（Issue #147）
 */
function isUnrelatedStopButtonContainer(btn, chatInput) {
  const container = typeof btn.closest === 'function'
    ? btn.closest('nav, aside, header, [role="menu"], [role="listbox"], [role="dialog"]')
    : null;
  if (!container) return false;
  if (chatInput && typeof container.contains === 'function' && container.contains(chatInput)) {
    return false;
  }
  return true;
}

/**
 * 停止ボタンの誤検知・残存切り分け用の安全な診断文字列を生成する（本文は含めない・Issue #147）
 */
function describeStopButton(btn, chatInput) {
  if (!btn) return null;
  const rawLabel = (btn.getAttribute('aria-label') || btn.getAttribute('title') || '').replace(/\s+/g, ' ').trim();
  const label = rawLabel.replace(/[,;]/g, ' ').slice(0, 24);
  const inMain = typeof btn.closest === 'function' ? !!btn.closest('main') : false;
  const inForm = typeof btn.closest === 'function' ? !!btn.closest('form') : false;
  let rectStr = '0x0';
  try {
    if (typeof btn.getBoundingClientRect === 'function') {
      const r = btn.getBoundingClientRect();
      rectStr = `${Math.round(r.width)}x${Math.round(r.height)}`;
    }
  } catch (_) {}
  let hasEnabledSend = false;
  try {
    const { el: sendBtn } = queryFirst(SELECTORS.sendButton);
    if (sendBtn && !sendBtn.disabled && isElementAncestorVisible(sendBtn)) {
      hasEnabledSend = true;
    }
  } catch (_) {}
  const sameComposer = !!(chatInput && typeof btn.closest === 'function' && chatInput.closest('form') && btn.closest('form') === chatInput.closest('form'));
  return `label=${label || 'none'}|in_main=${inMain}|in_form=${inForm}|same_form=${sameComposer}|has_send=${hasEnabledSend}|rect=${rectStr}`;
}

/**
 * 回答生成中の停止ボタンが有効状態で存在するか検出する (Issue #63, #147)
 * - "Desktop" 等の無関係な単語に含まれる "stop" 部分一致での誤検出を防ぐため単語境界で判定する。
 * - 不可視の祖先要素や入力欄外のナビ/サイドバー/ヘッダー/ダイアログ内ボタンを除外する。
 */
function findActiveStopButton() {
  const { el: chatInput } = queryFirst(SELECTORS.chatInput);
  const buttons = document.querySelectorAll('button[aria-label], button[title]');
  for (const btn of buttons) {
    if (btn.disabled || btn.getAttribute('aria-disabled') === 'true' || btn.hidden) continue;
    if (!isElementAncestorVisible(btn)) continue;
    if (isUnrelatedStopButtonContainer(btn, chatInput)) continue;
    const label = `${btn.getAttribute('aria-label') || ''} ${btn.getAttribute('title') || ''}`.trim();
    if (!label) continue;
    if (/停止/.test(label) || /(?:^|[\s_-])stop(?:$|[\s_-])/i.test(label)) {
      return btn;
    }
  }
  return null;
}

function triggerReactClick(el) {
  if (!el) return;
  try { el.click(); } catch (_) {}
  const opts = { bubbles: true, cancelable: true };
  try {
    if (typeof PointerEvent === 'function') {
      el.dispatchEvent(new PointerEvent('pointerdown', opts));
    }
    el.dispatchEvent(new MouseEvent('mousedown', opts));
    if (typeof PointerEvent === 'function') {
      el.dispatchEvent(new PointerEvent('pointerup', opts));
    }
    el.dispatchEvent(new MouseEvent('mouseup', opts));
    el.dispatchEvent(new MouseEvent('click', opts));
  } catch (_) {}
  const reactKey = Object.keys(el).find(k => k.startsWith('__reactProps$'));
  if (reactKey && typeof el[reactKey]?.onClick === 'function') {
    try {
      el[reactKey].onClick({
        preventDefault() {},
        stopPropagation() {},
        currentTarget: el,
        target: el,
        nativeEvent: new MouseEvent('click')
      });
    } catch (_) {}
  }
}

function isElementVisible(el) {
  if (!el || el.hidden) return false;
  if (el.getAttribute && el.getAttribute('aria-hidden') === 'true') return false;
  const style = typeof window.getComputedStyle === 'function' ? window.getComputedStyle(el) : null;
  if (style && (style.display === 'none' || style.visibility === 'hidden')) return false;
  return true;
}

function hasOpenDialog() {
  const dialogs = Array.from(document.querySelectorAll('[role="dialog"], [aria-modal="true"]'));
  return dialogs.some(isElementVisible);
}

function isInsideChatContent(el) {
  return !!el && !!el.closest('[class*="prose" i], [class*="group/msg" i], [role="log"], textarea');
}

function getUsageLimitScopes() {
  const dialogs = Array.from(document.querySelectorAll('[role="dialog"], [aria-modal="true"]')).filter(
    isElementVisible
  );
  if (dialogs.length > 0) {
    return dialogs.reverse();
  }
  const pathname = (typeof window !== 'undefined' && window.location && window.location.pathname) || '';
  if (/^\/settings(?:\/|$)/i.test(pathname) && document.body) {
    return [document.body];
  }
  return [];
}

function extractScopeLimitText(scope) {
  if (!scope) return '';
  if (scope === document.body) {
    const clone = scope.cloneNode(true);
    clone
      .querySelectorAll('[class*="prose" i], [class*="group/msg" i], [role="log"], textarea')
      .forEach((node) => node.remove());
    return clone.innerText || clone.textContent || '';
  }
  return scope.innerText || scope.textContent || '';
}

function clampLimitPercent(raw) {
  const num = parseFloat(raw);
  if (!Number.isFinite(num)) return null;
  return Math.max(0, Math.min(100, Math.round(num)));
}

function extractTextLimitFields(txt, state) {
  if (!txt) return;
  if (state.usedPercent === null) {
    const mUsed = txt.match(/(\d+(?:\.\d+)?)\s*%\s*(?:使用済み|使用|used|consumed)/i);
    if (mUsed) {
      const p = clampLimitPercent(mUsed[1]);
      if (p !== null) {
        state.usedPercent = p;
        if (state.remainingPercent === null) {
          state.remainingPercent = Math.max(0, 100 - p);
        }
      }
    }
  }
  if (state.remainingPercent === null) {
    const mRem1 = txt.match(/(?:残り|残|remaining|left)\s*[:：]?\s*(\d+(?:\.\d+)?)\s*%/i);
    const mRem2 = txt.match(/(\d+(?:\.\d+)?)\s*%\s*(?:残り|残|remaining|left)/i);
    const matchedRem = mRem1 ? mRem1[1] : (mRem2 ? mRem2[1] : null);
    if (matchedRem !== null) {
      const p = clampLimitPercent(matchedRem);
      if (p !== null) {
        state.remainingPercent = p;
        if (state.usedPercent === null) {
          state.usedPercent = Math.max(0, 100 - p);
        }
      }
    }
  }
  if (!state.resetText) {
    const mReset = txt.match(
      /(\d+週間の上限は[^\n。]*リセットされます|\d+月\d+日にリセットされます|リセット\s*[:：]\s*[^\n。]+)/
    );
    if (mReset) {
      state.resetText = mReset[1].trim();
    }
  }
}

function scanDomForLimit() {
  const scopes = getUsageLimitScopes();
  if (scopes.length === 0) return null;

  let partialResult = null;

  for (const scope of scopes) {
    const state = {
      planName: '',
      usedPercent: null,
      remainingPercent: null,
      resetText: ''
    };

    const planCandidates = Array.from(
      scope.querySelectorAll('span.text-body.text-text-primary, [class*="plan" i]')
    );
    for (const planEl of planCandidates) {
      if (isInsideChatContent(planEl)) continue;
      const t = (planEl.textContent || '').trim();
      if (t.includes('プラン') || t.includes('Plan') || t.includes('Free') || t.includes('無料') || t.includes('Pro')) {
        state.planName = t;
        break;
      }
    }

    // 明示テキスト（「1%使用済み」「残り 72%」等）を設定ダイアログ内から最優先で抽出 (Issue #71)
    const scopeText = extractScopeLimitText(scope);
    extractTextLimitFields(scopeText, state);

    // 補助: 個別テキストノード走査（TreeWalker）
    if (state.usedPercent === null || state.remainingPercent === null || !state.resetText) {
      const walker = document.createTreeWalker(scope, NodeFilter.SHOW_TEXT);
      let node;
      while ((node = walker.nextNode())) {
        if (isInsideChatContent(node.parentElement)) continue;
        const txt = (node.textContent || '').trim();
        if (!txt) continue;
        extractTextLimitFields(txt, state);
      }
    }

    // フォールバック: 明示テキストが取得できない場合のみプログレスバー要素の属性・幅を参照
    if (state.usedPercent === null && state.remainingPercent === null) {
      const progressBars = Array.from(scope.querySelectorAll('[role="progressbar"], [class*="progress" i]'));
      for (const bar of progressBars) {
        if (isInsideChatContent(bar) || !isElementVisible(bar)) continue;
        let p = null;
        const valNow = bar.getAttribute('aria-valuenow');
        if (valNow !== null && valNow.trim() !== '') {
          p = clampLimitPercent(valNow);
        } else {
          const wMatch = (bar.getAttribute('style') || '').match(/width\s*:\s*(\d+(?:\.\d+)?)\s*%/i);
          if (wMatch) {
            p = clampLimitPercent(wMatch[1]);
          }
        }

        if (p !== null) {
          const container =
            (bar.parentElement &&
              bar.parentElement.closest(
                '[role="dialog"], [aria-modal="true"], section, [class*="usage" i], [class*="limit" i], [class*="plan" i]'
              )) ||
            bar.parentElement ||
            scope;
          const parentTxt = (container?.innerText || container?.textContent || '').toLowerCase();
          if (parentTxt.includes('使用済み') || parentTxt.includes('used') || parentTxt.includes('consumed')) {
            state.usedPercent = p;
            state.remainingPercent = Math.max(0, 100 - p);
          } else if (parentTxt.includes('残り') || parentTxt.includes('left') || parentTxt.includes('remaining')) {
            state.remainingPercent = p;
            state.usedPercent = Math.max(0, 100 - p);
          } else {
            state.usedPercent = p;
            state.remainingPercent = Math.max(0, 100 - p);
          }
          break;
        }
      }
    }

    if (state.remainingPercent !== null || state.usedPercent !== null) {
      return {
        plan_name: state.planName || '無料プラン',
        used_percent: state.usedPercent,
        remaining_percent: state.remainingPercent,
        reset_text: state.resetText || ''
      };
    }

    if (!partialResult && (state.planName || state.resetText)) {
      partialResult = {
        plan_name: state.planName || '無料プラン',
        used_percent: null,
        remaining_percent: null,
        reset_text: state.resetText || ''
      };
    }
  }

  return partialResult;
}

function findGeneralTab() {
  // 1. 明示的なタブ・メニュー・ボタン要素でテキストが「一般」または「General」に一致するものを最優先
  const interactiveCandidates = Array.from(
    document.querySelectorAll('[role="tab"], [role="menuitem"], button, a, [role="button"]')
  );
  const exactInteractive = interactiveCandidates.find(t => {
    const txt = (t.textContent || '').trim();
    return txt === '一般' || /^general$/i.test(txt);
  });
  if (exactInteractive) return exactInteractive;

  // 2. 子要素を持たないリーフ要素（親コンテナの誤クリック防止）でテキストが「一般」または「General」に一致するもの
  const leafCandidates = Array.from(
    document.querySelectorAll('button, a, [role="tab"], [role="menuitem"], [role="button"], div, span')
  );
  const exactLeaf = leafCandidates.find(t => {
    if (t.children.length > 0) return false;
    const txt = (t.textContent || '').trim();
    return txt === '一般' || /^general$/i.test(txt) || (txt.length <= 10 && txt.includes('一般'));
  });
  return exactLeaf || null;
}

/**
 * 1段目の「設定」ボタンクリック後に開くポップオーバーメニュー内の「設定」項目を検出する (Issue #63, #67)
 * ショートカット表記（例: "設定Ctrl+," / "SettingsCtrl+,"）や role="dialog" 以外のポップオーバーにも対応する。
 */
function findSettingsSubmenuItem(excludeEl) {
  const isMatch = (el) => {
    if (!el || el === excludeEl) return false;
    const txt = (el.textContent || '').replace(/\s+/g, ' ').trim();
    if (!txt) return false;
    return /^(?:設定|settings)(?:\s*(?:ctrl|cmd|command|alt|shift|meta|⌘|⌥|⌃|⇧)[^\n]{0,12})?$/i.test(txt);
  };

  const scopes = Array.from(
    document.querySelectorAll('[role="dialog"], [role="menu"], [data-radix-popper-content-wrapper]')
  );
  for (const scope of scopes) {
    const candidates = Array.from(
      scope.querySelectorAll('[role="menuitem"], button, a, [role="button"]')
    );
    const found = candidates.find(isMatch);
    if (found) return found;
  }

  // フォールバック: ポップオーバーに role="dialog"/"menu" が無い場合も全メニュー項目・ボタンから検出
  const fallbackCandidates = Array.from(
    document.querySelectorAll('[role="menuitem"], button, a, [role="button"]')
  );
  return fallbackCandidates.find(isMatch) || null;
}

// パッシブ監視: ユーザーまたはスクリプトが「設定 ＞ 一般」を開いた際に自動的に利用枠をキャッシュ (Issue #49)
if (!window.__MUSE_PASSIVE_WATCHER__) {
  window.__MUSE_PASSIVE_WATCHER__ = setInterval(() => {
    try {
      const detected = scanDomForLimit();
      if (detected && (detected.used_percent !== null || detected.remaining_percent !== null)) {
        window.__MUSE_CACHED_LIMIT__ = detected;
      }
    } catch (_) {}
  }, 1000);
}

function isDomainOrSub(host, domain) {
  return host === domain || host.endsWith(`.${domain}`);
}

function isInsideMuseChatContent(el) {
  return !!el && !!el.closest('[class*="group/msg"], .prose, [class*="hatch-chat-groupable-bubble"], textarea');
}

function isElementVisibleForChallenge(el) {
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
  return true;
}

function inspectMusePageDiagnostics(hasInput, challenge) {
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

  // 2. 第2優先ガード: 明示的な認証・ログイン画面の判定（500画面と確実に分離）
  const isAuthHost =
    hostname === 'accounts.google.com' ||
    hostname === 'appleid.apple.com' ||
    hostname === 'login.microsoftonline.com' ||
    hostname === 'login.live.com' ||
    hostname === 'auth.meta.com' ||
    hostname === 'login.meta.com' ||
    hostname.endsWith('.facebook.com') ||
    hostname === 'facebook.com';
  const isAuthPath = /^\/(?:login|signin|sign-in|auth|oauth|sso|accounts?|signup|register)(?:\/|$)/i.test(pathname);

  let hasLoginDom = false;
  if (!hasInput && typeof document !== 'undefined') {
    try {
      const pwdInput = document.querySelector('input[type="password"]');
      if (pwdInput) {
        hasLoginDom = true;
      } else {
        const controls = document.querySelectorAll('button, a');
        for (const el of controls) {
          const t = (el.textContent || '').replace(/\s+/g, ' ').trim();
          if (/^(?:ログイン|サインイン|log\s*in|sign\s*in|continue\s+with\s+(?:meta|google|apple|facebook)|(?:meta|google|apple|facebook)\s*で(?:ログイン|続行))$/i.test(t)) {
            hasLoginDom = true;
            break;
          }
        }
      }
    } catch (_) {}
  }

  const isExplicitLogin = isAuthHost || (!hasInput && (isAuthPath || hasLoginDom));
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

  // 3. サーバーエラー / ブラウザエラーページ判定（入力欄なし・未チャレンジ・非ログイン画面のみ）
  let pageErrorKind = 'none';
  if (protocol === 'chrome-error:' || protocol === 'edge-error:' || urlPath.startsWith('about:neterror')) {
    pageErrorKind = 'chrome_error';
  } else if (typeof httpStatus === 'number' && httpStatus >= 500 && httpStatus <= 599) {
    pageErrorKind = 'http_5xx';
  } else {
    const titleIs5xx =
      /\b(500|502|503|504)\b/i.test(docTitle) ||
      /(internal server error|bad gateway|service unavailable|gateway timeout|server error|application error|something went wrong|サーバーエラー|内部サーバーエラー|問題が発生しました|エラーが発生しました)/i.test(docTitle);
    let bodyIs5xx = false;
    if (!titleIs5xx && typeof document !== 'undefined' && document.body) {
      const rawBody = (document.body.innerText || document.body.textContent || '').replace(/\s+/g, ' ').trim();
      if (rawBody.length > 0 && rawBody.length <= 2000) {
        const snippet = rawBody.slice(0, 600);
        bodyIs5xx =
          /\b(500|502|503|504)\b[\s\S]{0,80}(error|internal|server|gateway|unavailable|エラー|問題|申し訳)/i.test(snippet) ||
          /(internal server error|bad gateway|service unavailable|gateway timeout|server error|application error|something went wrong|サーバーエラー|内部サーバーエラー|一時的なエラー|問題が発生しました|エラーが発生しました)/i.test(snippet);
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

const museAdapter = {
  providerKey: 'muse',
  sessionTitle: 'Muse AI - Session',
  defaultOrigin: 'https://muse.ai/',

  isAllowedHost(hostname) {
    const h = String(hostname || '').toLowerCase();
    return (
      isDomainOrSub(h, 'muse.ai') ||
      isDomainOrSub(h, 'meta.com') ||
      isDomainOrSub(h, 'facebook.com') ||
      isDomainOrSub(h, 'instagram.com') ||
      isDomainOrSub(h, 'messenger.com') ||
      isDomainOrSub(h, 'fbcdn.net') ||
      h === 'accounts.google.com' ||
      h === 'appleid.apple.com' ||
      h === 'login.microsoftonline.com' ||
      h === 'login.live.com'
    );
  },

  /**
   * チャレンジ検知（Fail-Safe 原則: URL パターン＋構造的 DOM 特徴のみで判定。チャット本文の単語一致は一切使わない）
   */
  detectChallenge() {
    const href = (typeof window !== 'undefined' && window.location && window.location.href) || '';
    const pathname = (typeof window !== 'undefined' && window.location && window.location.pathname) || '';
    const hostname = ((typeof window !== 'undefined' && window.location && window.location.hostname) || '').toLowerCase();
    const lowerUrl = href.toLowerCase();
    const lowerPath = pathname.toLowerCase();

    // 1. URL パターンによる確実なチャレンジ画面判定
    if (hostname === 'challenges.cloudflare.com' || lowerPath.includes('/cdn-cgi/challenge-platform')) {
      return {
        detected: true,
        kind: 'bot_check',
        reason: 'Cloudflare チャレンジ画面の URL を検知しました',
        url: href,
        matched_selector: 'url:cloudflare-challenge',
      };
    }
    if (lowerUrl.includes('google.com/sorry')) {
      return {
        detected: true,
        kind: 'bot_check',
        reason: 'Google 異常トラフィック確認画面の URL を検知しました',
        url: href,
        matched_selector: 'url:google-sorry',
      };
    }
    if (
      lowerPath.includes('/checkpoint') ||
      lowerPath.includes('/two_step_verification') ||
      lowerPath.includes('/signin/challenge') ||
      lowerPath.includes('/security_check')
    ) {
      return {
        detected: true,
        kind: 'mfa',
        reason: '認証チェックポイント／2FA 画面の URL を検知しました',
        url: href,
        matched_selector: `url:${lowerPath}`,
      };
    }
    if (/\/captcha(?:\/|$|\?)/.test(lowerPath)) {
      return {
        detected: true,
        kind: 'captcha',
        reason: 'CAPTCHA 画面の URL を検知しました',
        url: href,
        matched_selector: 'url:captcha',
      };
    }

    // 2. 構造的 DOM 特徴による判定（チャット本文内要素は完全除外）
    const structuralRules = [
      {
        kind: 'captcha',
        selector: 'iframe[src*="recaptcha"], .g-recaptcha[data-sitekey], #recaptcha',
        reason: 'reCAPTCHA ウィジェットを検知しました',
      },
      {
        kind: 'captcha',
        selector: 'iframe[src*="hcaptcha.com"], .h-captcha[data-sitekey]',
        reason: 'hCaptcha ウィジェットを検知しました',
      },
      {
        kind: 'bot_check',
        selector: 'iframe[src*="challenges.cloudflare.com"], input[name="cf-turnstile-response"], #cf-challenge-running, form#challenge-form',
        reason: 'Cloudflare Turnstile / チャレンジ要素を検知しました',
      },
      {
        kind: 'mfa',
        selector: 'form[action*="checkpoint"], form[action*="two_step_verification"], form[action*="/signin/challenge"], input[name="approvals_code"]',
        reason: '2FA／本人確認フォームを検知しました',
      },
    ];

    for (const rule of structuralRules) {
      try {
        const nodes = document.querySelectorAll(rule.selector);
        for (const node of nodes) {
          if (isInsideMuseChatContent(node)) continue;
          if (!isElementVisibleForChallenge(node)) continue;
          return {
            detected: true,
            kind: rule.kind,
            reason: rule.reason,
            url: href,
            matched_selector: rule.selector,
          };
        }
      } catch (_) {}
    }

    return {
      detected: false,
      kind: 'none',
      reason: '',
      url: href,
      matched_selector: '',
    };
  },
  /**
   * アバター名称の抽出 (例: "ラッキー")
   */
  extractAvatarName() {
    try {
      // 1. <video> の祖先コンテナから「リンク済み」の直前行を探す
      const { el: video } = queryFirst(SELECTORS.avatarVideo);
      let curr = video ? video.parentElement : null;
      for (let depth = 0; depth < 6 && curr; depth++) {
        const lines = (curr.innerText || '')
          .split(/\n+/)
          .map(s => s.trim())
          .filter(s => s.length > 0 && s.length <= 24);
        const linkIdx = lines.findIndex(l => l.includes('リンク済み'));
        if (linkIdx > 0) {
          const candidate = lines[linkIdx - 1];
          if (candidate && !candidate.includes('招待') && !candidate.includes('チャット')) {
            window.__MUSE_CACHED_AVATAR_NAME__ = candidate;
            return candidate;
          }
        }
        curr = curr.parentElement;
      }

      // 2. ページ内の「リンク済み」要素の親から探す
      const allEls = Array.from(document.querySelectorAll('span, div, p'));
      const linkEl = allEls.find(e => e.children.length === 0 && (e.textContent || '').trim() === 'リンク済み');
      if (linkEl) {
        let p = linkEl.parentElement;
        for (let d = 0; d < 4 && p; d++) {
          const lines = (p.innerText || '')
            .split(/\n+/)
            .map(s => s.trim())
            .filter(s => s.length > 0 && s.length <= 24);
          const idx = lines.findIndex(l => l.includes('リンク済み'));
          if (idx > 0) {
            window.__MUSE_CACHED_AVATAR_NAME__ = lines[idx - 1];
            return lines[idx - 1];
          }
          p = p.parentElement;
        }
      }
    } catch (_) {}
    return window.__MUSE_CACHED_AVATAR_NAME__ || null;
  },

  /**
   * 現在開いているチャット名（サイドチャット名またはメインチャット）を抽出する (Issue #94)
   * - document.title は Title Bridge 通信で上書きされるため DOM から抽出する
   * - メインチャット表示中（入力欄あり・サイドチャット見出し無し・ルート経路）は「メインチャット」を返す
   * - 未ログイン・読み込み中・取得不能時は null を返し、UI 側で非表示として区別できるようにする
   */
  extractChatTitle() {
    try {
      const hostname = ((typeof window !== 'undefined' && window.location && window.location.hostname) || '').toLowerCase();
      if (hostname && hostname !== 'localhost' && hostname !== '127.0.0.1' && !isDomainOrSub(hostname, 'muse.ai')) {
        return null;
      }
      const pathname = ((typeof window !== 'undefined' && window.location && window.location.pathname) || '').trim();
      if (/^\/settings(?:\/|$)/i.test(pathname)) {
        return null;
      }

      const { el: inputEl } = queryFirst(SELECTORS.chatInput);
      const { list: msgItems } = queryAllFirst(SELECTORS.messageItems);
      if (!inputEl && msgItems.length === 0) {
        return null;
      }

      const avatarName = (this.extractAvatarName() || '').trim().toLowerCase();
      const GENERIC_LABELS = new Set([
        'muse', 'muse ai', 'muse ai - session', 'チャット', 'chat',
        '設定', 'settings', '戻る', 'back', '閉じる', 'close',
        '新しいチャット', 'new chat', 'リンク済み', 'オンライン', '待機中',
        'タスク', '検索', 'search', '今日', '昨日', 'メッセージ', '送信', 'send'
      ]);
      const STATUS_EXCLUDE_REGEX = /動作中|リンク済み|考え中|思考中|作業中|実行中|作成中|生成中|構築中|描画中|検索中|調査中|確認中|返信中|オンライン|待機中|オフライン|準備完了|接続中|接続済み|日時指定済みタスク/i;

      const extractCleanText = (el) => {
        if (!el) return '';
        // サイドバー項目内の明示的タイトル要素（.truncate 等）があれば優先し、兄弟の曜日・日時ラベル混入を防ぐ
        const primaryTitleEl = el.querySelector(
          '[class*="truncate" i]:not(time), [data-testid*="title" i]:not(time)'
        );
        const target = (primaryTitleEl && isElementVisible(primaryTitleEl)) ? primaryTitleEl : el;

        const isSkippedNode = (node) => {
          let curr = node;
          while (curr && curr !== target) {
            if (curr.nodeType === 1) {
              const tag = (curr.tagName || '').toUpperCase();
              if (tag === 'SVG' || tag === 'I' || tag === 'TIME' || tag === 'SCRIPT' || tag === 'STYLE') {
                return true;
              }
              if (curr.hidden || curr.getAttribute('aria-hidden') === 'true') return true;
              if (curr.getAttribute('role') === 'tooltip') return true;
              if (curr.classList && (curr.classList.contains('sr-only') || curr.classList.contains('cdk-visually-hidden'))) {
                return true;
              }
              if (!isElementVisible(curr)) return true;
            }
            curr = curr.parentElement;
          }
          return false;
        };

        const chunks = [];
        const walker = document.createTreeWalker(target, NodeFilter.SHOW_TEXT);
        let textNode;
        while ((textNode = walker.nextNode())) {
          if (isSkippedNode(textNode.parentElement)) continue;
          const part = (textNode.nodeValue || '').replace(/\s+/g, ' ').trim();
          if (part) chunks.push(part);
        }
        // 複数の独立ノードがある場合、末尾の日付・曜日・時刻ラベル（例: 「土」「昨日」「5:52」）を除外
        while (chunks.length > 1) {
          const tail = chunks[chunks.length - 1];
          if (/^(?:[日月火水木金土](?:曜(?:日)?)?|今日|昨日|\d{1,2}:\d{2}|\d{1,2}\/\d{1,2}|\d+月\d+日|\d+[分時間日週]+前?)$/.test(tail)) {
            chunks.pop();
          } else {
            break;
          }
        }
        return chunks.join(' ').replace(/\s+/g, ' ').trim();
      };

      const isInvalidCandidate = (el, text) => {
        if (!text || text.length < 1 || text.length > 100) return true;
        if (text.startsWith('__MASCOT_') || text.startsWith('__MUSE_')) return true;
        const lower = text.toLowerCase();
        if (GENERIC_LABELS.has(lower)) return true;
        if (avatarName && lower === avatarName) return true;
        if (STATUS_EXCLUDE_REGEX.test(text)) return true;
        if (el) {
          if (!isElementVisible(el)) return true;
          if (isInsideChatContent(el)) return true;
          if (el.closest('[role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"]')) return true;
          // 右サイドバーのアバター領域・タスク欄は除外
          const avatarSide = el.closest('[class*="avatar" i], aside');
          if (avatarSide && avatarSide.querySelector('video')) return true;
        }
        return false;
      };

      const isInTopHeaderBand = (el) => {
        if (!el || typeof el.getBoundingClientRect !== 'function' || !document.body || typeof document.body.getBoundingClientRect !== 'function') {
          return true;
        }
        const bodyRect = document.body.getBoundingClientRect();
        if (bodyRect.width <= 0 && bodyRect.height <= 0) return true; // jsdom
        const rect = el.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) return false;
        return rect.top >= -4 && rect.top <= 96;
      };

      // 1. 明示的チャット/スレッドタイトル属性・ヘッダー見出し
      const explicitSelectors = [
        '[data-testid*="chat-title" i]',
        '[data-testid*="thread-title" i]',
        '[data-testid*="conversation-title" i]',
        'header h1',
        'header h2',
        'header [role="heading"]',
        'main header button',
        '[role="banner"] h1',
        '[role="banner"] h2',
      ];
      for (const sel of explicitSelectors) {
        let nodes = [];
        try { nodes = Array.from(document.querySelectorAll(sel)); } catch (_) {}
        for (const el of nodes) {
          if (!isInTopHeaderBand(el)) continue;
          const text = extractCleanText(el);
          if (!isInvalidCandidate(el, text)) return text;
        }
      }

      // 2. サイドチャット画面: 左上「戻る (←)」ボタンと同じヘッダー行にあるタイトルピル（docs/screenshot_session.png 実測構造）
      const backButtonSelectors = [
        'button[aria-label*="戻る"]',
        'button[aria-label*="back" i]',
        'a[aria-label*="戻る"]',
        'a[aria-label*="back" i]',
        'button[title*="戻る"]',
        'button[title*="back" i]',
      ];
      for (const sel of backButtonSelectors) {
        let backBtns = [];
        try { backBtns = Array.from(document.querySelectorAll(sel)); } catch (_) {}
        for (const backBtn of backBtns) {
          if (!isElementVisible(backBtn) || backBtn.closest('[role="dialog"], [aria-modal="true"]')) continue;
          if (!isInTopHeaderBand(backBtn)) continue;
          let container = backBtn.parentElement;
          for (let depth = 0; depth < 3 && container && container !== document.body; depth++) {
            if (container.querySelector('.prose, [class*="group/msg"], textarea')) break;
            const candidates = Array.from(container.querySelectorAll('button, h1, h2, h3, [role="heading"], span, div')).filter(
              el => el !== backBtn && !backBtn.contains(el) && !el.contains(backBtn)
            );
            for (const cand of candidates) {
              if (cand.tagName === 'DIV' && cand.querySelector('button, h1, h2, h3, [role="heading"]')) continue;
              const text = extractCleanText(cand);
              if (!isInvalidCandidate(cand, text)) return text;
            }
            container = container.parentElement;
          }
        }
      }

      // 3. 非ルート URL（/thread/..., /chat/..., /c/...）時はアクティブナビ項目（aria-current="page" / 一致 href）を参照
      const normPath = pathname.replace(/\/+$/, '');
      const isMainRootRoute = normPath === '' || normPath === '/' || /^\/chat$/i.test(normPath);
      if (!isMainRootRoute) {
        const navCandidates = Array.from(
          document.querySelectorAll('a[aria-current="page"], [aria-current="page"], nav a[href], aside a[href]')
        );
        for (const el of navCandidates) {
          const isCurrent = el.getAttribute('aria-current') === 'page';
          const href = el.getAttribute('href') || '';
          if (!isCurrent && (!href || !href.includes(normPath))) continue;
          const text = extractCleanText(el);
          if (!isInvalidCandidate(el, text)) return text;
        }
        // 非ルートスレッドなのにタイトルが取れない場合は誤って「メインチャット」と出さず null を返す
        return null;
      }

      // 4. メインチャット画面（ルート経路 + チャットUI存在 + サイドチャット見出し無し）
      return 'メインチャット';
    } catch (_) {
      return null;
    }
  },

  /**
   * アバター状態（State）のリアルタイム判定 (Issue #10, #148)
   * Muse本体のアバターコンポーネント（React Fiber）およびアバター直下の正規ステータステキストから判定する。
   * カスタムアバター環境で誤判定を引き起こす動画Blobバイトサイズ帯推定は廃止済み (Issue #148)。
   */
  async getAvatarState() {
    try {
      const v =
        document.querySelector('video[data-hatch-media-owner="avatar-layer"][data-hatch-avatar-slot="current"]') ||
        document.querySelector('video[data-hatch-media-owner="avatar-layer"]') ||
        queryFirst(SELECTORS.avatarVideo).el;

      // 1. React Fiber / Props に明示的なステータス値がある場合は最優先で取得
      const validStates = new Set([
        'idle',
        'connecting',
        'waking',
        'working',
        'waiting_for_subagent',
        'making_something',
        'milestone_level_up'
      ]);

      const normalizeState = (raw) => {
        if (!raw || typeof raw !== 'string') return null;
        const s = raw.trim().toLowerCase();
        if (!validStates.has(s)) return null;
        if (s === 'connecting') return 'idle';
        if (s === 'waiting_for_subagent') return 'working';
        return s;
      };

      let fiberState = null;
      let curr = v;
      for (let depth = 0; depth < 8 && curr && !fiberState; depth++) {
        const keys = Object.keys(curr);
        for (const k of keys) {
          if (k.startsWith('__reactProps$') || k.startsWith('__reactFiber$')) {
            const obj = curr[k];
            const props = obj?.memoizedProps || obj?.pendingProps || obj;
            if (props && typeof props === 'object') {
              for (const pk of ['state', 'status', 'avatarState', 'avatarStatus', 'mode', 'phase', 'animation']) {
                const mapped = normalizeState(props[pk]);
                if (mapped) {
                  fiberState = mapped;
                  break;
                }
              }
            }
          }
        }
        curr = curr.parentElement;
      }

      // 2. アバター下のステータステキスト（「🛠️ は動作中です」「リンク済み」など）の取得 (Issue #35, #77)
      let statusText = '';
      let statusEl = null;

      // チャット本文・入力欄・サイドバー履歴リンク／リストから誤ってテキストを拾わないよう除外ガード (Issue #42, #77)
      const isExcludedStatusNode = (el) => {
        if (!el) return false;
        return !!el.closest(
          'main, [class*="chat" i], [class*="prose" i], [class*="group/msg" i], [role="log"], textarea, ' +
          'a, nav, [role="navigation"], [role="listitem"], [role="menu"], [role="listbox"], ul, ol'
        );
      };

      // 実ブラウザ環境ではアバター動画 <video> の直下近傍に描画されている要素のみを許可 (Issue #77)
      const isGeometricallyNearAvatar = (el, videoEl) => {
        if (!el || !videoEl || typeof el.getBoundingClientRect !== 'function' || typeof videoEl.getBoundingClientRect !== 'function') {
          return true;
        }
        const vRect = videoEl.getBoundingClientRect();
        const eRect = el.getBoundingClientRect();
        if (!vRect || !eRect || vRect.width <= 0 || vRect.height <= 0 || eRect.width <= 0 || eRect.height <= 0) {
          return true; // jsdom 等でレイアウト矩形が 0 の場合は DOM 構造ガードに委ねる
        }
        const nearVertical = eRect.top >= (vRect.top - 40) && eRect.top <= (vRect.bottom + 100);
        const nearHorizontal = eRect.right >= (vRect.left - 80) && eRect.left <= (vRect.right + 80);
        return nearVertical && nearHorizontal;
      };

      // スレッドタイトルに頻出する名詞単体（作成/確認/調査等）での誤爆を防ぎ、明確な状態表現に限定 (Issue #77)
      const STATUS_TEXT_REGEX = /動作中|リンク済み|考え中|思考中|作業中|実行中|作成中|生成中|構築中|描画中|検索中|調査中|確認中|返信中|オンライン|待機中|オフライン|準備完了|接続中|接続済み|working|thinking|making|generating|searching|ready|idle|online|connected/i;

      // 優先探索: アバター動画 v の直近コンテナ内から探索（aside 全体への拡大は廃止）(Issue #77)
      try {
        const rootContainer = v
          ? (v.closest('[class*="avatar" i], [class*="dock" i], [class*="header" i]') || v.parentElement)
          : document.body;
        const candidates = Array.from(rootContainer.querySelectorAll('span, div, p')).filter(e => {
          if (e.children.length > 0) return false;
          if (isExcludedStatusNode(e)) return false;
          if (v && !isGeometricallyNearAvatar(e, v)) return false;
          const t = (e.textContent || '').trim();
          if (t.length === 0 || t.length > 20) return false;
          return STATUS_TEXT_REGEX.test(t);
        });
        if (candidates.length > 0) {
          statusEl = candidates[0];
          statusText = (statusEl.textContent || '').trim();
        }
      } catch (_) {}

      // statusEl 自身の React Fiber / Props も探索
      if (statusEl && !fiberState) {
        let sc = statusEl;
        for (let depth = 0; depth < 6 && sc && !fiberState; depth++) {
          const keys = Object.keys(sc);
          for (const k of keys) {
            if (k.startsWith('__reactProps$') || k.startsWith('__reactFiber$')) {
              const obj = sc[k];
              const props = obj?.memoizedProps || obj?.pendingProps || obj;
              if (props && typeof props === 'object') {
                for (const pk of ['state', 'status', 'avatarState', 'avatarStatus', 'mode', 'phase', 'animation']) {
                  const mapped = normalizeState(props[pk]);
                  if (mapped) {
                    fiberState = mapped;
                    break;
                  }
                }
              }
            }
          }
          sc = sc.parentElement;
        }
      }

      // 親要素フォールバック（チャット領域・履歴リストを含む祖先へ到達したら即打ち切り、誤抽出を防止）
      if (!statusText && v) {
        let p = v.parentElement;
        for (let d = 0; d < 4 && p; d++) {
          if (
            isExcludedStatusNode(p) ||
            p.querySelector(
              'main, [class*="chat" i], [class*="prose" i], [class*="group/msg" i], [role="log"], textarea, ' +
              'nav, [role="navigation"], [role="listitem"], ul, ol, a[href]'
            )
          ) {
            break;
          }
          const lines = (p.innerText || '')
            .split(/\n+/)
            .map(s => s.trim())
            .filter(s => s.length > 0 && s.length <= 24 && STATUS_TEXT_REGEX.test(s));
          if (lines.length > 0) {
            statusText = lines[lines.length - 1];
            break;
          }
          p = p.parentElement;
        }
      }

      const chatTitle = this.extractChatTitle();

      if (fiberState) {
        return { state: fiberState, statusText, chat_title: chatTitle, source: 'fiber' };
      }

      // 3. ステータステキストが明確に「リンク済み」等の待機状態であれば idle、稼働中テキストであれば対応状態を判定
      const mapStatusTextToState = (txt) => {
        if (!txt) return null;
        const t = txt.trim();
        const lower = t.toLowerCase();
        if (validStates.has(lower)) {
          return normalizeState(lower);
        }
        if (t === 'リンク済み' || t === 'オンライン' || t === '待機中' || /接続|linked|online|idle|ready|connected/i.test(t)) {
          return 'idle';
        }
        if (/起動|目覚め|waking/i.test(t)) {
          return 'waking';
        }
        if (/歓喜|レベルアップ|達成|milestone|level.?up/i.test(t)) {
          return 'milestone_level_up';
        }
        if (/作成|生成|構築|描画|コード|ファイル|making|creating|building|generating/i.test(t)) {
          return 'making_something';
        }
        if (/作業|考え|思考|返信|検索|調査|確認|サブエージェント|待機|実行|working|thinking|searching|waiting|running/i.test(t)) {
          return 'working';
        }
        // 「リンク済み」以外のステータステキストが表示されている場合は作業中とみなす
        return 'working';
      };

      const textMappedState = mapStatusTextToState(statusText);

      // カスタムアバター環境では動画Blobバイトサイズが利用者ごとに異なり誤判定（making_something 張り付き等）
      // を引き起こすため、Blobサイズ帯による状態推定は廃止し、Fiber → 正規ステータステキスト → idle で判定する (Issue #148)。
      if (textMappedState) {
        return { state: textMappedState, statusText, chat_title: chatTitle, source: 'xpath_status' };
      }

      return { state: 'idle', statusText, chat_title: chatTitle, source: 'default' };
    } catch (_) {
      return { state: 'idle', chat_title: null, source: 'error' };
    }
  },

  /**
   * §17.3 起動時・定期ヘルスチェック (R1 / R2 / R3 / R5 のセレクタ生存確認 + アバター名取得 + アバター状態)
   */
  async checkHealth() {
    const vFound = queryFirst(SELECTORS.avatarVideo);
    const mFound = queryAllFirst(SELECTORS.messageItems);
    const iFound = queryFirst(SELECTORS.chatInput);
    const sFound = queryFirst(SELECTORS.settingsButton);
    const avatarName = this.extractAvatarName();
    const avatarStateInfo = await this.getAvatarState();
    const chatTitle = avatarStateInfo && 'chat_title' in avatarStateInfo
      ? avatarStateInfo.chat_title
      : this.extractChatTitle();
    const challenge = this.detectChallenge();
    const pageDiag = inspectMusePageDiagnostics(!!iFound.el, challenge);
    const sessionState = pageDiag.is_explicit_login
      ? 'logged_out'
      : (iFound.el
          ? 'ready'
          : ((pageDiag.page_error_kind === 'http_5xx' || pageDiag.page_error_kind === 'chrome_error')
              ? 'error'
              : (document.readyState === 'complete' ? 'logged_out' : 'ready')));

    return {
      avatar_name: avatarName,
      avatar_state: avatarStateInfo.state,
      chat_title: chatTitle,
      session_state: sessionState,
      challenge,
      page_diag: pageDiag,
      avatar_src: vFound.el ? (vFound.el.currentSrc || vFound.el.src || '') : '',
      r1_avatar: {
        ok: !!(vFound.el && (vFound.el.currentSrc || vFound.el.src)),
        selector: vFound.selector || 'none'
      },
      r2_messages: {
        ok: mFound.list.length > 0 || !!iFound.el,
        count: mFound.list.length,
        selector: mFound.selector || 'none'
      },
      r3_input: {
        ok: !!iFound.el,
        selector: iFound.selector || 'none'
      },
      r5_limit: {
        ok: !!sFound.el || !!window.__MUSE_CACHED_LIMIT__,
        cached: !!window.__MUSE_CACHED_LIMIT__,
        selector: sFound.selector || 'none'
      }
    };
  },

  /**
   * 1. アバター動画 (R1) の Base64 Data URL 取得
   */
  async getAvatarVideoBase64() {
    const { el: video } = queryFirst(SELECTORS.avatarVideo);
    if (!video) {
      throw new Error("UNSUPPORTED_DOM: アバター動画要素が見つかりません");
    }
    const src = video.currentSrc || video.src;
    if (!src) {
      throw new Error("UNSUPPORTED_DOM: アバター動画の src が空です");
    }

    const response = await fetch(src);
    if (!response.ok) {
      throw new Error(`Failed to fetch video blob: ${response.status}`);
    }
    const blob = await response.blob();

    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onloadend = () => {
        if (typeof reader.result === 'string') {
          resolve(reader.result);
        } else {
          reject(new Error("Failed to convert video blob to Data URL"));
        }
      };
      reader.onerror = () => reject(reader.error || new Error("FileReader error"));
      reader.readAsDataURL(blob);
    });
  },

  /**
   * 2. メインチャットのメッセージ一覧読み取り (R2)
   */
  collectAllMessages() {
    const { list: messageEls } = queryAllFirst(SELECTORS.messageItems);
    const { el: inputEl } = queryFirst(SELECTORS.chatInput);

    // メッセージも入力欄も見つからない場合は未ログインまたは未対応画面構造
    if (messageEls.length === 0 && !inputEl) {
      throw new Error("UNSUPPORTED_OR_UNAUTH: メインチャットの画面構造が見つかりません");
    }

    // 選択肢（クイックリプライ / サジェスチョンボタン）抽出用 (Issue #32)
    const systemKeywords = [
      'コピー', 'オプション', '再生成', '評価', '編集', '共有', '削除', 'フィードバック',
      '詳細', '閉じる', 'メニュー', 'いいね', '低評価', 'good', 'bad', 'copy', 'option',
      'edit', 'share', 'delete', 'retry', 'regenerate', 'feedback', 'menu', 'close'
    ];

    const extractOptions = (el) => {
      if (!el) return [];
      const btnEls = Array.from(el.querySelectorAll('button, [role="button"], [class*="suggestion" i], [class*="chip" i], [class*="choice" i]'));
      const opts = [];

      for (const b of btnEls) {
        if (b.parentElement && b.parentElement.closest('button, [role="button"]')) continue;

        const aria = (b.getAttribute('aria-label') || '').toLowerCase();
        const title = (b.getAttribute('title') || '').toLowerCase();
        const srEl = b.querySelector('.sr-only');
        const sr = srEl ? (srEl.textContent || '').toLowerCase() : '';

        const isSystem = systemKeywords.some(kw => aria.includes(kw) || title.includes(kw) || sr.includes(kw));
        if (isSystem) continue;

        const clone = b.cloneNode(true);
        clone.querySelectorAll('svg, i, .sr-only, [class*="icon" i]').forEach(node => node.remove());
        const label = (clone.textContent || '').replace(/^[\s\uFEFF\xA0\u3000]+|[\s\uFEFF\xA0\u3000]+$/g, '').trim();

        if (label.length >= 1 && label.length <= 120) {
          if (systemKeywords.some(kw => label.toLowerCase() === kw)) continue;
          if (!opts.includes(label)) {
            opts.push(label);
          }
        }
      }
      return opts;
    };

    const messages = [];

    for (const el of messageEls) {
      const srEl = el.querySelector('.sr-only');
      const srText = srEl ? (srEl.textContent || '').trim() : '';
      const hasProse = !!el.querySelector('.prose');
      const rawElText = (el.innerText || '').trim();
      const isUser = srText.startsWith('自分:') || (!hasProse && rawElText.startsWith('自分:'));
      const role = isUser ? 'user' : 'assistant';

      const { el: bubbleEl } = queryFirst(SELECTORS.messageBubble, el);
      let rawText = bubbleEl ? (bubbleEl.innerText || '') : rawElText;
      if (!isUser) {
        const mascotCodeEl = (bubbleEl || el).querySelector('code[class*="mascot-quotes" i], pre[class*="mascot-quotes" i], [data-language="mascot-quotes" i]');
        if (mascotCodeEl && !rawText.includes('mascot-quotes')) {
          const fence = '\x60\x60\x60';
          rawText = fence + 'mascot-quotes\n' + (mascotCodeEl.innerText || mascotCodeEl.textContent || '') + '\n' + fence;
        }
      }

      let text = rawText
        .replace(/^(自分:|アシスタントメッセージ:)\s*/i, '')
        .replace(/^[\s\uFEFF\xA0\u3000]+/g, '')
        .replace(/[\s\uFEFF\xA0\u3000]+$/g, '')
        .replace(/^[ \t\u3000]+/gm, '')
        .trim();

      // アシスタント返答内の選択肢の抽出 (Issue #32)
      let options = [];
      if (!isUser) {
        options = extractOptions(el);
        // 本文末尾にボタンのテキストが混入している場合はクリーンアップ
        for (const opt of [...options].reverse()) {
          if (text.endsWith(opt)) {
            text = text.slice(0, -opt.length).trim();
          }
        }
      }

      if (text.length > 0) {
        const msgObj = { role, text };
        if (options.length > 0) {
          msgObj.options = options;
        }
        messages.push(msgObj);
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
   * 2.0 末尾ユーザーメッセージの配信状態検知 (Issue #113)
   * チャット本文内の単語（「送信中」「配信が確認されていません」等）による誤爆を防ぐため、
   * 吹き出し本体（messageBubble）の内側テキストは除外し、吹き出し外のフッター・兄弟要素・アラート領域のみを検査する。
   */
  detectDeliveryStatus(messageEls, allMessages) {
    if (!Array.isArray(allMessages) || allMessages.length === 0) {
      return { delivery_status: 'ok', delivery_detail: null };
    }
    const lastMsg = allMessages[allMessages.length - 1];
    if (!lastMsg || lastMsg.role !== 'user') {
      return { delivery_status: 'ok', delivery_detail: null };
    }

    const els = Array.isArray(messageEls) ? messageEls : [];
    let lastUserEl = null;
    for (let i = els.length - 1; i >= 0; i--) {
      const el = els[i];
      if (!el) continue;
      const srEl = el.querySelector('.sr-only');
      const srText = srEl ? (srEl.textContent || '').trim() : '';
      const hasProse = !!el.querySelector('.prose');
      const rawElText = (el.innerText || el.textContent || '').trim();
      const isUser = srText.startsWith('自分:') || (!hasProse && rawElText.startsWith('自分:'));
      if (isUser) {
        lastUserEl = el;
        break;
      }
    }

    const isVisibleEl = (node) => {
      if (!node || node.hidden) return false;
      if (node.getAttribute && node.getAttribute('aria-hidden') === 'true') return false;
      try {
        if (typeof window.getComputedStyle === 'function') {
          const st = window.getComputedStyle(node);
          if (st && (st.display === 'none' || st.visibility === 'hidden' || st.opacity === '0')) {
            return false;
          }
        }
      } catch (_) {}
      return true;
    };

    const statusSnippets = [];
    let bubbleEl = null;

    if (lastUserEl) {
      bubbleEl = queryFirst(SELECTORS.messageBubble, lastUserEl).el;

      // 1) 吹き出し本体の外側にある子孫要素（フッター等）からステータステキストを収集
      const candidates = Array.from(lastUserEl.querySelectorAll('span, div, p, small, footer, button'));
      for (const node of candidates) {
        if (!isVisibleEl(node)) continue;
        if (node.classList && node.classList.contains('sr-only')) continue;
        if (bubbleEl && (node === bubbleEl || bubbleEl.contains(node) || node.contains(bubbleEl))) continue;
        // 葉要素、またはテキスト系子要素を持たない（アイコン<svg>のみ等）短いステータス要素を抽出（Issue #147）
        const hasTextChildren =
          node.children && node.children.length > 0 &&
          typeof node.querySelector === 'function' &&
          !!node.querySelector('span, div, p, small, footer, button');
        if (hasTextChildren) continue;
        const txt = (node.innerText || node.textContent || '').replace(/\s+/g, ' ').trim();
        if (txt && txt.length <= 80) {
          statusSnippets.push(txt);
        }
      }

      // 2) 吹き出し本体が見つからない最小 DOM 構造のフォールバック: 末尾の独立行のみ検査
      if (!bubbleEl) {
        const fullText = (lastUserEl.innerText || lastUserEl.textContent || '').trim();
        const lines = fullText.split(/\r?\n/).map(l => l.trim()).filter(Boolean);
        if (lines.length >= 2) {
          const tailLine = lines[lines.length - 1];
          if (tailLine.length <= 40) {
            statusSnippets.push(tailLine);
          }
        }
      }

      // 3) 直後の兄弟要素（および親要素直後の兄弟要素）が別メッセージでない場合（吹き出し直下フッターが外側に置かれる構造・Issue #147）
      const siblingCandidates = [
        lastUserEl.nextElementSibling,
        lastUserEl.parentElement ? lastUserEl.parentElement.nextElementSibling : null
      ];
      for (const nextSib of siblingCandidates) {
        if (!nextSib || !isVisibleEl(nextSib)) continue;
        if (els.includes(nextSib)) continue;
        if (els.some(m => m && nextSib.contains && nextSib.contains(m))) continue;
        const sibText = (nextSib.innerText || nextSib.textContent || '').replace(/\s+/g, ' ').trim();
        if (sibText && sibText.length <= 80) {
          statusSnippets.push(sibText);
        }
      }
    }

    // 4) ページ内のトースト・アラート要素（メッセージ本文内は除外）
    try {
      const alertEls = Array.from(
        document.querySelectorAll('[role="alert"], [role="status"], [data-sonner-toast], [class*="toast" i]')
      );
      for (const alertEl of alertEls) {
        if (!isVisibleEl(alertEl)) continue;
        if (bubbleEl && (alertEl === bubbleEl || bubbleEl.contains(alertEl))) continue;
        if (els.some(m => m && m.contains(alertEl) && (!lastUserEl || m !== lastUserEl))) continue;
        const txt = (alertEl.innerText || alertEl.textContent || '').replace(/\s+/g, ' ').trim();
        if (txt && txt.length <= 160) {
          statusSnippets.push(txt);
        }
      }
    } catch (_) {}

    const unconfirmedPattern = /(配信が確認されていません|配信を確認できません|送信できませんでした|送信に失敗|配信に失敗|delivery\s+not\s+confirmed|failed\s+to\s+send|message\s+not\s+sent|not\s+delivered)/i;
    for (const snippet of statusSnippets) {
      const m = snippet.match(unconfirmedPattern);
      if (m) {
        return { delivery_status: 'unconfirmed', delivery_detail: snippet.slice(0, 80) };
      }
    }

    // 失敗属性・再送信ボタン（吹き出し本体内は除外）
    if (lastUserEl) {
      const failedAttrEl = lastUserEl.querySelector('[data-status="failed"], [data-delivery="failed"], [data-send-state="failed"]');
      if (failedAttrEl && (!bubbleEl || !bubbleEl.contains(failedAttrEl))) {
        return { delivery_status: 'failed', delivery_detail: 'attr:failed' };
      }
      const retryBtns = Array.from(lastUserEl.querySelectorAll('button'));
      for (const btn of retryBtns) {
        if (!isVisibleEl(btn)) continue;
        if (bubbleEl && bubbleEl.contains(btn)) continue;
        const label = `${btn.getAttribute('aria-label') || ''} ${btn.getAttribute('title') || ''} ${btn.textContent || ''}`.trim();
        if (/^(再送信|再試行|やり直す|retry|resend)$/i.test(label) || /(再送信|retry\s*send|resend)/i.test(label)) {
          return { delivery_status: 'failed', delivery_detail: `button:${label.slice(0, 40)}` };
        }
      }
    }

    // 送信中ステータス（独立行・短いステータスラベル一致のみ）
    const sendingPattern = /^(送信中(?:[…\.]{0,3})?|sending(?:\.{0,3})?)$/i;
    for (const snippet of statusSnippets) {
      if (sendingPattern.test(snippet)) {
        return { delivery_status: 'sending', delivery_detail: snippet };
      }
    }
    if (lastUserEl) {
      const sendingAttrEl = lastUserEl.querySelector('[data-status="sending"], [data-delivery="sending"], [data-send-state="sending"], [aria-busy="true"]');
      if (sendingAttrEl && (!bubbleEl || !bubbleEl.contains(sendingAttrEl))) {
        return { delivery_status: 'sending', delivery_detail: 'attr:sending' };
      }
    }

    return { delivery_status: 'ok', delivery_detail: null };
  },

  async getMessagesMeta(limit = 5, includeMessages = false) {
    const { list: messageEls } = queryAllFirst(SELECTORS.messageItems);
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

    const delivery = this.detectDeliveryStatus(messageEls, allMessages);
    const { el: chatInputForDiag } = queryFirst(SELECTORS.chatInput);
    const stopBtn = findActiveStopButton();
    const isGenerating = !!stopBtn;
    const stopButtonDiag = stopBtn ? describeStopButton(stopBtn, chatInputForDiag) : null;

    return {
      total_count: allMessages.length,
      assistant_count: assistantCount,
      user_count: userCount,
      last_user_index: lastUserIndex,
      last_assistant_index: lastAssistantIndex,
      latest_assistant: latestAssistant,
      messages: includeMessages ? allMessages.slice(-parsedLimit) : [],
      delivery_status: delivery.delivery_status,
      delivery_detail: delivery.delivery_detail,
      is_generating: isGenerating,
      stop_button_diag: stopButtonDiag
    };
  },

  /**
   * 2.1 最新メッセージおよび動画・リンク詳細の調査 (Issue #10)
   */
  async inspectLatestMessage() {
    const { list: messageEls } = queryAllFirst(SELECTORS.messageItems);
    if (messageEls.length === 0) {
      return { error: "No messages found" };
    }

    // 全メッセージから動画や素材関連の要素も横断探索
    const targetMsg = messageEls[messageEls.length - 1];
    
    // 素材関連のキーワードを含むメッセージがあればそれも特定
    const materialMsg = messageEls.slice().reverse().find(m => {
      const t = m.innerText || '';
      return t.includes('素材') || t.includes('7パターン') || t.includes('MP4') || t.includes('idle');
    }) || targetMsg;

    function extractMedia(el) {
      if (!el) return {};
      const links = Array.from(el.querySelectorAll('a')).map(a => ({
        href: a.href,
        text: (a.textContent || '').trim(),
        download: a.getAttribute('download') || '',
        title: a.title || ''
      }));

      const videos = Array.from(el.querySelectorAll('video')).map(v => ({
        src: v.src || '',
        currentSrc: v.currentSrc || '',
        poster: v.poster || ''
      }));

      const images = Array.from(el.querySelectorAll('img')).map(img => ({
        src: img.src || '',
        alt: img.alt || ''
      }));

      const buttons = Array.from(el.querySelectorAll('button')).map(b => ({
        ariaLabel: b.getAttribute('aria-label') || '',
        text: (b.textContent || '').trim(),
        title: b.title || '',
        className: b.className || ''
      }));

      // カード・コンテナ要素
      const cards = Array.from(el.querySelectorAll('[class*="card"], [class*="media"], [class*="asset"], [data-testid]')).map(c => ({
        tag: c.tagName,
        className: c.className || '',
        dataTestId: c.getAttribute('data-testid') || '',
        text: (c.textContent || '').slice(0, 50)
      }));

      return { links, videos, images, buttons, cards };
    }

    const latestMedia = extractMedia(targetMsg);
    const materialMedia = extractMedia(materialMsg);

    // アバター要素およびその親コンテナの属性詳細
    const v = document.querySelector('video[data-hatch-media-owner="avatar-layer"]') || document.querySelector('video');
    const avatarDomInfo = v ? {
      src: v.src,
      currentSrc: v.currentSrc,
      attrs: Array.from(v.attributes).map(a => `${a.name}="${a.value}"`),
      parentAttrs: v.parentElement ? Array.from(v.parentElement.attributes).map(a => `${a.name}="${a.value}"`) : [],
      gpAttrs: v.parentElement?.parentElement ? Array.from(v.parentElement.parentElement.attributes).map(a => `${a.name}="${a.value}"`) : []
    } : null;

    // 画面内のボタン一覧（送信ボタンや停止ボタンの特定用）
    const allButtons = Array.from(document.querySelectorAll('button')).map(b => ({
      ariaLabel: b.getAttribute('aria-label') || '',
      type: b.type || '',
      text: (b.textContent || '').trim().slice(0, 30),
      disabled: b.disabled,
      cls: (b.className || '').slice(0, 40)
    })).filter(b => b.ariaLabel || b.text || b.cls.includes('send') || b.cls.includes('submit'));

    const recent = messageEls.slice(-5).map(m => {
      const sr = m.querySelector('.sr-only');
      const role = sr && (sr.textContent || '').includes('自分') ? 'user' : 'assistant';
      return {
        role,
        text: (m.innerText || '').trim()
      };
    });

    return {
      avatarDomInfo,
      allButtons,
      latest: {
        text: (targetMsg.innerText || '').trim(),
        media: latestMedia
      },
      materialMessage: {
        text: (materialMsg.innerText || '').trim(),
        media: materialMedia
      },
      recent
    };
  },

  /**
   * 3. メインチャットへのメッセージ入力・送信 (R3) + 失敗検知 (§4)
   */
  async sendMessage(text, options = {}) {
    if (!text || typeof text !== 'string') {
      throw new Error("Message text is empty");
    }

    const { el: ta } = queryFirst(SELECTORS.chatInput);
    if (!ta) {
      throw new Error("UNSUPPORTED_DOM: 未対応の画面構造です（入力欄が見つかりません）");
    }

    const beforeCount = queryAllFirst(SELECTORS.messageItems).list.length;

    // 送信直前の診断メタ情報（会話本文・自由文言は一切含めない・Issue #134）
    const preVisibilityState = typeof document.visibilityState === 'string' ? document.visibilityState : 'unknown';
    const preHasFocus = typeof document.hasFocus === 'function' ? !!document.hasFocus() : false;
    const preSessionState = findActiveStopButton() ? 'generating' : 'ready';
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

    // 補助的ウェイクアップ（OS ウィンドウフォーカスは奪わない範囲の DOM 合成イベント）(Issue #92, #113 段階1)
    const dispatchSoftWakeEvents = () => {
      try {
        window.dispatchEvent(new Event('online'));
      } catch (_) {}
      try {
        window.dispatchEvent(new Event('focus'));
      } catch (_) {}
      try {
        document.dispatchEvent(new Event('visibilitychange'));
      } catch (_) {}
    };
    dispatchSoftWakeEvents();
    try {
      if (typeof ta.focus === 'function') {
        ta.focus({ preventScroll: true });
      }
    } catch (_) {}

    const valueSetter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')?.set;
    if (valueSetter) {
      valueSetter.call(ta, text);
    } else {
      ta.value = text;
    }

    ta.dispatchEvent(new Event('input', { bubbles: true }));
    ta.dispatchEvent(new Event('change', { bubbles: true }));

    const isStopButton = (btn) => {
      if (!btn) return false;
      const label = (btn.getAttribute('aria-label') || btn.getAttribute('title') || btn.textContent || '').toLowerCase();
      const cls = (btn.className || '').toLowerCase();
      return label.includes('stop') || label.includes('停止') || label.includes('キャンセル') || label.includes('interrupt') || cls.includes('stop');
    };

    // 長文入力時の React 状態反映遅延を考慮し、固定 180ms ではなく sendBtn 有効化をポーリング待機 (Issue #113)
    const minWaitMs = Math.max(0, Number(options?.minWaitMs ?? 80));
    const maxBtnWaitMs = Math.max(minWaitMs, Number(options?.sendBtnWaitMs ?? 1500));
    const pollStepMs = Math.max(10, Number(options?.pollStepMs ?? 50));
    const waitStarted = Date.now();
    let sendBtn = null;
    let sendBtnDisabledAtCheck = null;
    if (minWaitMs > 0) {
      await new Promise(r => setTimeout(r, minWaitMs));
    }
    while (true) {
      const candidate = queryFirst(SELECTORS.sendButton).el;
      if (sendBtnDisabledAtCheck === null && candidate && !isStopButton(candidate)) {
        sendBtnDisabledAtCheck = !!candidate.disabled;
      }
      if (candidate && !candidate.disabled && !isStopButton(candidate)) {
        sendBtn = candidate;
        break;
      }
      if (Date.now() - waitStarted >= maxBtnWaitMs) {
        break;
      }
      await new Promise(r => setTimeout(r, pollStepMs));
    }
    const waitedMs = Date.now() - waitStarted;

    let sendMethod = 'enter';
    if (sendBtn && !isStopButton(sendBtn)) {
      sendBtn.click();
      sendMethod = 'button';
    } else {
      ta.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }));
    }

    // 送信直後にも非奪取 focus イベントを1回送出し、フォーカス待ち滞留の軽減を検証 (Issue #113 段階1)
    try {
      window.dispatchEvent(new Event('focus'));
    } catch (_) {}

    // §4 失敗検知: 送信後に入力欄がクリアされたか、メッセージ数が増えたかを確認
    for (let i = 0; i < 10; i++) {
      await new Promise(r => setTimeout(r, 150));
      const afterCount = queryAllFirst(SELECTORS.messageItems).list.length;
      const currentVal = (ta.value || '').trim();
      if (afterCount > beforeCount || currentVal === '') {
        return {
          success: true,
          verified: true,
          textSent: text,
          textLength: text.length,
          sendMethod,
          clickedSend: sendMethod === 'button',
          waitedMs,
          preVisibilityState,
          preHasFocus,
          preStateEnum,
          preSessionState,
          sendBtnDisabledAtCheck
        };
      }
    }

    throw new Error(
      `SEND_VERIFY_FAILED: 送信後にメッセージの反映を確認できませんでした (pre_vis=${preVisibilityState}, pre_focus=${preHasFocus}, pre_state=${preStateEnum}, pre_session=${preSessionState}, btn_disabled=${sendBtnDisabledAtCheck}, send_method=${sendMethod}, waited_ms=${waitedMs})`
    );
  },

  /**
   * 4. ウィンドウリミット（利用枠）の取得 (R5, §16 ガードレール対応, Issue #49 ポーリング待機強化)
   * @param {boolean} passiveOnly true の場合は画面遷移（設定クリック）を一切行わない（ガードレール①）
   * @param {object} options ポーリング間隔・最大待機時間のオプション（テスト・調整用）
   */
  scanDomForLimit,

  async fetchUsageLimit(passiveOnly = false, options = {}) {
    const isSessionVisible = () => {
      if (window.__MASCOT_SESSION_VISIBLE__ === true || window.__MUSE_SESSION_VISIBLE__ === true) return true;
      if (options?.respectDocumentFocus && typeof document.hasFocus === 'function' && document.hasFocus()) {
        return true;
      }
      return false;
    };

    const isDialogOpen = () => {
      return hasOpenDialog();
    };

    const setTrace = (trace) => {
      window.__MUSE_LAST_LIMIT_TRACE__ = trace;
    };

    // 1. まず現在の画面でスキャン
    const immediate = scanDomForLimit();
    if (immediate && (immediate.remaining_percent !== null || immediate.used_percent !== null)) {
      window.__MUSE_CACHED_LIMIT__ = immediate;
      setTrace(`immediate_hit(used=${immediate.used_percent},rem=${immediate.remaining_percent})`);
      return { ...immediate, debug_trace: window.__MUSE_LAST_LIMIT_TRACE__ || 'none' };
    }

    const fallbackResult = (reason = 'unknown') => {
      const base = window.__MUSE_CACHED_LIMIT__ || immediate || {
        plan_name: '無料プラン',
        used_percent: null,
        remaining_percent: null,
        reset_text: 'セッション画面の[設定>一般]で自動取得'
      };
      const cacheTag = window.__MUSE_CACHED_LIMIT__ ? 'cached' : (immediate ? 'immediate_partial' : 'empty');
      setTrace(`${reason}:${cacheTag}`);
      return { ...base, debug_trace: window.__MUSE_LAST_LIMIT_TRACE__ || 'none' };
    };

    const pollIntervalMs = Math.max(10, Number(options?.pollIntervalMs) || 100);
    const maxTabWaitMs = Math.max(pollIntervalMs, Number(options?.maxTabWaitMs) || 1000);
    const maxLimitWaitMs = Math.max(pollIntervalMs, Number(options?.maxLimitWaitMs) || 3000);
    const closeWaitMs = Math.max(10, Number(options?.closeWaitMs) || 200);
    const navWaitMs = Math.max(10, Number(options?.navWaitMs) || 250);

    // ガードレール: 開始時点で既にダイアログが開いている場合はユーザーが操作中のため、絶対に閉じず値のみ読み取る (Issue #49)
    if (isDialogOpen()) {
      if (!passiveOnly) {
        const passiveSteps = Math.ceil(maxTabWaitMs / pollIntervalMs);
        for (let i = 0; i < passiveSteps; i++) {
          await new Promise(r => setTimeout(r, pollIntervalMs));
          const scanned = scanDomForLimit();
          if (scanned && (scanned.used_percent !== null || scanned.remaining_percent !== null)) {
            window.__MUSE_CACHED_LIMIT__ = scanned;
            setTrace('dialog_open_scanned');
            return scanned;
          }
        }
      }
      const dlgEl = document.querySelector('[role="dialog"]');
      const dlgSnap = dlgEl ? (dlgEl.innerText || dlgEl.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 120) : 'no_role_dialog';
      return fallbackResult(`dialog_open_fallback(snap=${dlgSnap})`);
    }

    // ガードレール①: session WebView が可視中、AIが回答生成中、または別リクエスト実行中の場合は自動遷移・Escape送信を抑止 (Issue #34, #49)
    const stopBtn = findActiveStopButton();
    const isGenerating = !!stopBtn;
    if (passiveOnly || isGenerating || isSessionVisible() || window.__MUSE_FETCHING_LIMIT__) {
      const stopLabel = stopBtn ? (stopBtn.getAttribute('aria-label') || stopBtn.getAttribute('title') || '').slice(0, 32) : '';
      return fallbackResult(`guard_skip(passive=${!!passiveOnly},gen=${isGenerating},vis=${isSessionVisible()},busy=${!!window.__MUSE_FETCHING_LIMIT__}${stopLabel ? `,stop=${stopLabel}` : ''})`);
    }

    window.__MUSE_FETCHING_LIMIT__ = true;
    try {
      // 2. 非表示時は「設定 ＞ 一般」を開いて確認し、ガードレール③に従いメインチャットへ明示的に戻す
      const { el: settingsBtn, selector: settingsSel } = queryFirst(SELECTORS.settingsButton);
      if (settingsBtn) {
        const sBtnDesc = (settingsBtn.getAttribute('aria-label') || settingsBtn.getAttribute('title') || settingsBtn.textContent || '').trim().slice(0, 30);
        triggerReactClick(settingsBtn);

        // 設定クリック後、「一般」タブまたは利用枠の描画完了まで最大 maxTabWaitMs ポーリング待機 (Issue #49, #63)
        // 2段階メニュー（「設定」ボタン → ポップオーバー内の「設定」項目 → 設定モーダル）にも対応
        let afterClick = null;
        let generalTab = null;
        let clickedSubSettings = false;
        const tabMaxSteps = Math.ceil(maxTabWaitMs / pollIntervalMs);
        for (let i = 0; i < tabMaxSteps; i++) {
          await new Promise(r => setTimeout(r, pollIntervalMs));
          // ポーリング中にユーザーがセッション画面を表示した場合は即座に中断し、勝手に閉じない
          if (isSessionVisible()) {
            if (afterClick) {
              setTrace('aborted_visible_tab_wait');
              return afterClick;
            }
            return fallbackResult('aborted_visible_tab_wait');
          }
          afterClick = scanDomForLimit();
          if (afterClick && (afterClick.used_percent !== null || afterClick.remaining_percent !== null)) {
            break;
          }
          generalTab = findGeneralTab();
          if (generalTab) {
            triggerReactClick(generalTab);
            break;
          }
          if (!clickedSubSettings) {
            const subSettings = findSettingsSubmenuItem(settingsBtn);
            if (subSettings) {
              triggerReactClick(subSettings);
              clickedSubSettings = true;
            }
          }
        }

        // まだ利用枠が取得できていない場合、非同期API通信・DOM描画完了まで最大 maxLimitWaitMs ポーリング待機 (Issue #49)
        if (!afterClick || (afterClick.used_percent === null && afterClick.remaining_percent === null)) {
          const limitMaxSteps = Math.ceil(maxLimitWaitMs / pollIntervalMs);
          for (let i = 0; i < limitMaxSteps; i++) {
            await new Promise(r => setTimeout(r, pollIntervalMs));
            if (isSessionVisible()) {
              if (afterClick) {
                setTrace('aborted_visible_limit_wait');
                return afterClick;
              }
              return fallbackResult('aborted_visible_limit_wait');
            }
            afterClick = scanDomForLimit();
            if (afterClick && (afterClick.used_percent !== null || afterClick.remaining_percent !== null)) {
              break;
            }
            if (!generalTab) {
              generalTab = findGeneralTab();
              if (generalTab) {
                triggerReactClick(generalTab);
              } else if (!clickedSubSettings) {
                const subSettings = findSettingsSubmenuItem(settingsBtn);
                if (subSettings) {
                  triggerReactClick(subSettings);
                  clickedSubSettings = true;
                }
              }
            }
          }
        }

        // クローズ処理直前にもセッション可視状態を再確認（ユーザーが開いた画面を絶対に閉じない）
        if (isSessionVisible()) {
          if (afterClick && (afterClick.used_percent !== null || afterClick.remaining_percent !== null)) {
            window.__MUSE_CACHED_LIMIT__ = afterClick;
            setTrace('aborted_visible_before_close');
            return afterClick;
          }
          return fallbackResult('aborted_visible_before_close');
        }

        // 失敗時の診断用スナップショット（モーダルを閉じる前に取得）
        let failDiag = '';
        if (!afterClick || (afterClick.used_percent === null && afterClick.remaining_percent === null)) {
          const dlg = document.querySelector('[role="dialog"]');
          const scope = dlg || document.querySelector('[role="menu"], [role="tablist"]') || document;
          const items = Array.from(scope.querySelectorAll('[role="tab"], [role="menuitem"], button, a'))
            .map(el => (el.textContent || el.getAttribute('aria-label') || '').trim().replace(/\s+/g, ' '))
            .filter(Boolean)
            .slice(0, 12);
          failDiag = `,sel=${settingsSel},btn=${sBtnDesc},dlg=${!!dlg},items=[${items.join('|')}]`.slice(0, 220);
        }

        // §16 ガードレール③: Escape 任せにせず、閉じるボタン＋Escape＋チャットナビゲーションで明示的にメインチャットへ戻す
        const { el: closeBtn } = queryFirst(SELECTORS.modalCloseButton);
        if (closeBtn) {
          triggerReactClick(closeBtn);
        }
        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', keyCode: 27, which: 27, bubbles: true }));
        await new Promise(r => setTimeout(r, closeWaitMs));

        // もしメインチャットの入力欄が見えていなければ、左ドックの「チャット」ボタンを明示的にクリック
        if (!isSessionVisible()) {
          const { el: inputAfter } = queryFirst(SELECTORS.chatInput);
          if (!inputAfter) {
            const { el: chatNav } = queryFirst(SELECTORS.chatNavButton);
            if (chatNav) {
              triggerReactClick(chatNav);
              await new Promise(r => setTimeout(r, navWaitMs));
            }
          }
        }

        if (afterClick && (afterClick.used_percent !== null || afterClick.remaining_percent !== null)) {
          window.__MUSE_CACHED_LIMIT__ = afterClick;
          setTrace(`modal_ok(general=${!!generalTab},used=${afterClick.used_percent},rem=${afterClick.remaining_percent})`);
          return afterClick;
        }
        return fallbackResult(`modal_no_limit(general=${!!generalTab}${failDiag})`);
      }

      const chNow = this.detectChallenge();
      const hasInputNow = !!queryFirst(SELECTORS.chatInput).el;
      const diagNow = inspectMusePageDiagnostics(hasInputNow, chNow);
      const diagReason = `no_settings_btn(err=${diagNow.page_error_kind},status=${diagNow.http_status ?? 'none'},login=${diagNow.is_explicit_login},path=${diagNow.url_path},title=${diagNow.doc_title})`;
      const fb = fallbackResult(diagReason);
      return {
        ...fb,
        page_error_kind: diagNow.page_error_kind,
        is_explicit_login: diagNow.is_explicit_login,
        challenge_detected: !!(chNow && chNow.detected)
      };
    } finally {
      window.__MUSE_FETCHING_LIMIT__ = false;
    }
  },

  /**
   * チャット画面の準備状態およびURL一致判定 (Issue #46)
   */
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
    const { el: ta } = queryFirst(SELECTORS.chatInput);
    const docReady = document.readyState === 'complete' || document.readyState === 'interactive';
    const ready = docReady && !!ta && !ta.disabled;

    let urlMatched = true;
    if (expectedUrl) {
      const expNorm = getNormPath(expectedUrl);
      urlMatched = currentNorm === expNorm;
    }

    return {
      ready,
      urlMatched,
      currentUrl: window.location.href
    };
  },

  /**
   * 自動リロード実行前の DOM 安全性チェック (Issue #52)
   * - isGenerating: 回答生成中（停止ボタン表示中）か
   * - hasDraft: セッション入力欄に未送信の下書きが残っているか
   * - isDialogOpen: 設定等のモーダルが開いているか
   */
  inspectReloadSafety() {
    const isGenerating = !!findActiveStopButton();
    const { el: ta } = queryFirst(SELECTORS.chatInput);
    let draftText = '';
    if (ta) {
      if ('value' in ta && typeof ta.value === 'string') {
        draftText = ta.value;
      } else {
        draftText = ta.textContent || '';
      }
    }
    const trimmedDraft = draftText.trim();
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
   * サイドバー項目要素から経過時間ラベル・非表示要素を除いたクリーンなタイトルを抽出する (Issue #136 Phase 2)
   */
  _extractSidebarThreadTitle(rootEl) {
    if (!rootEl) return '';
    const timeOnlyRe = /^(?:\d+\s*[smhdwy]|たった今|今|just now|now|\d+\s*(?:秒|分|時間|日|週|か月|ヶ月|年)前?|\d{1,2}:\d{2}|\d{1,2}\/\d{1,2}|[月火水木金土日](?:曜|曜日)?|(?:mon|tue|wed|thu|fri|sat|sun))$/i;
    const parts = [];
    const walk = (node) => {
      if (!node) return;
      if (node.nodeType === 3) {
        const t = (node.nodeValue || '').replace(/\s+/g, ' ').trim();
        if (t && !timeOnlyRe.test(t)) {
          parts.push(t);
        }
        return;
      }
      if (node.nodeType !== 1) return;
      const tag = (node.tagName || '').toUpperCase();
      if (tag === 'TIME' || tag === 'SVG' || tag === 'SCRIPT' || tag === 'STYLE') return;
      if (node.classList && (node.classList.contains('sr-only') || node.getAttribute('aria-hidden') === 'true')) return;
      try {
        const cs = typeof window.getComputedStyle === 'function' ? window.getComputedStyle(node) : null;
        if (cs && (cs.display === 'none' || cs.visibility === 'hidden' || cs.opacity === '0')) return;
      } catch (_) {}
      if (node.children && node.children.length === 0) {
        const leaf = (node.textContent || '').replace(/\s+/g, ' ').trim();
        if (!leaf || timeOnlyRe.test(leaf)) return;
        parts.push(leaf);
        return;
      }
      for (const child of Array.from(node.childNodes || [])) {
        walk(child);
      }
    };
    walk(rootEl);
    return parts.join(' ').replace(/\s+/g, ' ').trim().slice(0, 200);
  },

  /**
   * サイドバーから既存スレッド一覧をオンデマンド取得する (Issue #136 Phase 2)
   * - 本文内リンクや非スレッドリンクを除外し、id 重複排除・最大 15 件＋現在スレッド保証
   */
  listThreads(options = {}) {
    const maxItems = Math.max(1, Math.min(20, Number(options?.maxItems) || 15));
    const currentOrigin = window.location.origin;
    const currentPath = (window.location.pathname || '').replace(/\/+$/, '');
    const isMainRootRoute = currentPath === '' || currentPath === '/' || /^\/chat$/i.test(currentPath);
    const parseThreadLink = (rawHref) => {
      if (!rawHref || typeof rawHref !== 'string') return null;
      try {
        const u = new URL(rawHref, currentOrigin);
        if (u.origin !== currentOrigin) return null;
        if (u.protocol !== 'https:' && u.protocol !== 'http:') return null;
        const m = u.pathname.match(/^\/(chat|c|conversation|conversations|thread|threads)\/([A-Za-z0-9_-]{2,128})\/?$/);
        if (!m) return null;
        return { prefix: m[1], id: m[2], pathname: `/${m[1]}/${m[2]}` };
      } catch (_) {
        return null;
      }
    };

    // 1. 従来の a[href] 形式はサイドバー領域（nav / aside / [role="navigation"]）かつ本文外のみに限定
    const links = Array.from(document.querySelectorAll('nav a[href], aside a[href], [role="navigation"] a[href]'));
    const seen = new Set();
    const collected = [];
    for (const a of links) {
      if (a.closest && a.closest('main, .prose, [class*="group/msg"]')) continue;
      const parsed = parseThreadLink(a.getAttribute('href') || a.href);
      if (!parsed || seen.has(parsed.id)) continue;
      const rawTitle = this._extractSidebarThreadTitle(a);
      if (!rawTitle) continue;
      const isCurrent =
        a.getAttribute('aria-current') === 'page' ||
        parsed.pathname === currentPath ||
        currentPath.endsWith(`/${parsed.id}`);
      seen.add(parsed.id);
      collected.push({ id: parsed.id, title: rawTitle.slice(0, 200), isCurrent });
    }

    const currentTitle = typeof this.getChatTitle === 'function' ? this.getChatTitle() : null;

    // 2. a[href] が 0 件の場合、React 製サイドバー（「サイドチャット」配下の button/div 項目）を走査
    if (collected.length === 0) {
      const ignoreLabels = new Set(['メインチャット', 'サイドチャット', '検索', 'search', 'main chat', 'side chats', '+', 'new chat', '新しいチャット']);
      const isActiveSidebarItem = (el, title) => {
        if (el.getAttribute('aria-current') === 'page' || el.getAttribute('aria-selected') === 'true' || el.getAttribute('data-active') === 'true') {
          return true;
        }
        try {
          const bg = window.getComputedStyle(el).backgroundColor || '';
          if (bg && bg !== 'rgba(0, 0, 0, 0)' && bg !== 'transparent') {
            const m = bg.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?/);
            if (m) {
              const r = Number(m[1]), g = Number(m[2]), b = Number(m[3]), a = m[4] !== undefined ? Number(m[4]) : 1;
              if (a > 0.05 && !(r > 250 && g > 250 && b > 250)) {
                return true;
              }
            }
          }
        } catch (_) {}
        if (currentTitle && currentTitle !== 'メインチャット') {
          const clean = title.replace(/^📌\s*/, '').replace(/\.\.\.$/, '').trim();
          if (clean.length >= 2 && (currentTitle === clean || currentTitle.startsWith(clean) || clean.startsWith(currentTitle))) {
            return true;
          }
        }
        return false;
      };

      // 「サイドチャット」見出し要素を探し、その親コンテナ配下のクリック可能項目を優先収集
      let sidebarRoot = null;
      let sideChatHeadingTop = 0;
      const allEls = Array.from(document.querySelectorAll('div, span, p, h2, h3, button, section, aside, nav'));
      for (const el of allEls) {
        if (el.children && el.children.length > 2) continue;
        const txt = (el.textContent || '').trim();
        if (txt === 'サイドチャット' || txt.toLowerCase() === 'side chats') {
          const rect = el.getBoundingClientRect ? el.getBoundingClientRect() : null;
          if (rect && rect.left < 380 && rect.width > 0) {
            sideChatHeadingTop = rect.top;
            let p = el.parentElement;
            for (let depth = 0; depth < 4 && p; depth++) {
              const pr = p.getBoundingClientRect ? p.getBoundingClientRect() : null;
              if (pr && pr.height > 150 && pr.width < 420) {
                sidebarRoot = p;
                break;
              }
              p = p.parentElement;
            }
            break;
          }
        }
      }

      const scanRoot = sidebarRoot || document;
      const candidates = Array.from(scanRoot.querySelectorAll('button, [role="button"], a, li, div[tabindex="0"]'));
      const seenTitles = new Set();
      let idx = 0;
      for (const el of candidates) {
        const rect = el.getBoundingClientRect ? el.getBoundingClientRect() : null;
        if (!rect || rect.width < 40 || rect.width > 340 || rect.height < 18 || rect.height > 64) continue;
        if (rect.left > 340) continue;
        if (sideChatHeadingTop > 0 && rect.top <= sideChatHeadingTop + 4) continue;
        const rawTitle = this._extractSidebarThreadTitle(el);
        if (!rawTitle || rawTitle.length > 120) continue;
        if (ignoreLabels.has(rawTitle.toLowerCase()) || ignoreLabels.has(rawTitle)) continue;
        if (seenTitles.has(rawTitle)) continue;
        // 入れ子になった子要素の重複を避けるため、すでに収集した要素の子孫はスキップ
        if (el.closest && el.closest('[data-mascot-thread-id]') && !el.hasAttribute('data-mascot-thread-id')) continue;
        const syntheticId = `muse-sb-${idx++}`;
        el.setAttribute('data-mascot-thread-id', syntheticId);
        seenTitles.add(rawTitle);
        collected.push({
          id: syntheticId,
          title: rawTitle.slice(0, 200),
          isCurrent: isActiveSidebarItem(el, rawTitle)
        });
        if (collected.length >= maxItems) break;
      }
    }

    const anySideCurrent = collected.some((t) => t.isCurrent);
    const mainItem = { id: '__main__', title: 'メインチャット', isCurrent: !anySideCurrent && isMainRootRoute };
    let result = [mainItem, ...collected].slice(0, maxItems);
    if (!result.some((t) => t.isCurrent)) {
      const currentInAll = collected.find((t) => t.isCurrent);
      if (currentInAll) {
        result = [mainItem, currentInAll, ...collected.filter((t) => t.id !== currentInAll.id)].slice(0, maxItems);
      } else {
        const curParsed = parseThreadLink(window.location.href);
        if (curParsed && currentTitle) {
          result = [mainItem, { id: curParsed.id, title: currentTitle.slice(0, 200), isCurrent: true }, ...collected].slice(0, maxItems);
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
   * 指定されたスレッド ID へ切り替える (Issue #136 Phase 2)
   * - URL ではなく id のみを受け取り、形式検証・下書き/生成中保護・DOM再検索クリックを行う
   */
  async switchThread(threadId) {
    if (typeof threadId !== 'string' || !/^[A-Za-z0-9_-]{2,128}$/.test(threadId.trim())) {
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

    const isElementClickableVisible = (el) => {
      if (!el || el.hidden) return false;
      try {
        const cs = typeof window.getComputedStyle === 'function' ? window.getComputedStyle(el) : null;
        if (cs && (cs.display === 'none' || cs.visibility === 'hidden')) return false;
      } catch (_) {}
      const rect = el.getBoundingClientRect ? el.getBoundingClientRect() : null;
      if (rect && rect.width === 0 && rect.height === 0) return false;
      return true;
    };

    const currentOrigin = window.location.origin;
    if (id === '__main__') {
      // 左サイドバー内の「メインチャット」項目を最優先でクリック
      const mainCandidates = Array.from(document.querySelectorAll('button, [role="button"], a, div[tabindex="0"], li'));
      for (const el of mainCandidates) {
        const txt = (el.textContent || '').trim();
        if (txt === 'メインチャット' || txt.toLowerCase() === 'main chat') {
          const rect = el.getBoundingClientRect ? el.getBoundingClientRect() : null;
          if (!rect || (rect.left < 340 && rect.width > 0)) {
            triggerReactClick(el);
            return { success: true, method: 'click', id, title: 'メインチャット' };
          }
        }
      }
      const { el: chatNav } = queryFirst(SELECTORS.chatNavButton);
      if (chatNav) {
        triggerReactClick(chatNav);
        return { success: true, method: 'click', id, title: 'メインチャット' };
      }
      try {
        const mainUrl = new URL('/?__pwa=1', currentOrigin);
        if (mainUrl.origin === currentOrigin) {
          window.location.assign(mainUrl.href);
          return { success: true, method: 'navigate', id, title: 'メインチャット' };
        }
      } catch (_) {}
      return { success: false, reason: 'not_found' };
    }

    // サイドバー合成 ID（muse-sb-*）の場合は listThreads() を再実行せず対象要素から直接タイトル抽出＆可視検証
    if (id.startsWith('muse-sb-')) {
      const targetEl = document.querySelector(`[data-mascot-thread-id="${id}"]`);
      if (targetEl && isElementClickableVisible(targetEl)) {
        const targetTitle = this._extractSidebarThreadTitle(targetEl) || null;
        triggerReactClick(targetEl);
        return { success: true, method: 'click', id, title: targetTitle };
      }
      return { success: false, reason: 'not_found' };
    }

    const links = Array.from(document.querySelectorAll('nav a[href], aside a[href], [role="navigation"] a[href]'));
    for (const a of links) {
      if (a.closest && a.closest('main, .prose, [class*="group/msg"]')) continue;
      try {
        const u = new URL(a.getAttribute('href') || a.href, currentOrigin);
        if (u.origin !== currentOrigin) continue;
        const m = u.pathname.match(/^\/(chat|c|conversation|conversations|thread|threads)\/([A-Za-z0-9_-]{2,128})\/?$/);
        if (m && m[2] === id) {
          const targetTitle = this._extractSidebarThreadTitle(a) || null;
          triggerReactClick(a);
          return { success: true, method: 'click', id, title: targetTitle };
        }
      } catch (_) {}
    }

    return { success: false, reason: 'not_found' };
  }
};

if (typeof window !== 'undefined' && typeof window.__MASCOT_REGISTER_ADAPTER__ === 'function') {
  window.__MASCOT_REGISTER_ADAPTER__(museAdapter);
}
window.__MUSE_BRIDGE__ = window.__MASCOT_BRIDGE__ || museAdapter;

