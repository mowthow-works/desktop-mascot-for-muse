/**
 * bridge_core.js
 *
 * プロバイダ共通のセッション WebView 通信コア（薄い DOM アダプタ層の外側）。
 * - Document Title Bridge 通信プロトコル (__MASCOT_RES__ / __MASCOT_CHUNK_READY__ / __MASCOT_CHUNK__ / __MASCOT_OPEN_URL__)
 * - アダプタ 12 メソッド契約検証 (verifyContract)
 * - Fail-Closed アクションディスパッチャ（未知アクションはページへ例外を投げず安全にエラー応答）
 * - 外部リンククリック・window.open の横取り（許可ホスト判定はアダプタへ委譲）
 */

(function () {
  if (typeof window === 'undefined') return;

  window.__MASCOT_STORE__ = window.__MASCOT_STORE__ || {};
  window.__MASCOT_SESSION_VISIBLE__ = Boolean(window.__MASCOT_SESSION_VISIBLE__);
  window.__MASCOT_ADAPTER__ = window.__MASCOT_ADAPTER__ || null;

  const REQUIRED_ADAPTER_METHODS = [
    'isAllowedHost',
    'detectChallenge',
    'checkHealth',
    'getAvatarState',
    'getAvatarVideoBase64',
    'getMessages',
    'getMessagesMeta',
    'inspectLatestMessage',
    'sendMessage',
    'fetchUsageLimit',
    'checkChatReady',
    'inspectReloadSafety',
  ];

  const CHUNK_SIZE = 2800;

  function getAdapter() {
    return window.__MASCOT_ADAPTER__ || null;
  }

  function verifyContract(adapter = getAdapter()) {
    if (!adapter || typeof adapter !== 'object') {
      return {
        ok: false,
        provider: 'unknown',
        missing: REQUIRED_ADAPTER_METHODS.slice(),
      };
    }
    const missing = REQUIRED_ADAPTER_METHODS.filter(
      (name) => typeof adapter[name] !== 'function'
    );
    return {
      ok: missing.length === 0,
      provider: typeof adapter.providerKey === 'string' ? adapter.providerKey : 'unknown',
      missing,
    };
  }

  function defaultSessionTitle() {
    const adapter = getAdapter();
    if (adapter && typeof adapter.sessionTitle === 'string' && adapter.sessionTitle) {
      return adapter.sessionTitle;
    }
    return 'Mascot - Session';
  }

  function shouldOpenExternally(rawHref, baseHref) {
    if (!rawHref || typeof rawHref !== 'string') return null;
    const trimmed = rawHref.trim();
    if (!trimmed || trimmed.startsWith('#')) return null;

    const adapter = getAdapter();
    const fallbackOrigin =
      (adapter && typeof adapter.defaultOrigin === 'string' && adapter.defaultOrigin) ||
      'https://muse.ai/';

    let parsed;
    try {
      parsed = new URL(
        trimmed,
        baseHref ||
          (typeof window !== 'undefined' && window.location ? window.location.href : fallbackOrigin)
      );
    } catch (_) {
      return null;
    }

    const protocol = (parsed.protocol || '').toLowerCase();
    if (protocol === 'mailto:' || protocol === 'tel:') {
      return parsed.href;
    }
    if (protocol === 'http:' || protocol === 'https:') {
      if (adapter && typeof adapter.isAllowedHost === 'function') {
        if (!adapter.isAllowedHost(parsed.hostname)) {
          return parsed.href;
        }
      }
    }
    return null;
  }

  function notifyOpenExternalUrl(url) {
    if (!url || typeof document === 'undefined') return;
    const prevTitle =
      document.title && !document.title.startsWith('__MASCOT_')
        ? document.title
        : defaultSessionTitle();
    document.title = `__MASCOT_OPEN_URL__:${url}`;
    setTimeout(() => {
      if (document.title.startsWith('__MASCOT_OPEN_URL__:')) {
        document.title = prevTitle;
      }
    }, 100);
  }

  function isAccountManagementHost() {
    const h = (
      (typeof window !== 'undefined' && window.location && window.location.hostname) ||
      ''
    ).toLowerCase();
    return (
      h === 'myaccount.google.com' ||
      h === 'consent.google.com' ||
      h === 'accounts.youtube.com'
    );
  }

  function installExternalLinkInterceptor() {
    if (typeof window === 'undefined' || typeof document === 'undefined') return;
    // Google アカウント管理・同意ページ上では DOM フック・操作系を一切差し込まない（遷移制御は Rust 側で担保）
    if (isAccountManagementHost()) return;
    if (window.__MASCOT_EXTERNAL_LINK_HOOKED__) return;
    window.__MASCOT_EXTERNAL_LINK_HOOKED__ = true;

    document.addEventListener(
      'click',
      (e) => {
        if (!e || e.defaultPrevented) return;
        if (typeof e.button === 'number' && e.button !== 0 && e.button !== 1) return;
        const target = e.target;
        const anchor =
          target && typeof target.closest === 'function' ? target.closest('a[href]') : null;
        if (!anchor) return;
        const rawHref = anchor.getAttribute('href');
        const extUrl = shouldOpenExternally(rawHref);
        if (!extUrl) return;
        e.preventDefault();
        e.stopPropagation();
        notifyOpenExternalUrl(extUrl);
      },
      true
    );

    if (typeof window.open === 'function') {
      const origOpen = window.open.bind(window);
      window.open = function (url, target, features) {
        if (typeof url === 'string' && url.length > 0) {
          const extUrl = shouldOpenExternally(url);
          if (extUrl) {
            notifyOpenExternalUrl(extUrl);
            return null;
          }
        }
        return origOpen(url, target, features);
      };
    }
  }

  const bridge = {
    REQUIRED_ADAPTER_METHODS,
    verifyContract,
    shouldOpenExternally,

    isAllowedHost(hostname) {
      const adapter = getAdapter();
      return !!(adapter && typeof adapter.isAllowedHost === 'function' && adapter.isAllowedHost(hostname));
    },

    extractAvatarName() {
      const adapter = getAdapter();
      return adapter && typeof adapter.extractAvatarName === 'function'
        ? adapter.extractAvatarName()
        : null;
    },

    extractChatTitle() {
      const adapter = getAdapter();
      return adapter && typeof adapter.extractChatTitle === 'function'
        ? adapter.extractChatTitle()
        : null;
    },

    scanDomForLimit() {
      const adapter = getAdapter();
      return adapter && typeof adapter.scanDomForLimit === 'function'
        ? adapter.scanDomForLimit()
        : null;
    },

    detectChallenge() {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.detectChallenge !== 'function') {
        return {
          detected: false,
          kind: 'none',
          reason: '',
          url: (typeof window !== 'undefined' && window.location && window.location.href) || '',
          matched_selector: '',
        };
      }
      return adapter.detectChallenge();
    },

    async checkHealth() {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.checkHealth !== 'function') {
        throw new Error('ADAPTER_MISSING: checkHealth');
      }
      return adapter.checkHealth();
    },

    async getAvatarState() {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.getAvatarState !== 'function') {
        throw new Error('ADAPTER_MISSING: getAvatarState');
      }
      return adapter.getAvatarState();
    },

    async getAvatarVideoBase64() {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.getAvatarVideoBase64 !== 'function') {
        throw new Error('ADAPTER_MISSING: getAvatarVideoBase64');
      }
      return adapter.getAvatarVideoBase64();
    },

    async getMessages(limit = 5) {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.getMessages !== 'function') {
        throw new Error('ADAPTER_MISSING: getMessages');
      }
      return adapter.getMessages(limit);
    },

    async getMessagesMeta(limit = 5, includeMessages = false) {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.getMessagesMeta !== 'function') {
        throw new Error('ADAPTER_MISSING: getMessagesMeta');
      }
      return adapter.getMessagesMeta(limit, includeMessages);
    },

    async inspectLatestMessage() {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.inspectLatestMessage !== 'function') {
        throw new Error('ADAPTER_MISSING: inspectLatestMessage');
      }
      return adapter.inspectLatestMessage();
    },

    async sendMessage(text, options) {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.sendMessage !== 'function') {
        throw new Error('ADAPTER_MISSING: sendMessage');
      }
      return adapter.sendMessage(text, options);
    },

    async fetchUsageLimit(passiveOnly = false, options = {}) {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.fetchUsageLimit !== 'function') {
        throw new Error('ADAPTER_MISSING: fetchUsageLimit');
      }
      return adapter.fetchUsageLimit(passiveOnly, options);
    },

    async checkChatReady(expectedUrl) {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.checkChatReady !== 'function') {
        throw new Error('ADAPTER_MISSING: checkChatReady');
      }
      return adapter.checkChatReady(expectedUrl);
    },

    inspectReloadSafety() {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.inspectReloadSafety !== 'function') {
        throw new Error('ADAPTER_MISSING: inspectReloadSafety');
      }
      return adapter.inspectReloadSafety();
    },

    async listThreads(options = {}) {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.listThreads !== 'function') {
        return { status: 'unsupported', threads: [], currentTitle: null };
      }
      return adapter.listThreads(options);
    },

    async switchThread(id, options = {}) {
      const adapter = getAdapter();
      if (!adapter || typeof adapter.switchThread !== 'function') {
        return { success: false, reason: 'unsupported' };
      }
      return adapter.switchThread(id, options);
    },

    /**
     * Title Bridge アクション実行ディスパッチャー（Fail-Closed）
     */
    async executeAction(action, args, nonce) {
      let payload;
      try {
        const adapter = getAdapter();
        if (action === 'verify_contract') {
          payload = { ok: true, data: verifyContract(adapter) };
        } else if (!adapter) {
          payload = { ok: false, error: 'ADAPTER_NOT_REGISTERED' };
        } else {
          let result;
          let handled = true;
          switch (action) {
            case 'detect_challenge':
              result = this.detectChallenge();
              break;
            case 'check_health':
              result = await this.checkHealth();
              break;
            case 'get_avatar':
              result = await this.getAvatarVideoBase64();
              break;
            case 'get_avatar_state':
              result = await this.getAvatarState();
              break;
            case 'get_messages':
              result = await this.getMessages(args?.limit);
              break;
            case 'get_messages_meta':
              result = await this.getMessagesMeta(args?.limit, !!args?.includeMessages);
              break;
            case 'inspect_latest':
              result = await this.inspectLatestMessage();
              break;
            case 'check_chat_ready':
              result = await this.checkChatReady(args?.expectedUrl);
              break;
            case 'inspect_reload_safety':
              result = this.inspectReloadSafety();
              break;
            case 'send_message':
              result = await this.sendMessage(args?.text, args?.options);
              break;
            case 'fetch_limit':
              result = await this.fetchUsageLimit(!!args?.passiveOnly, args?.options);
              break;
            case 'list_threads':
              if (typeof this.listThreads !== 'function') {
                result = { status: 'unsupported', threads: [], currentTitle: null };
              } else {
                result = await this.listThreads(args?.options);
              }
              break;
            case 'switch_thread':
              if (typeof this.switchThread !== 'function') {
                result = { success: false, reason: 'unsupported' };
              } else {
                result = await this.switchThread(args?.id, args?.options);
              }
              break;
            default:
              handled = false;
              if (typeof console !== 'undefined' && typeof console.warn === 'function') {
                console.warn('[MascotBridge] Ignored unknown action:', action);
              }
              payload = { ok: false, error: `UNKNOWN_ACTION: ${String(action)}` };
              break;
          }
          if (handled) {
            payload = { ok: true, data: result };
          }
        }
      } catch (err) {
        payload = {
          ok: false,
          error: err && err.message ? err.message : String(err),
          stack: err && err.stack ? err.stack : null,
        };
      }

      try {
        const encoded = encodeURIComponent(JSON.stringify(payload));
        if (encoded.length <= CHUNK_SIZE) {
          document.title = `__MASCOT_RES__:${nonce}:${encoded}`;
        } else {
          window.__MASCOT_STORE__[nonce] = encoded;
          const total = Math.ceil(encoded.length / CHUNK_SIZE);
          document.title = `__MASCOT_CHUNK_READY__:${nonce}:${total}`;
        }
      } catch (encodeErr) {
        if (typeof console !== 'undefined' && typeof console.warn === 'function') {
          console.warn('[MascotBridge] Failed to encode title response:', encodeErr);
        }
      }
    },

    serveChunk(nonce, idx) {
      const data = window.__MASCOT_STORE__[nonce];
      if (!data) {
        document.title = `__MASCOT_CHUNK__:${nonce}:${idx}:ERROR_NO_DATA`;
        return;
      }
      const start = idx * CHUNK_SIZE;
      const chunk = data.slice(start, start + CHUNK_SIZE);
      document.title = `__MASCOT_CHUNK__:${nonce}:${idx}:${chunk}`;
    },

    cleanup(nonce) {
      delete window.__MASCOT_STORE__[nonce];
      if (
        nonce &&
        (document.title.startsWith(`__MASCOT_RES__:${nonce}:`) ||
          document.title.startsWith(`__MASCOT_CHUNK_READY__:${nonce}:`) ||
          document.title.startsWith(`__MASCOT_CHUNK__:${nonce}:`))
      ) {
        document.title = defaultSessionTitle();
      }
    },
  };

  window.__MASCOT_BRIDGE__ = bridge;
  window.__MASCOT_REGISTER_ADAPTER__ = function (adapter) {
    window.__MASCOT_ADAPTER__ = adapter;
    installExternalLinkInterceptor();
    return verifyContract(adapter);
  };

  installExternalLinkInterceptor();
})();
