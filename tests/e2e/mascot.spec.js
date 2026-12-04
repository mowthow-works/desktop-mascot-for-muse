import { test, expect } from '@playwright/test';

test.describe('Desktop Mascot for Muse - Real Browser UI & Layout Regression Suite', () => {
  test.beforeEach(async ({ page }) => {
    // Inject Tauri IPC mock before page scripts run
    await page.addInitScript(() => {
      window.__TAURI_INVOKED__ = [];
      window.__TAURI_LISTENERS__ = {};
      window.__MOCK_AVATAR_STATE__ = { state: 'idle', statusText: 'リンク済み' };
      window.__MOCK_MESSAGES__ = [
        { role: 'assistant', text: 'こんにちは！何かお手伝いしましょうか？' },
      ];
      window.__MOCK_GADGET_CONFIG__ = {
        size_mode: 'mascot',
        mascot_scale: 'standard',
        mascot_bubble_on_left: true,
        message_limit: 5,
        avatar_name: 'ラッキー',
        update_notify_enabled: true,
      };
      window.__MOCK_UPDATE_INFO__ = {
        update_available: false,
        current_version: '1.1.11',
        latest_version: null,
        show_badge: false,
        show_bubble: false,
        distribution_url: 'https://mowthow-works.com/desktop-mascot-for-muse/',
        notify_enabled: true,
      };

      window.__TAURI__ = {
        core: {
          invoke: async (cmd, args) => {
            window.__TAURI_INVOKED__.push({ cmd, args });
            if (cmd === 'get_gadget_config') {
              return window.__MOCK_GADGET_CONFIG__;
            }
            if (cmd === 'check_for_app_update') {
              return window.__MOCK_UPDATE_INFO__;
            }
            if (cmd === 'handle_update_notification_action') {
              return {
                ...window.__MOCK_UPDATE_INFO__,
                show_bubble: false,
              };
            }
            if (cmd === 'open_release_page') {
              return null;
            }
            if (cmd === 'set_update_notify_enabled') {
              window.__MOCK_GADGET_CONFIG__.update_notify_enabled = !!args?.enabled;
              return {
                ...window.__MOCK_UPDATE_INFO__,
                notify_enabled: !!args?.enabled,
                show_badge: false,
                show_bubble: false,
              };
            }
            if (cmd === 'get_mcp_status') {
              return window.__MOCK_MCP_STATUS__ || {
                enabled: false,
                running: false,
                port: 18765,
                endpoint_url: 'http://127.0.0.1:18765/mcp',
                auth_token: '',
                last_error: null,
                active_job_id: null,
              };
            }
            if (cmd === 'update_mcp_config') {
              const port = Number(args?.port) || 18765;
              const enabled = !!args?.enabled;
              const prevToken = window.__MOCK_MCP_STATUS__?.auth_token || '';
              const authToken = enabled && !prevToken ? 'generated_mcp_token_abc123' : prevToken;
              window.__MOCK_MCP_STATUS__ = {
                enabled,
                running: enabled,
                port,
                endpoint_url: `http://127.0.0.1:${port}/mcp`,
                auth_token: authToken,
                last_error: null,
                active_job_id: null,
              };
              return window.__MOCK_MCP_STATUS__;
            }
            if (cmd === 'regenerate_mcp_token') {
              const cur = window.__MOCK_MCP_STATUS__ || {
                enabled: true,
                running: true,
                port: 18765,
                endpoint_url: 'http://127.0.0.1:18765/mcp',
              };
              window.__MOCK_MCP_STATUS__ = {
                ...cur,
                auth_token: 'regenerated_mcp_token_xyz789',
                last_error: null,
                active_job_id: null,
              };
              return window.__MOCK_MCP_STATUS__;
            }
            if (cmd === 'get_session_status') {
              return {
                exists: true,
                visible: false,
                url: 'https://muse.ai/chat/dedicated-room-123',
              };
            }
            if (cmd === 'get_avatar_video_pack') {
              return {
                idle: 'data:video/mp4;base64,AAAA',
                waking: 'data:video/mp4;base64,BBBB',
                working: 'data:video/mp4;base64,CCCC',
                making_something: 'data:video/mp4;base64,DDDD',
                milestone_level_up: 'data:video/mp4;base64,EEEE',
                plugins: [],
                setting: {
                  sound_enabled: false,
                  bubble_display_duration_sec: 30,
                  idle_threshold_sec: 180,
                },
                quotes: {},
              };
            }
            if (cmd === 'get_usage_limit') {
              return {
                plan_name: 'Proプラン',
                used_percent: 20,
                remaining_percent: 80,
                reset_text: '1週間の上限は11月14日にリセットされます',
              };
            }
            if (cmd === 'get_chat_messages') {
              return window.__MOCK_MESSAGES__;
            }
            if (cmd === 'get_avatar_state') {
              return window.__MOCK_AVATAR_STATE__;
            }
            if (cmd === 'check_bridge_health') {
              return {
                avatar_name: 'ラッキー',
                avatar_state: window.__MOCK_AVATAR_STATE__.state,
                r1_avatar: { ok: true, selector: 'video' },
                r2_messages: { ok: true, selector: '.group/msg' },
                r3_input: { ok: true, selector: 'textarea' },
                r5_limit: { ok: true, selector: 'button' },
              };
            }
            if (cmd === 'get_plugin_configs') {
              return {
                setting: {
                  avatar_name: 'ラッキー',
                  idle_threshold_sec: 180,
                  action_interval_sec: 180,
                  default_duration_sec: 30,
                  bubble_display_duration_sec: 30,
                  touch_reaction_duration_sec: 8,
                  sound_enabled: true,
                  sound_volume: 45,
                  live_quotes: {
                    enabled: false,
                    target_mode: 'main',
                    custom_chat_url: '',
                    batch_count: 4,
                    min_interval_min: 60,
                    daily_limit: 6,
                    quiet_hours_start: '22:00',
                    quiet_hours_end: '07:00',
                  },
                },
                quotes: {
                  touch_reactions: ['はーい！'],
                  default_idle_quotes: ['今日もいい天気だね'],
                  videos: {},
                },
              };
            }
            if (cmd === 'sync_mascot_bubble_direction') return true;
            return true;
          },
        },
        event: {
          listen: async (eventName, cb) => {
            window.__TAURI_LISTENERS__[eventName] = cb;
            return () => {};
          },
        },
      };
    });
  });

  test('Issue #35, #36: ステータスピル表示・非表示切り替え時にアバターの位置が 1px もブレないこと', async ({ page }) => {
    await page.goto('/index.html');
    await expect(page.locator('body')).toHaveClass(/mode-mascot/);

    const avatarContainer = page.locator('#avatar-container');
    const statusPill = page.locator('#avatar-status-pill');

    // 初期状態（idle / リンク済み）ではステータスピルは非表示
    await expect(statusPill).toBeHidden();
    const rectBefore = await avatarContainer.boundingBox();
    expect(rectBefore).not.toBeNull();

    // Muse が動作中（考え中...）に変化した場合をシミュレート
    await page.evaluate(async () => {
      window.__MOCK_AVATAR_STATE__ = { state: 'working', statusText: '考え中...' };
      if (typeof syncAvatarStateWithMuse === 'function') {
        await syncAvatarStateWithMuse();
      }
    });

    await expect(statusPill).toBeVisible();
    await expect(page.locator('#avatar-status-text')).toHaveText('🛠️ 考え中...');

    const rectDuringWorking = await avatarContainer.boundingBox();
    expect(rectDuringWorking).not.toBeNull();

    // アバターの X, Y, Width, Height が 1px もブレていないことを検証
    expect(Math.round(rectDuringWorking.x)).toBe(Math.round(rectBefore.x));
    expect(Math.round(rectDuringWorking.y)).toBe(Math.round(rectBefore.y));
    expect(Math.round(rectDuringWorking.width)).toBe(Math.round(rectBefore.width));
    expect(Math.round(rectDuringWorking.height)).toBe(Math.round(rectBefore.height));

    // 再び idle（リンク済み）に戻ったときにピルが消え、位置も変わらないこと
    await page.evaluate(async () => {
      window.__MOCK_AVATAR_STATE__ = { state: 'idle', statusText: 'リンク済み' };
      if (typeof syncAvatarStateWithMuse === 'function') {
        await syncAvatarStateWithMuse();
      }
    });
    await expect(statusPill).toBeHidden();
  });

  test('Issue #25: マスコットスケール切替 (small / standard / large) で実描画サイズが正確に変化すること', async ({ page }) => {
    await page.goto('/index.html');
    const avatarContainer = page.locator('#avatar-container');

    // standard (116px)
    const boxStd = await avatarContainer.boundingBox();
    expect(Math.round(boxStd.width)).toBe(116);

    // small (93px)
    await page.evaluate(() => {
      window.__TAURI_LISTENERS__['mascot-scale-changed']({ payload: 'small' });
    });
    const boxSmall = await avatarContainer.boundingBox();
    expect(Math.round(boxSmall.width)).toBe(93);

    // large (145px)
    await page.evaluate(() => {
      window.__TAURI_LISTENERS__['mascot-scale-changed']({ payload: 'large' });
    });
    const boxLarge = await avatarContainer.boundingBox();
    expect(Math.round(boxLarge.width)).toBe(145);
  });

  test('Issue #32: 選択肢付き返答の吹き出し表示とワンクリック返信が正常に動作すること', async ({ page }) => {
    await page.goto('/index.html');

    // まず初回同期（過去ログのベースライン記録）を実行し、その後に選択肢付きの新着メッセージを配信
    await page.evaluate(async () => {
      await loadChatMessages();
      window.__MOCK_MESSAGES__ = [
        { role: 'assistant', text: 'こんにちは！何かお手伝いしましょうか？' },
        {
          role: 'assistant',
          text: '進める方針を選んでね！',
          options: ['方針Aで実行', '方針Bで実行'],
        },
      ];
      await loadChatMessages();
    });

    const bubble = page.locator('#mascot-bubble');
    await expect(bubble).toBeVisible();

    // タイピング完了後に選択肢ボタンが表示されるのを待つ
    const optionBtnA = page.locator('.mascot-option-btn', { hasText: '方針Aで実行' });
    await expect(optionBtnA).toBeVisible({ timeout: 5000 });

    // 選択肢ボタンをクリックしてワンクリック送信
    await optionBtnA.click();

    const sentCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'send_chat_message' && c.args?.text === '方針Aで実行'
      );
    });
    expect(sentCall).toBeTruthy();
  });

  test('Issue #37, #39: 設定画面のタブ切り替え、専用チャットURL登録ボタン、設定保存が正常に機能すること', async ({ page }) => {
    await page.setViewportSize({ width: 640, height: 720 });
    await page.goto('/settings.html');

    // 初期状態でタイマータブが表示されていること
    await expect(page.locator('#tab-timers')).toBeVisible();
    await expect(page.locator('#input-avatar-name')).toHaveValue('ラッキー');

    // 「🎬 放置アクション ＆ セリフ」タブへ切り替え
    await page.locator('.tab-btn[data-tab="tab-quotes"]').click();
    await expect(page.locator('#tab-quotes')).toBeVisible();

    // 専用チャットURLモードを選択するとURL入力欄が表示されること
    await expect(page.locator('#live-quotes-custom-url-group')).toBeHidden();
    await page.locator('input[name="live-quotes-target-mode"][value="custom"]').check();
    await expect(page.locator('#live-quotes-custom-url-group')).toBeVisible();

    // 「📍 今開いているチャットを登録」ボタンをクリックするとセッションの現在URLが入ること
    await page.locator('#btn-fill-current-chat-url').click();
    await expect(page.locator('#live-quotes-custom-url')).toHaveValue(
      'https://muse.ai/chat/dedicated-room-123'
    );

    // 「💾 保存して適用」をクリックすると save_plugin_configs が呼ばれること
    await page.locator('#btn-save').click();
    const savedCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find((c) => c.cmd === 'save_plugin_configs');
    });
    expect(savedCall).toBeTruthy();
    expect(savedCall.args.setting.live_quotes.target_mode).toBe('custom');
    expect(savedCall.args.setting.live_quotes.custom_chat_url).toBe(
      'https://muse.ai/chat/dedicated-room-123'
    );
  });

  test('Issue #50: 長文メッセージのタイピング表示時に .mascot-bubble-body のスクロールが最下部へ自動追従すること', async ({ page }) => {
    await page.goto('/index.html');

    const longMessage = Array.from({ length: 12 }, (_, i) => `${i + 1}行目: 長文スクロール自動追従の検証メッセージです。`).join('\n');

    await page.evaluate(async (msg) => {
      await loadChatMessages();
      window.__MOCK_MESSAGES__ = [
        { role: 'assistant', text: 'こんにちは！何かお手伝いしましょうか？' },
        { role: 'assistant', text: msg },
      ];
      await loadChatMessages();
    }, longMessage);

    const bubble = page.locator('#mascot-bubble');
    await expect(bubble).toBeVisible();

    // タイピングが完了して末尾の「12行目」が表示されるまで待機
    await expect(page.locator('#mascot-bubble-text')).toContainText('12行目:', { timeout: 5000 });

    const scrollMetrics = await page.evaluate(() => {
      const body = document.querySelector('.mascot-bubble-body');
      return {
        scrollTop: body.scrollTop,
        scrollHeight: body.scrollHeight,
        clientHeight: body.clientHeight,
      };
    });

    expect(scrollMetrics.scrollHeight).toBeGreaterThan(scrollMetrics.clientHeight);
    expect(scrollMetrics.scrollTop).toBeGreaterThan(0);
    // 最下部付近までスクロール追従していること
    expect(scrollMetrics.scrollTop + scrollMetrics.clientHeight).toBeGreaterThanOrEqual(
      scrollMetrics.scrollHeight - 5
    );
  });

  test('Issue #68: クイック入力バー展開時におまかせショートカットが表示され、クリックで入力欄にプレビューセット・送信できること', async ({ page }) => {
    await page.goto('/index.html');

    // 右クリックでクイック入力バーを展開
    await page.locator('#avatar-container').click({ button: 'right' });
    const inputBar = page.locator('#mascot-input-bar');
    await expect(inputBar).toBeVisible();

    const chips = page.locator('.mascot-shortcut-chip');
    await expect(chips).toHaveCount(4);

    // 「会話を仕切り直して」をクリックすると即送信されず入力欄へセットされる
    await page.locator('.mascot-shortcut-chip', { hasText: '会話を仕切り直して' }).click();
    const inputField = page.locator('#mascot-input-field');
    await expect(inputField).toHaveValue(/引き継ぎメモを作って/);
    await expect(page.locator('#mascot-shortcut-note')).toHaveClass(/is-selected/);

    const sentBeforeConfirm = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.some((c) => c.cmd === 'send_chat_message');
    });
    expect(sentBeforeConfirm).toBe(false);

    // 送信ボタンで確定送信されること
    await page.locator('#btn-mascot-input-send').click();
    const sentAfterConfirm = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'send_chat_message' && c.args?.text?.includes('引き継ぎメモを作って')
      );
    });
    expect(sentAfterConfirm).toBeTruthy();
    await expect(inputBar).toBeHidden();
  });

  test('Issue #70: 新バージョン検知時に更新バッジ・アップデート吹き出しが表示され、吹き出し本体とバッジのクリックが正しく動作すること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__MOCK_UPDATE_INFO__ = {
        update_available: true,
        current_version: '1.1.11',
        latest_version: '1.2.0',
        show_badge: true,
        show_bubble: true,
        distribution_url: 'https://mowthow-works.com/desktop-mascot-for-muse/',
        notify_enabled: true,
      };
    });

    await page.goto('/index.html');

    const updateBadge = page.locator('#avatar-update-badge');
    const bubble = page.locator('#mascot-bubble');
    await expect(updateBadge).toBeVisible();
    await expect(updateBadge).toHaveText('↑');
    await expect(bubble).toBeVisible();
    await expect(bubble).toHaveClass(/is-update/);
    await expect(bubble.locator('.mascot-bubble-title')).toHaveText('🔔 アップデート');

    // タイピング完了後に3つのアクションボタンが表示されること
    await expect(page.locator('.mascot-update-action-open')).toBeVisible({ timeout: 5000 });
    await expect(page.locator('.mascot-update-action-snooze')).toBeVisible();
    await expect(page.locator('.mascot-update-action-skip')).toBeVisible();

    // 吹き出し本体をクリックしても restore_from_mascot は呼ばれず、open アクションが呼ばれること
    await page.locator('#mascot-bubble-text').click();
    await expect(bubble).toBeHidden();

    const bubbleClickResult = await page.evaluate(() => ({
      calledRestore: window.__TAURI_INVOKED__.some((c) => c.cmd === 'restore_from_mascot'),
      openAction: window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'handle_update_notification_action' && c.args?.action === 'open'
      ),
    }));
    expect(bubbleClickResult.calledRestore).toBe(false);
    expect(bubbleClickResult.openAction).toBeTruthy();
    expect(bubbleClickResult.openAction.args.version).toBe('1.2.0');

    // ネームプレート横の ↑ バッジをクリックすると open_release_page が呼ばれること
    await expect(updateBadge).toBeVisible();
    await updateBadge.click();
    const badgeClickResult = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.some((c) => c.cmd === 'open_release_page');
    });
    expect(badgeClickResult).toBe(true);
  });

  test('Issue #70: 設定画面でアップデート通知のON/OFFトグルを変更し保存すると set_update_notify_enabled が呼ばれること', async ({ page }) => {
    await page.setViewportSize({ width: 640, height: 720 });
    await page.goto('/settings.html');

    await expect(page.locator('#tab-timers')).toBeVisible();
    const toggleInput = page.locator('#toggle-update-notify-enabled');
    const toggleSwitch = page.locator('label.toggle-switch:has(#toggle-update-notify-enabled)');
    await expect(toggleInput).toBeAttached();
    await expect(toggleSwitch).toBeVisible();
    await expect(toggleInput).toBeChecked();

    await toggleSwitch.click();
    await expect(toggleInput).not.toBeChecked();

    await page.locator('#btn-save').click();
    const saveUpdateNotifyCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find((c) => c.cmd === 'set_update_notify_enabled');
    });
    expect(saveUpdateNotifyCall).toBeTruthy();
    expect(saveUpdateNotifyCall.args).toEqual({ enabled: false });
  });

  test('Issue #72: 設定画面で外部 TTS ブリッジ設定を変更・保存およびテスト再生できること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__ORIG_TAURI_INVOKE_WRAP__ = true;
    });
    await page.setViewportSize({ width: 640, height: 820 });
    await page.goto('/settings.html');

    await expect(page.locator('#tab-timers')).toBeVisible();
    const ttsToggle = page.locator('#toggle-tts-enabled');
    const ttsToggleSwitch = page.locator('label.toggle-switch:has(#toggle-tts-enabled)');
    const ttsUrlInput = page.locator('#input-tts-endpoint-url');
    const ttsTimeoutInput = page.locator('#input-tts-timeout');
    const ttsVolumeInput = page.locator('#input-tts-volume');

    await expect(ttsToggle).not.toBeChecked();
    await expect(ttsUrlInput).toHaveValue('http://127.0.0.1:8080/tts');
    await expect(ttsTimeoutInput).toHaveValue('30');
    await expect(ttsVolumeInput).toHaveValue('80');

    await ttsToggleSwitch.click();
    await expect(ttsToggle).toBeChecked();
    await ttsUrlInput.fill('http://127.0.0.1:18080/tts');
    await ttsTimeoutInput.fill('20');
    await ttsVolumeInput.fill('65');
    await ttsVolumeInput.dispatchEvent('input');
    await expect(page.locator('#tts-volume-display')).toHaveText('65%');

    await page.locator('#btn-save').click();
    const savePluginCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find((c) => c.cmd === 'save_plugin_configs');
    });
    expect(savePluginCall).toBeTruthy();
    expect(savePluginCall.args.setting.tts).toEqual({
      enabled: true,
      endpoint_url: 'http://127.0.0.1:18080/tts',
      volume: 65,
      timeout_sec: 20,
    });

    // テスト再生ボタン押下で synthesize_tts_audio が呼ばれること
    await page.locator('#btn-test-tts').click();
    const testTtsCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find((c) => c.cmd === 'synthesize_tts_audio');
    });
    expect(testTtsCall).toBeTruthy();
    expect(testTtsCall.args.endpointUrl).toBe('http://127.0.0.1:18080/tts');
    expect(testTtsCall.args.timeoutSec).toBe(20);
  });

  test('Issue #79: 設定画面のフォルダ・データ管理タブでリップシンク基準画像UIが表示され、元動画選択・プロンプトコピー・フォルダ操作が機能すること', async ({ page }) => {
    await page.setViewportSize({ width: 640, height: 820 });
    await page.goto('/settings.html');

    await page.locator('.tab-btn[data-tab="tab-folders"]').click();
    await expect(page.locator('#tab-folders')).toBeVisible();
    await expect(page.locator('#lipsync-source-video')).toBeVisible();
    await expect(page.locator('#btn-export-lipsync-close')).toBeVisible();

    // 旧方式(2x2)は初期折りたたみ状態であり、展開すると操作できること
    await expect(page.locator('#btn-copy-lipsync-prompt')).toBeHidden();
    await page.locator('#lipsync-legacy-2x2-details summary').click();
    await expect(page.locator('#btn-copy-lipsync-prompt')).toBeVisible();
    await expect(page.locator('#btn-import-lipsync-grid')).toBeVisible();

    // lipsync フォルダを開くボタン押下で open_avatar_dir(target: 'lipsync') が呼ばれること
    await page.locator('#btn-open-lipsync-dir').click();
    const openLipsyncCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'open_avatar_dir' && c.args?.target === 'lipsync'
      );
    });
    expect(openLipsyncCall).toBeTruthy();

    // AI差分プロンプトコピー押下でステータスメッセージが表示されること
    await page.locator('#btn-copy-lipsync-prompt').click();
    await expect(page.locator('#status-message')).toContainText('プロンプト');
  });

  test('Issue #81, #82: 設定画面のフォルダ・データ管理タブで目・口パーツ切り出しツールが表示され、5種パーツ選択・文言・プレビュー重なり表示・専用プロンプトコピーが機能すること', async ({ page }) => {
    await page.setViewportSize({ width: 640, height: 820 });
    await page.goto('/settings.html');

    await page.locator('.tab-btn[data-tab="tab-folders"]').click();
    await expect(page.locator('#lipsync-part-cutout-card')).toBeVisible();
    await expect(page.locator('#lipsync-part-canvas')).toBeVisible();
    await expect(page.locator('#lipsync-part-target')).toBeVisible();
    await expect(page.locator('#btn-load-part-source')).toContainText('パーツを切り出す画像を選択する');

    // 口3種 + 目2種の計5種すべてが選択肢に揃っていること
    const optionValues = await page.locator('#lipsync-part-target option').evaluateAll(
      (els) => els.map((e) => e.value)
    );
    expect(optionValues).toEqual([
      'mouth_small.png',
      'mouth_mid.png',
      'mouth_open.png',
      'eye_half.png',
      'eye_close.png',
    ]);

    // 空状態案内ラベルがキャンバス幅内に重なり配置され、右端に押し出されて縦潰れしていないこと
    const emptyBox = await page.locator('#lipsync-part-canvas-empty').boundingBox();
    expect(emptyBox).toBeTruthy();
    expect(emptyBox.width).toBeGreaterThan(120);

    // 初期状態（mouth_open.png）では目左右切替は非表示
    await expect(page.locator('#part-eye-selector-row')).toBeHidden();

    // eye_close.png を選択すると左目・右目切替が表示され、専用プロンプトコピーが動作する
    await page.locator('#lipsync-part-target').selectOption('eye_close.png');
    await expect(page.locator('#part-eye-selector-row')).toBeVisible();

    await page.locator('#btn-copy-part-prompt').click();
    await expect(page.locator('#status-message')).toContainText('eye_close.png');
  });

  test('Issue #86: 設定画面で MCP サーバー連携を有効化・ポート変更・保存・トークン再生成・スニペットコピーができること', async ({ page }) => {
    await page.setViewportSize({ width: 640, height: 820 });
    await page.goto('/settings.html');

    await expect(page.locator('#toggle-mcp-enabled')).not.toBeChecked();
    await expect(page.locator('#mcp-status-badge')).toHaveText('停止中');
    await expect(page.locator('#input-mcp-port')).toHaveValue('18765');

    // 有効化してポートを変更して保存
    await page.locator('label.toggle-switch:has(#toggle-mcp-enabled)').click();
    await expect(page.locator('#toggle-mcp-enabled')).toBeChecked();
    await page.locator('#input-mcp-port').fill('19876');
    await page.locator('#btn-save').click();

    await expect(page.locator('#mcp-status-badge')).toHaveText('稼働中');
    await expect(page.locator('#mcp-endpoint-display')).toHaveText('http://127.0.0.1:19876/mcp');
    await expect(page.locator('#input-mcp-token')).toHaveValue('generated_mcp_token_abc123');
    await expect(page.locator('#mcp-config-snippet')).toHaveValue(/http:\/\/127\.0\.0\.1:19876\/mcp/);
    await expect(page.locator('#mcp-config-snippet')).toHaveValue(/Bearer generated_mcp_token_abc123/);

    const updateCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find((c) => c.cmd === 'update_mcp_config');
    });
    expect(updateCall).toBeTruthy();
    expect(updateCall.args).toEqual({ enabled: true, port: 19876 });

    // トークン再生成とスニペットコピー
    await page.locator('#btn-regenerate-mcp-token').click();
    await expect(page.locator('#input-mcp-token')).toHaveValue('regenerated_mcp_token_xyz789');
    await expect(page.locator('#mcp-config-snippet')).toHaveValue(/Bearer regenerated_mcp_token_xyz789/);

    await page.locator('#btn-copy-mcp-snippet').click();
    await expect(page.locator('#status-message')).toContainText('mcp_config.json');
  });
});
