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
            if (cmd === 'check_tts_bridge_health') {
              if (window.__MOCK_TTS_HEALTH__) return window.__MOCK_TTS_HEALTH__;
              return {
                state: 'ready',
                http_status: 200,
                backend: 'voicevox',
                backend_ready: true,
                irodori_loaded: null,
                backend_error: null,
                version: '0.2.0',
                message: '稼働中 (backend: voicevox)',
              };
            }
            if (cmd === 'get_speech_cpp_environment') {
              if (window.__MOCK_SPEECH_CPP_ENV__) return window.__MOCK_SPEECH_CPP_ENV__;
              return {
                binary_installed: true,
                binary_path: 'C:\\Users\\mock\\AppData\\Local\\works.mowthow.desktop-mascot\\speech_runtime\\v0.17.0\\speech.exe',
                binary_version: 'speech.cpp 0.17.0',
                pinned_version: '0.17.0',
                vulkan_available: true,
                devices: [
                  { name: 'Vulkan0', description: 'Intel(R) UHD Graphics 630', kind: 'igpu', memory_total: 17179869184, memory_free: 17179869184 },
                  { name: 'Vulkan1', description: 'NVIDIA GeForce GTX 1650', kind: 'gpu', memory_total: 4294967296, memory_free: 4100000000 },
                ],
                recommended_device: 'Vulkan1',
                fetched_models: ['irodori-tts-v5-mf:q8_0'],
                voices: ['lucky'],
                voices_dir: 'C:\\Users\\mock\\AppData\\Local\\works.mowthow.desktop-mascot\\voices',
                legacy_voices: ['happy'],
                host_running: false,
                host_status: null,
                protocol_mismatch_error: null,
                vulkan_warning: null,
              };
            }
            if (cmd === 'setup_speech_cpp') {
              return {
                ok: true,
                binary_path: 'C:\\mock\\speech.exe',
                model: args?.model || 'irodori-tts-v5-mf:q8_0',
                devices: [],
                recommended_device: 'Vulkan1',
                message: 'speech.cpp のセットアップが完了しました',
              };
            }
            if (cmd === 'import_legacy_tts_voices') {
              return { imported: ['happy'], skipped: [], failed: [] };
            }
            if (cmd === 'reconfigure_speech_host') {
              return null;
            }
            if (cmd === 'setup_voice_design_model') {
              if (window.__MOCK_SPEECH_CPP_ENV__) {
                window.__MOCK_SPEECH_CPP_ENV__.voice_design_model_fetched = true;
                const fm = Array.isArray(window.__MOCK_SPEECH_CPP_ENV__.fetched_models)
                  ? window.__MOCK_SPEECH_CPP_ENV__.fetched_models
                  : [];
                if (!fm.includes('irodori-tts-v5:q8_0')) fm.push('irodori-tts-v5:q8_0');
                window.__MOCK_SPEECH_CPP_ENV__.fetched_models = fm;
              }
              return 'irodori-tts-v5:q8_0';
            }
            if (cmd === 'cancel_voice_design_model_setup') {
              return true;
            }
            if (cmd === 'remove_voice_design_model') {
              if (window.__MOCK_SPEECH_CPP_ENV__) {
                window.__MOCK_SPEECH_CPP_ENV__.voice_design_model_fetched = false;
                window.__MOCK_SPEECH_CPP_ENV__.fetched_models = (window.__MOCK_SPEECH_CPP_ENV__.fetched_models || []).filter(
                  (m) => m !== 'irodori-tts-v5:q8_0'
                );
              }
              return true;
            }
            if (cmd === 'finish_reference_voice_session') {
              return true;
            }
            if (cmd === 'generate_reference_voice_take') {
              window.__MOCK_VOICE_TAKE_CALLS__ = (window.__MOCK_VOICE_TAKE_CALLS__ || 0) + 1;
              if (window.__MOCK_VOICE_HOLD__) {
                return new Promise((resolve) => {
                  window.__MOCK_VOICE_RESOLVE__ = resolve;
                });
              }
              if ((window.__MOCK_VOICE_NULL_COUNT__ || 0) > 0) {
                window.__MOCK_VOICE_NULL_COUNT__ -= 1;
                return null;
              }
              if (window.__MOCK_VOICE_ERROR__) {
                throw new Error(window.__MOCK_VOICE_ERROR__);
              }
              const bytes = new Uint8Array(44 + 960);
              const dv = new DataView(bytes.buffer);
              'RIFF'.split('').forEach((c, i) => dv.setUint8(i, c.charCodeAt(0)));
              dv.setUint32(4, 36 + 960, true);
              'WAVEfmt '.split('').forEach((c, i) => dv.setUint8(8 + i, c.charCodeAt(0)));
              dv.setUint32(16, 16, true);
              dv.setUint16(20, 1, true);
              dv.setUint16(22, 1, true);
              dv.setUint32(24, 48000, true);
              dv.setUint32(28, 96000, true);
              dv.setUint16(32, 2, true);
              dv.setUint16(34, 16, true);
              'data'.split('').forEach((c, i) => dv.setUint8(36 + i, c.charCodeAt(0)));
              dv.setUint32(40, 960, true);
              let bin = '';
              bytes.forEach((b) => { bin += String.fromCharCode(b); });
              return {
                seed: args.seed,
                wav_data_url: `data:audio/wav;base64,${btoa(bin)}`,
                duration_sec: 8.5 + (args.seed % 7) / 10,
              };
            }
            if (cmd === 'cancel_reference_voice_take') {
              if (window.__MOCK_VOICE_RESOLVE__) {
                window.__MOCK_VOICE_RESOLVE__(null);
                window.__MOCK_VOICE_RESOLVE__ = null;
              }
              return [args?.requestId];
            }
            if (cmd === 'reference_voice_exists') {
              return !!window.__MOCK_VOICE_EXISTS__;
            }
            if (cmd === 'save_created_reference_voice') {
              if (window.__MOCK_SPEECH_CPP_ENV__) {
                const list = Array.isArray(window.__MOCK_SPEECH_CPP_ENV__.voice_entries)
                  ? window.__MOCK_SPEECH_CPP_ENV__.voice_entries
                  : [];
                if (!list.some((e) => e.name === args.name)) {
                  list.push({ name: args.name, scope: 'profile' });
                  window.__MOCK_SPEECH_CPP_ENV__.voice_entries = list;
                  window.__MOCK_SPEECH_CPP_ENV__.voices = list.map((e) => e.name);
                }
              }
              return { name: args.name, scope: 'profile' };
            }
            if (cmd === 'check_stt_bridge_health') {
              if (window.__MOCK_STT_HEALTH__) return window.__MOCK_STT_HEALTH__;
              return {
                state: 'ready',
                http_status: 200,
                model: 'small',
                device: 'cpu',
                compute_type: 'int8',
                message: '稼働中 (model: small, device: cpu)',
              };
            }
            if (cmd === 'transcribe_stt_audio') {
              if (window.__MOCK_STT_ERROR__) {
                throw new Error(window.__MOCK_STT_ERROR__);
              }
              return {
                text: window.__MOCK_STT_TEXT__ ?? '明日の予定を教えて',
                language: 'ja',
                duration_sec: 1.8,
              };
            }
            if (cmd === 'get_session_status') {
              return {
                exists: true,
                visible: false,
                url: 'https://muse.ai/chat/dedicated-room-123',
              };
            }
            if (cmd === 'get_avatar_video_pack') {
              let persistedStt = null;
              try {
                const raw = sessionStorage.getItem('__MOCK_PERSISTED_STT_SETTING__');
                if (raw) persistedStt = JSON.parse(raw);
              } catch (_) {}
              const resolvedStt = persistedStt || window.__MOCK_STT_SETTING__;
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
                  ...(resolvedStt ? { stt: resolvedStt } : {}),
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
              let persistedStt = null;
              try {
                const raw = sessionStorage.getItem('__MOCK_PERSISTED_STT_SETTING__');
                if (raw) persistedStt = JSON.parse(raw);
              } catch (_) {}
              const resolvedStt = persistedStt || window.__MOCK_STT_SETTING__;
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
                  ...(resolvedStt ? { stt: resolvedStt } : {}),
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
            if (cmd === 'save_plugin_configs') {
              if (args?.setting?.stt) {
                window.__MOCK_STT_SETTING__ = { ...args.setting.stt };
                try {
                  sessionStorage.setItem('__MOCK_PERSISTED_STT_SETTING__', JSON.stringify(window.__MOCK_STT_SETTING__));
                } catch (_) {}
              }
              return true;
            }
            if (cmd === 'get_avatar_dir_info') {
              return (
                window.__MOCK_AVATAR_DIR_INFO__ || {
                  provider_key: 'muse',
                  provider_display_name: 'Muse',
                  avatars_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars',
                  plugin_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars\\plugin',
                  lipsync_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars\\lipsync',
                  legacy_fallback_dir: null,
                  legacy_fallback_has_videos: false,
                }
              );
            }
            if (cmd === 'sync_mascot_bubble_direction') return true;
            if (cmd === 'get_stage_participation_status') return false;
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

  test('Issue #72, #88: 設定画面で外部 TTS ブリッジ導入導線・状態検出・設定保存・テスト再生が機能すること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__ORIG_TAURI_INVOKE_WRAP__ = true;
    });
    await page.setViewportSize({ width: 640, height: 820 });
    await page.goto('/settings.html');

    await expect(page.locator('#tab-timers')).toBeVisible();
    await expect(page.locator('#tts-bridge-card')).toBeVisible();
    // Issue #88: 設定画面オープン時に自動検出が走り、稼働中でもトグルは自動で ON にしない
    await expect(page.locator('#tts-bridge-status-pill')).toHaveText('稼働中');
    const ttsToggle = page.locator('#toggle-tts-enabled');
    const ttsToggleSwitch = page.locator('label.toggle-switch:has(#toggle-tts-enabled)');
    await expect(ttsToggle).not.toBeChecked();
    await expect(page.locator('#tts-bridge-guide-box')).toBeVisible();
    await expect(page.locator('#tts-bridge-guide-text')).toContainText('稼働中です');
    await expect(page.locator('#tts-install-guide')).toBeHidden();

    // 詳細設定を開いて URL・タイムアウト・接続テストを確認
    await page.locator('#tts-advanced-details > summary').click();
    const ttsUrlInput = page.locator('#input-tts-endpoint-url');
    const ttsTimeoutInput = page.locator('#input-tts-timeout');
    const ttsVolumeInput = page.locator('#input-tts-volume');

    await expect(ttsUrlInput).toHaveValue('http://127.0.0.1:8080/tts');
    await expect(ttsTimeoutInput).toHaveValue('30');
    await expect(ttsVolumeInput).toHaveValue('80');

    // 未検出時の案内＋折りたたみ STEP 1〜4 ＆ ダウンロードページ起動
    await page.evaluate(() => {
      window.__MOCK_TTS_HEALTH__ = {
        state: 'offline',
        http_status: 0,
        message: '未検出（LocalTTSBridge が応答していません）',
      };
    });
    await page.locator('#btn-test-tts-health').click();
    await expect(page.locator('#tts-bridge-status-pill')).toHaveText('未検出');
    await expect(page.locator('#tts-install-guide')).toBeVisible();
    await page.locator('#tts-install-details > summary').click();
    await expect(page.locator('#tts-install-guide')).toContainText('LocalTTSBridge-Setup.exe');
    await expect(page.locator('#tts-install-guide')).toContainText('VOICEVOX');
    await page.locator('#btn-open-tts-download').click();
    const openTtsDownloadCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find((c) => c.cmd === 'open_tts_bridge_download_page');
    });
    expect(openTtsDownloadCall).toBeTruthy();

    // エンジン未準備（backend_ready: false）表示
    await page.evaluate(() => {
      window.__MOCK_TTS_HEALTH__ = {
        state: 'engine_not_ready',
        http_status: 200,
        backend: 'voicevox',
        backend_ready: false,
        backend_error: 'VOICEVOX not running',
        message: 'エンジン未準備（VOICEVOX not running）。LocalTTSBridge のトレイメニューから導入ウィザード／エンジン設定を確認してください',
      };
    });
    await page.locator('#btn-redetect-tts-bridge').click();
    await expect(page.locator('#tts-bridge-status-pill')).toHaveText('エンジン未準備');
    await expect(page.locator('#tts-bridge-guide-box')).toBeVisible();
    await expect(page.locator('#tts-install-guide')).toBeHidden();

    // 稼働中へ復帰
    await page.evaluate(() => {
      window.__MOCK_TTS_HEALTH__ = null;
    });
    await page.locator('#btn-redetect-tts-bridge').click();
    await expect(page.locator('#tts-bridge-status-pill')).toHaveText('稼働中');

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
      emotion_expression_intensity: 100,
      emotion_marks_enabled: true,
      timeout_sec: 20,
      voice: '',
      caption: '',
      speaker: null,
      coordination_enabled: true,
    });
    expect(savePluginCall.args.setting.monologue_cooldown_enabled).toBe(true);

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

    // 口3種 + 目2種の基本5種が先頭にすべて揃っていること（Issue #129 で感情パーツ群を追加拡張）
    const optionValues = await page.locator('#lipsync-part-target option').evaluateAll(
      (els) => els.map((e) => e.value)
    );
    expect(optionValues.slice(0, 5)).toEqual([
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

  test('Issue #99: STEP 2 の専用プロンプトコピーで全 5 パーツ分の Nanobanana 3 対応プロンプトがクリップボードへ出力されること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__COPIED_PROMPTS__ = [];
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: {
          writeText: async (text) => {
            window.__COPIED_PROMPTS__.push(text);
          },
        },
      });
    });

    await page.setViewportSize({ width: 640, height: 820 });
    await page.goto('/settings.html');
    await page.locator('.tab-btn[data-tab="tab-folders"]').click();
    await expect(page.locator('#lipsync-part-cutout-card')).toContainText('Nanobanana 3');

    const expectations = [
      ['mouth_small.png', '小さく開けた形（い）', '口元以外は一切変更しないでください'],
      ['mouth_mid.png', '中くらいに開けた形（え・お）', '口元以外は一切変更しないでください'],
      ['mouth_open.png', '大きく開けた形（あ）', '口元以外は一切変更しないでください'],
      ['eye_half.png', '自然な半開き（まばたきの途中）', '目元以外は一切変更しないでください'],
      ['eye_close.png', '自然なまばたきの閉じ目', '目元以外は一切変更しないでください'],
    ];

    for (const [target, partCue, regionCue] of expectations) {
      await page.locator('#lipsync-part-target').selectOption(target);
      await page.locator('#btn-copy-part-prompt').click();
      await expect(page.locator('#status-message')).toContainText(target);
      const copied = await page.evaluate(() => window.__COPIED_PROMPTS__[window.__COPIED_PROMPTS__.length - 1]);
      expect(copied).toContain(partCue);
      expect(copied).toContain(regionCue);
      expect(copied).toContain('ピクセル単位で元画像と完全一致させてください');
      expect(copied).toContain('編集後の画像を1枚だけ出力してください');
    }

    const totalCopied = await page.evaluate(() => window.__COPIED_PROMPTS__.length);
    expect(totalCopied).toBe(5);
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
    expect(updateCall.args).toEqual({
      enabled: true,
      port: 19876,
      stageBridgeEnabled: false,
    });

    // トークン再生成とスニペットコピー
    await page.locator('#btn-regenerate-mcp-token').click();
    await expect(page.locator('#input-mcp-token')).toHaveValue('regenerated_mcp_token_xyz789');
    await expect(page.locator('#mcp-config-snippet')).toHaveValue(/Bearer regenerated_mcp_token_xyz789/);

    await page.locator('#btn-copy-mcp-snippet').click();
    await expect(page.locator('#status-message')).toContainText('mcp_config.json');
  });

  test('Issue #84: クイック入力バーで STT OFF 時はマイク非表示、ON 時はトグル録音→入力欄反映→送信および未接続フォールバックが機能すること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__MOCK_STT_RECORDER__ = {};
    });
    await page.goto('/index.html');
    await expect(page.locator('body')).toHaveClass(/mode-mascot/);

    // 既定 OFF 時はマイクボタン非表示
    await page.locator('#avatar-container').click({ button: 'right' });
    await expect(page.locator('#mascot-input-bar')).toBeVisible();
    await expect(page.locator('#btn-mascot-input-mic')).toBeHidden();
    await page.locator('#btn-mascot-input-close').click();

    // 設定更新で STT を ON にする
    await page.evaluate(async () => {
      window.__MOCK_STT_SETTING__ = {
        enabled: true,
        endpoint_url: 'http://127.0.0.1:8081',
        timeout_sec: 30,
        auto_send: false,
      };
      await window.__TAURI_LISTENERS__['settings-updated']();
    });

    await page.locator('#avatar-container').click({ button: 'right' });
    await expect(page.locator('#btn-mascot-input-mic')).toBeVisible();

    // 1. トグル録音 → 停止 → 入力欄へ反映 → 確認して送信
    await page.locator('#btn-mascot-input-mic').click();
    await expect(page.locator('#btn-mascot-input-mic')).toHaveClass(/is-recording/);
    await expect(page.locator('#mascot-stt-status')).toContainText('録音中');

    await page.locator('#btn-mascot-input-mic').click();
    await expect(page.locator('#mascot-input-field')).toHaveValue('明日の予定を教えて');
    await expect(page.locator('#mascot-stt-status')).toContainText('認識完了');

    await page.locator('#btn-mascot-input-send').click();
    const sentCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'send_chat_message' && c.args?.text === '明日の予定を教えて'
      );
    });
    expect(sentCall).toBeTruthy();

    // 2. ブリッジ未接続エラー時は安全にエラー表示し、通常の手入力送信を阻害しない
    await page.waitForTimeout(900);
    await page.evaluate(() => {
      window.__MOCK_STT_ERROR__ = 'STTBridge に接続できませんでした';
    });
    await page.locator('#avatar-container').click({ button: 'right' });
    await page.locator('#btn-mascot-input-mic').click();
    await page.locator('#btn-mascot-input-mic').click();
    await expect(page.locator('#mascot-stt-status')).toContainText('接続できませんでした');

    await page.locator('#mascot-input-field').fill('通常入力フォールバック');
    await page.locator('#btn-mascot-input-send').click();
    const fallbackCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'send_chat_message' && c.args?.text === '通常入力フォールバック'
      );
    });
    expect(fallbackCall).toBeTruthy();
  });

  test('Issue #84, #88: 設定画面で STT 音声入力設定の保存・導入導線・接続テスト・認識テストが機能すること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__MOCK_STT_RECORDER__ = {};
    });
    await page.setViewportSize({ width: 640, height: 820 });
    await page.goto('/settings.html');

    await expect(page.locator('#stt-bridge-card')).toBeVisible();
    // Issue #88: 設定画面オープン時に自動検出が走り、稼働中でもトグルは自動で ON にしない
    await expect(page.locator('#stt-bridge-status-pill')).toHaveText('稼働中');
    await expect(page.locator('#toggle-stt-enabled')).not.toBeChecked();
    await expect(page.locator('#stt-bridge-guide-box')).toBeVisible();
    await expect(page.locator('#stt-bridge-guide-text')).toContainText('稼働中です');
    await expect(page.locator('#stt-install-guide')).toBeHidden();
    await expect(page.locator('#toggle-stt-auto-send')).not.toBeChecked();
    await expect(page.locator('#toggle-stt-silence-auto-stop')).not.toBeChecked();
    await expect(page.locator('#select-stt-recording-mode')).toHaveValue('toggle');
    await expect(page.locator('#input-stt-ptt-key')).toHaveValue('右 Ctrl (ControlRight)');

    // 詳細設定を開いて接続先 URL・タイムアウト・接続テストを確認
    await page.locator('#stt-advanced-details > summary').click();
    await expect(page.locator('#input-stt-endpoint-url')).toHaveValue('http://127.0.0.1:8081');
    await expect(page.locator('#input-stt-timeout')).toHaveValue('30');

    // 接続テスト（未検出時の案内表示 → 折りたたみ展開で STEP 1〜4 ＆ ダウンロードボタン → 稼働中への切替）
    await page.evaluate(() => {
      window.__MOCK_STT_HEALTH__ = {
        state: 'offline',
        http_status: 0,
        message: '未検出（LocalSTTBridge が応答していません）',
      };
    });
    await page.locator('#btn-test-stt-health').click();
    await expect(page.locator('#stt-bridge-status-pill')).toHaveText('未検出');
    await expect(page.locator('#stt-install-guide')).toBeVisible();
    await expect(page.locator('#stt-install-guide')).toContainText('スタートメニューから起動');
    await page.locator('#stt-install-details > summary').click();
    await expect(page.locator('#stt-install-guide')).toContainText('LocalSTTBridge-Setup.exe');
    await expect(page.locator('#stt-install-guide')).toContainText('SmartScreen');

    // ダウンロードボタン押下時のみ外部ブラウザ起動コマンドが呼ばれること
    await page.locator('#btn-open-stt-download').click();
    const openDownloadCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find((c) => c.cmd === 'open_stt_bridge_download_page');
    });
    expect(openDownloadCall).toBeTruthy();

    await page.evaluate(() => {
      window.__MOCK_STT_HEALTH__ = null;
    });
    await page.locator('#btn-redetect-stt-bridge').click();
    await expect(page.locator('#stt-bridge-status-pill')).toHaveText('稼働中');
    await expect(page.locator('#stt-install-guide')).toBeHidden();

    // 認識テスト（トグル録音 → 結果表示）
    await page.locator('#btn-test-stt-recognize').click();
    await expect(page.locator('#stt-test-result')).toContainText('録音中');
    await page.locator('#btn-test-stt-recognize').click();
    await expect(page.locator('#stt-test-result')).toContainText('明日の予定を教えて');

    // 設定変更して保存（PTT + キー変更 F8 + 無音自動停止 ON）
    await page.locator('label.toggle-switch:has(#toggle-stt-enabled)').click();
    await page.locator('label.toggle-switch:has(#toggle-stt-auto-send)').click();
    await page.locator('label.toggle-switch:has(#toggle-stt-silence-auto-stop)').click();
    await page.locator('#select-stt-recording-mode').selectOption('ptt');
    await page.locator('#btn-capture-stt-ptt-key').click();
    await page.keyboard.press('F8');
    await expect(page.locator('#input-stt-ptt-key')).toHaveValue('F8');
    await page.locator('#input-stt-endpoint-url').fill('http://127.0.0.1:18081');
    await page.locator('#input-stt-timeout').fill('45');
    await page.locator('#btn-save').click();

    const saveSttCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find((c) => c.cmd === 'save_plugin_configs');
    });
    expect(saveSttCall).toBeTruthy();
    expect(saveSttCall.args.setting.stt).toEqual({
      enabled: true,
      endpoint_url: 'http://127.0.0.1:18081',
      timeout_sec: 45,
      auto_send: true,
      recording_mode: 'ptt',
      silence_auto_stop: true,
      ptt_key: 'F8',
    });
  });

  test('Issue #84: クイック入力バーで PTT 録音（マウス＆キーボードショートカット併用）および無音検知自動停止（発話後停止／フォールバック）が機能すること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__MOCK_STT_RECORDER__ = {};
      window.__MOCK_STT_SETTING__ = {
        enabled: true,
        endpoint_url: 'http://127.0.0.1:8081',
        timeout_sec: 30,
        auto_send: false,
        recording_mode: 'ptt',
        silence_auto_stop: false,
        ptt_key: 'ControlRight',
      };
    });
    await page.goto('/index.html');
    await expect(page.locator('body')).toHaveClass(/mode-mascot/);

    await page.locator('#avatar-container').click({ button: 'right' });
    const micBtn = page.locator('#btn-mascot-input-mic');
    await expect(micBtn).toBeVisible();

    // 1. マウス PTT: pointerdown で開始 -> pointerup で停止・入力欄反映
    await micBtn.dispatchEvent('pointerdown', { button: 0, pointerType: 'mouse' });
    await expect(micBtn).toHaveClass(/is-recording/);
    await expect(page.locator('#mascot-stt-status')).toContainText('離すと停止');

    await page.evaluate(() => {
      window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
    });
    await expect(page.locator('#mascot-input-field')).toHaveValue('明日の予定を教えて');

    // 1b. キーボード PTT（併用可）: ControlRight 長押し -> 離しで入力欄反映
    await page.locator('#mascot-input-field').fill('');
    await page.evaluate(() => {
      window.__MOCK_STT_TEXT__ = '右CtrlキーPTT';
      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'ControlRight', bubbles: true }));
    });
    await expect(micBtn).toHaveClass(/is-recording/);
    await page.evaluate(() => {
      window.dispatchEvent(new KeyboardEvent('keyup', { code: 'ControlRight', bubbles: true }));
    });
    await expect(page.locator('#mascot-input-field')).toHaveValue('右CtrlキーPTT');

    // 2. 無音検知自動停止 ON（トグルモード + auto_send ON）
    await page.evaluate(async () => {
      window.__MOCK_STT_TEXT__ = '自動停止で送信';
      window.__MOCK_STT_SETTING__ = {
        enabled: true,
        endpoint_url: 'http://127.0.0.1:8081',
        timeout_sec: 30,
        auto_send: true,
        recording_mode: 'toggle',
        silence_auto_stop: true,
      };
      await window.__TAURI_LISTENERS__['settings-updated']();
    });
    await page.locator('#mascot-input-field').fill('');
    await micBtn.click();
    await expect(micBtn).toHaveClass(/is-recording/);

    await page.evaluate(() => {
      window.__LAST_STT_RECORDER_HOOK__.triggerAutoStop();
    });
    await expect(page.locator('#mascot-input-bar')).toBeHidden();
    const autoSentCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'send_chat_message' && c.args?.text === '自動停止で送信'
      );
    });
    expect(autoSentCall).toBeTruthy();

    // 3. 無音検知自動停止時に未接続エラーが起きても通常入力フォールバックが可能であること
    await page.waitForTimeout(900);
    await page.evaluate(() => {
      window.__MOCK_STT_ERROR__ = 'STTBridge に接続できませんでした';
    });
    await page.locator('#avatar-container').click({ button: 'right' });
    await micBtn.click();
    await page.evaluate(() => {
      window.__LAST_STT_RECORDER_HOOK__.triggerAutoStop();
    });
    await expect(page.locator('#mascot-stt-status')).toContainText('接続できませんでした');
    await page.locator('#mascot-input-field').fill('無音エラー後の通常送信');
    await page.locator('#btn-mascot-input-send').click();
    const fallbackCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'send_chat_message' && c.args?.text === '無音エラー後の通常送信'
      );
    });
    expect(fallbackCall).toBeTruthy();
  });

  test('吹き出し表示中のキー入力でクイック入力バーが開き最初の文字が入ること（Escape・非表示・修飾キー除外・PTT維持）', async ({ page }) => {
    await page.addInitScript(() => {
      window.__MOCK_STT_SETTING__ = {
        enabled: true,
        endpoint_url: 'http://127.0.0.1:8081',
        timeout_sec: 30,
        auto_send: false,
        recording_mode: 'ptt',
        silence_auto_stop: false,
        ptt_key: 'ControlRight',
      };
      window.__MOCK_STT_TEXT__ = 'E2E吹き出しPTT';
      window.__MOCK_STT_RECORDER__ = {};
    });

    await page.goto('/index.html');

    const bubble = page.locator('#mascot-bubble');
    const inputBar = page.locator('#mascot-input-bar');
    const inputField = page.locator('#mascot-input-field');
    const micBtn = page.locator('#btn-mascot-input-mic');

    // 1) 吹き出しを表示する
    await page.evaluate(async () => {
      await loadChatMessages();
      window.__MOCK_MESSAGES__ = [
        { role: 'assistant', text: 'E2E テスト用の吹き出し返信です' },
      ];
      await loadChatMessages();
    });
    await expect(bubble).toBeVisible();

    // 2) Escape で吹き出しが閉じ、入力バーは開かないこと
    await page.keyboard.press('Escape');
    await expect(bubble).toBeHidden();
    await expect(inputBar).toBeHidden();

    // 3) 吹き出し非表示中はキーを押しても入力バーが開かないこと
    await page.keyboard.press('x');
    await expect(inputBar).toBeHidden();

    // 4) 再度吹き出しを表示 → 単独修飾キー・Ctrl+c では開かないこと
    await page.evaluate(async () => {
      window.__MOCK_MESSAGES__ = [
        { role: 'assistant', text: 'E2E テスト用の吹き出し返信2です' },
      ];
      await loadChatMessages();
    });
    await expect(bubble).toBeVisible();

    await page.keyboard.press('Shift');
    await page.keyboard.press('Control+c');
    await expect(bubble).toBeVisible();
    await expect(inputBar).toBeHidden();

    // 5) 文字キー 'h' を押すと入力バーが開き 'h' が入り、続けて 'ello' を入力して送信できること
    await page.keyboard.press('h');
    await expect(bubble).toBeHidden();
    await expect(inputBar).toBeVisible();
    await expect(inputField).toHaveValue('h');

    await page.keyboard.type('ello');
    await expect(inputField).toHaveValue('hello');
    await page.keyboard.press('Enter');
    await expect(inputBar).toBeHidden();

    const sentCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'send_chat_message' && c.args?.text === 'hello'
      );
    });
    expect(sentCall).toBeTruthy();

    // 6) 吹き出し表示中に PTT キー (ControlRight) を押すと入力バーが開き録音開始・離すと認識されること
    await page.evaluate(async () => {
      window.__MOCK_MESSAGES__ = [
        { role: 'assistant', text: 'E2E テスト用の吹き出し返信3です' },
      ];
      await loadChatMessages();
    });
    await expect(bubble).toBeVisible();

    await page.keyboard.down('ControlRight');
    await expect(bubble).toBeHidden();
    await expect(inputBar).toBeVisible();
    await expect(micBtn).toHaveClass(/is-recording/);

    await page.keyboard.up('ControlRight');
    await expect(micBtn).not.toHaveClass(/is-recording/);
    await expect(inputField).toHaveValue('E2E吹き出しPTT');
  });

  test('Issue #84: マイクボタンの長押し／右クリックで録音方式が切り替わり、設定画面側と一致すること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__MOCK_STT_RECORDER__ = {};
      window.__MOCK_STT_SETTING__ = {
        enabled: true,
        endpoint_url: 'http://127.0.0.1:8081',
        timeout_sec: 30,
        auto_send: false,
        recording_mode: 'toggle',
        silence_auto_stop: false,
        ptt_key: 'ControlRight',
      };
    });

    await page.goto('/index.html');
    await page.locator('#avatar-container').click({ button: 'right' });

    const micBtn = page.locator('#btn-mascot-input-mic');
    const micBadge = page.locator('#mascot-mic-mode-badge');
    const sttStatus = page.locator('#mascot-stt-status');

    await expect(micBtn).toBeVisible();
    await expect(micBadge).toHaveText('トグル');
    await expect(micBtn).not.toHaveClass(/is-mode-ptt/);

    // 1. トグル状態でマイクボタンを 650ms 長押し → PTT へ切り替わり誤録音しないこと
    const box = await micBtn.boundingBox();
    expect(box).not.toBeNull();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.waitForTimeout(680);
    await page.mouse.up();

    await expect(micBadge).toHaveText('PTT');
    await expect(micBtn).toHaveClass(/is-mode-ptt/);
    await expect(micBtn).not.toHaveClass(/is-recording/);
    await expect(sttStatus).toContainText('PTT');

    const saveToPttCall = await page.evaluate(() => {
      return window.__TAURI_INVOKED__.find(
        (c) => c.cmd === 'save_plugin_configs' && c.args?.setting?.stt?.recording_mode === 'ptt'
      );
    });
    expect(saveToPttCall).toBeTruthy();

    // 2. 設定画面 (/settings.html) を開いたとき、録音方式が PTT と一致すること
    await page.goto('/settings.html');
    await expect(page.locator('#select-stt-recording-mode')).toHaveValue('ptt');

    // settings-updated イベントでさらにトグルへ外部変更されても即座に追従すること
    await page.evaluate(async () => {
      sessionStorage.setItem(
        '__MOCK_PERSISTED_STT_SETTING__',
        JSON.stringify({ ...window.__MOCK_STT_SETTING__, recording_mode: 'toggle' })
      );
      if (typeof window.__TAURI_LISTENERS__?.['settings-updated'] === 'function') {
        await window.__TAURI_LISTENERS__['settings-updated']();
      }
    });
    await expect(page.locator('#select-stt-recording-mode')).toHaveValue('toggle');

    // sessionStorage を PTT に戻してメイン画面へ戻り、右クリックでトグルへ戻せることを検証
    await page.evaluate(() => {
      sessionStorage.setItem(
        '__MOCK_PERSISTED_STT_SETTING__',
        JSON.stringify({ ...window.__MOCK_STT_SETTING__, recording_mode: 'ptt' })
      );
    });
    await page.goto('/index.html');
    await page.locator('#avatar-container').click({ button: 'right' });
    await expect(micBadge).toHaveText('PTT');

    // 3. PTT 状態で右クリック → トグルへ戻り設定保存されること
    await micBtn.click({ button: 'right' });
    await expect(micBadge).toHaveText('トグル');
    await expect(micBtn).not.toHaveClass(/is-mode-ptt/);
    await expect(sttStatus).toContainText('トグル');

    // 4. 設定画面でもトグルと一致すること
    await page.goto('/settings.html');
    await expect(page.locator('#select-stt-recording-mode')).toHaveValue('toggle');
  });

  test('Stage 3 (Issue #97): Gemini capability 時の設定画面出し分け（手動アバター名・専用 Gem URL・MCP 18766・ライブつぶやき非表示）と保存が機能すること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__TAURI_INVOKED__ = [];
      window.__TAURI__ = {
        core: {
          invoke: async (cmd, args) => {
            window.__TAURI_INVOKED__.push({ cmd, args });
            if (cmd === 'get_provider_info') {
              return {
                id: 'gemini',
                key: 'gemini',
                display_name: 'Gemini',
                settings_window_title: 'Desktop Mascot for Gemini - 設定',
                default_avatar_name: 'Gemini',
                default_session_url: 'https://gemini.google.com/app',
                default_hotkey: 'Ctrl+Shift+G',
                default_mcp_port: 18766,
                mcp_server_name: 'desktop-mascot-for-gemini',
                mcp_tool_prefix: 'gemini',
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
            if (cmd === 'get_plugin_configs') {
              return {
                setting: {
                  idle_threshold_sec: 180,
                  action_interval_sec: 180,
                  tts: { enabled: true, endpoint_url: 'http://127.0.0.1:8080/tts', volume: 80, timeout_sec: 30, voice: 'none', caption: '', speaker: 3, coordination_enabled: true },
                },
                quotes: { touch_reactions: ['はーい'], default_idle_quotes: ['待機中'], videos: {} },
              };
            }
            if (cmd === 'get_gadget_config') {
              return { mascot_scale: 'standard', update_notify_enabled: true, avatar_name: 'Gemini', default_session_url: '' };
            }
            if (cmd === 'get_mcp_status' || cmd === 'update_mcp_config') {
              return { enabled: true, running: true, port: args?.port || 18766, endpoint_url: `http://127.0.0.1:${args?.port || 18766}/mcp`, auth_token: 'tok-gem', last_error: null };
            }
            if (cmd === 'get_challenge_status') return { blocked: false, kind: 'none', reason: '' };
            if (cmd === 'check_tts_bridge_health') return { online: true, engine: 'irodori', ready: true, detail: 'OK' };
            if (cmd === 'check_stt_bridge_health') return { online: false, detail: 'offline' };
            if (cmd === 'get_lipsync_status' || cmd === 'get_lipsync_pack') return { ready_mode: 'incomplete' };
            if (cmd === 'get_avatar_video_pack') return { idle: '', plugins: [] };
            return true;
          },
        },
        event: { listen: async () => () => {} },
      };
    });

    await page.goto('/settings.html');
    await expect(page.locator('#settings-header-title')).toHaveText('Desktop Mascot for Gemini 設定');
    // Muse 読取専用アバターカードは非表示、Gemini 手動入力カード＆専用 Gem URL カードが表示
    await expect(page.locator('#input-avatar-name')).toBeHidden();
    await expect(page.locator('#input-avatar-name-manual')).toBeVisible();
    await expect(page.locator('#input-default-session-url')).toBeVisible();
    // MCP スニペットが gemini-mascot / 18766 であること
    await expect(page.locator('#mcp-config-snippet')).toHaveValue(/"gemini-mascot"/);
    await expect(page.locator('#mcp-config-snippet')).toHaveValue(/18766/);
    // Issue #102: 設定画面の TTS ヒント・MCP 説明文が Gemini 向けに動的化されていること
    await expect(page.locator('#tts-reading-hint')).toContainText('Gemini返信');
    await expect(page.locator('#tts-reading-hint')).not.toContainText('Muse返信');
    await expect(page.locator('#mcp-card-desc')).toContainText('ログイン済み Gemini チャット');
    await expect(page.locator('#mcp-card-desc')).not.toContainText('Muse チャット');
    // タブ2 のライブつぶやきカードが非表示であること
    await page.locator('.tab-btn[data-tab="tab-quotes"]').click();
    await expect(page.locator('#live-quotes-enabled')).toBeHidden();

    // タブ1へ戻って手動アバター名と専用 Gem URL を保存
    await page.locator('.tab-btn[data-tab="tab-timers"]').click();
    await page.locator('#input-avatar-name-manual').fill('ジェミニ秘書');
    await page.locator('#input-default-session-url').fill('https://gemini.google.com/gem/my-gem-1');
    await page.locator('#btn-save').click();

    const invoked = await page.evaluate(() => window.__TAURI_INVOKED__);
    expect(invoked.find((c) => c.cmd === 'set_avatar_name' && c.args?.name === 'ジェミニ秘書')).toBeTruthy();
    expect(invoked.find((c) => c.cmd === 'set_default_session_url' && c.args?.url === 'https://gemini.google.com/gem/my-gem-1')).toBeTruthy();
    const savePlugin = invoked.find((c) => c.cmd === 'save_plugin_configs');
    expect(savePlugin.args.setting.tts.voice).toBe('none');
    expect(savePlugin.args.setting.tts.caption).toBe('');
    expect(savePlugin.args.setting.tts.speaker).toBe(3);
  });

  test('Issue #98, #102: Gemini マスコット画面で平常時灰色枠・生成中黄枠・未ログイン赤枠と Gemini 向けおまかせショートカット／プレースホルダーが表示されること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__GEMINI_E2E_STATE__ = { state: 'idle', statusText: '待機中', session_state: 'ready', model_name: 'Pro' };
      window.__TAURI_LISTENERS__ = {};
      window.__TAURI__ = {
        core: {
          invoke: async (cmd) => {
            if (cmd === 'get_provider_info') {
              return {
                id: 'gemini',
                key: 'gemini',
                display_name: 'Gemini',
                window_title: 'Desktop Mascot for Gemini',
                default_avatar_name: 'ハッピー',
                default_hotkey: 'Ctrl+Shift+G',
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
            if (cmd === 'get_gadget_config') {
              return { size_mode: 'mascot', mascot_scale: 'standard', avatar_name: 'ハッピー', message_limit: 5 };
            }
            if (cmd === 'get_challenge_status') {
              return { blocked: false, origin: '', kind: 'none', reason: '' };
            }
            if (cmd === 'get_avatar_state') {
              return window.__GEMINI_E2E_STATE__;
            }
            if (cmd === 'get_usage_limit') {
              return { plan_name: 'Pro', model_name: 'Pro', session_state: window.__GEMINI_E2E_STATE__.session_state, used_percent: null, remaining_percent: null, reset_text: '' };
            }
            if (cmd === 'get_plugin_configs') {
              return { setting: { sound_enabled: false, stt: { enabled: false } }, quotes: { touch_reactions: ['はーい'] } };
            }
            if (cmd === 'get_avatar_video_pack') return { idle: '', plugins: [], setting: {}, quotes: {} };
            if (cmd === 'get_lipsync_pack') return { ready_mode: 'incomplete' };
            if (cmd === 'get_chat_messages') return [{ role: 'assistant', text: 'こんにちは！' }];
            if (cmd === 'check_bridge_health') return { r1_avatar: { ok: false }, r2_messages: { ok: true }, r3_input: { ok: true }, r5_limit: { ok: true } };
            return {};
          },
        },
        event: {
          listen: async (name, cb) => {
            window.__TAURI_LISTENERS__[name] = cb;
            return () => {};
          },
        },
      };
    });

    await page.goto('/index.html');
    await expect(page.locator('body')).toHaveClass(/mode-mascot/);

    // 1. Issue #98: 平常時は灰色枠 (limit-neutral) かつ緑枠 (limit-safe) ではないこと
    const avatar = page.locator('#avatar-container');
    await expect(avatar).toHaveClass(/limit-neutral/);
    await expect(avatar).not.toHaveClass(/limit-safe/);
    await expect(page.locator('#avatar-limit-badge')).toHaveText('Pro');
    await expect(page.locator('#avatar-limit-badge')).toHaveClass(/limit-neutral/);

    // 2. Issue #102: クイック入力バーを展開し、Gemini 向けショートカット4件・注記・プレースホルダーを確認
    await avatar.click({ button: 'right' });
    await expect(page.locator('#mascot-input-bar')).toBeVisible();
    await expect(page.locator('#mascot-input-field')).toHaveAttribute('placeholder', /Gemini に質問/);
    await expect(page.locator('#mascot-shortcut-note')).toContainText('手動送信');
    await expect(page.locator('#mascot-shortcut-note')).not.toContainText('1ターン消費');

    const chips = page.locator('#mascot-shortcut-chips .mascot-shortcut-chip');
    await expect(chips).toHaveCount(4);
    await expect(chips.nth(0)).toHaveText('ここまでの前提を整理して');
    await expect(chips.nth(2)).toHaveText('便利な使い方を教えて');
    await expect(chips.nth(3)).toHaveText('この会話をまとめて');

    await chips.nth(2).click();
    await expect(page.locator('#mascot-input-field')).toHaveValue(/Gemini の便利な使い方/);
    await expect(page.locator('#mascot-input-field')).not.toHaveValue(/Muse/);
  });

  test('Issue #94: マスコット状態の吹き出しヘッダーと入力バー上部にチャット名が表示され、長文名でもレイアウト崩れ・アバター位置ブレなく省略表示されること', async ({ page }) => {
    const longChatTitle =
      '撮影用 デモ の サイドチャット（非常に長いスレッドタイトルが設定された場合の省略表示レイアウト検証テストケース）';
    const nextChatTitle = 'デザインレビュー用 サイドチャット';

    await page.addInitScript((initialTitle) => {
      window.__MOCK_AVATAR_STATE__ = {
        state: 'idle',
        statusText: 'リンク済み',
        chat_title: initialTitle,
      };
    }, longChatTitle);

    await page.goto('/index.html');
    await expect(page.locator('body')).toHaveClass(/mode-mascot/);

    const avatarBoxBefore = await page.locator('#avatar-container').boundingBox();
    expect(avatarBoxBefore).not.toBeNull();

    // 1. 新着メッセージ配信 -> 吹き出しヘッダーに長いチャット名が省略表示され、ヘッダー崩れ・アバターブレがないこと
    await page.evaluate(async () => {
      await syncAvatarStateWithMuse();
      await loadChatMessages();
      window.__MOCK_MESSAGES__ = [
        { role: 'assistant', text: 'こんにちは！何かお手伝いしましょうか？' },
        { role: 'assistant', text: '長いチャット名の吹き出しテストです。' },
      ];
      await loadChatMessages();
    });

    const bubble = page.locator('#mascot-bubble');
    const bubbleChatName = page.locator('#mascot-bubble-chat-name');
    await expect(bubble).toBeVisible();
    await expect(bubbleChatName).toBeVisible();
    await expect(bubbleChatName).toHaveText(longChatTitle);
    await expect(bubbleChatName).toHaveAttribute('title', longChatTitle);
    await expect(bubble.locator('.mascot-bubble-title')).toHaveText('Muse');

    const bubbleMetrics = await page.evaluate(() => {
      const bRect = document.getElementById('mascot-bubble').getBoundingClientRect();
      const cEl = document.getElementById('mascot-bubble-chat-name');
      const cRect = cEl.getBoundingClientRect();
      const closeRect = document.getElementById('btn-bubble-close').getBoundingClientRect();
      const style = window.getComputedStyle(cEl);
      return {
        scrollWidth: cEl.scrollWidth,
        clientWidth: cEl.clientWidth,
        height: cRect.height,
        rightOverflow: cRect.right - bRect.right,
        closeRightOverflow: closeRect.right - bRect.right,
        textOverflow: style.textOverflow,
        whiteSpace: style.whiteSpace,
      };
    });
    expect(bubbleMetrics.textOverflow).toBe('ellipsis');
    expect(bubbleMetrics.whiteSpace).toBe('nowrap');
    expect(bubbleMetrics.scrollWidth).toBeGreaterThan(bubbleMetrics.clientWidth);
    expect(bubbleMetrics.height).toBeLessThanOrEqual(24);
    expect(bubbleMetrics.rightOverflow).toBeLessThanOrEqual(1);
    expect(bubbleMetrics.closeRightOverflow).toBeLessThanOrEqual(1);

    const avatarBoxWithBubble = await page.locator('#avatar-container').boundingBox();
    expect(Math.round(avatarBoxWithBubble.x)).toBe(Math.round(avatarBoxBefore.x));
    expect(Math.round(avatarBoxWithBubble.y)).toBe(Math.round(avatarBoxBefore.y));

    // 2. 吹き出し表示中にチャットが切り替わっても、開いている吹き出しのスナップショットは変わらないこと
    await page.evaluate(async (switchedTitle) => {
      window.__MOCK_AVATAR_STATE__ = {
        state: 'idle',
        statusText: 'リンク済み',
        chat_title: switchedTitle,
      };
      await syncAvatarStateWithMuse();
    }, nextChatTitle);
    await expect(bubbleChatName).toHaveText(longChatTitle);

    // 3. クイック入力バーを展開すると切り替え後のチャット名が表示され、さらに切り替えるとライブ追随すること
    await page.locator('#avatar-container').click({ button: 'right' });
    const inputBar = page.locator('#mascot-input-bar');
    const inputChatHeader = page.locator('#mascot-input-chat-header');
    const inputChatName = page.locator('#mascot-input-chat-name');
    await expect(inputBar).toBeVisible();
    await expect(inputChatHeader).toBeVisible();
    await expect(inputChatName).toHaveText(nextChatTitle);

    // scale-small でも長文タイトルが入力バーからはみ出さず1行省略されること
    await page.evaluate(async (title) => {
      window.__TAURI_LISTENERS__['mascot-scale-changed']({ payload: 'small' });
      window.__MOCK_AVATAR_STATE__ = {
        state: 'idle',
        statusText: 'リンク済み',
        chat_title: title,
      };
      await syncAvatarStateWithMuse();
    }, longChatTitle);

    await expect(inputChatName).toHaveText(longChatTitle);
    const inputMetrics = await page.evaluate(() => {
      const barRect = document.getElementById('mascot-input-bar').getBoundingClientRect();
      const labelEl = document.getElementById('mascot-input-chat-name');
      const labelRect = labelEl.getBoundingClientRect();
      return {
        scrollWidth: labelEl.scrollWidth,
        clientWidth: labelEl.clientWidth,
        height: labelRect.height,
        rightOverflow: labelRect.right - barRect.right,
      };
    });
    expect(inputMetrics.scrollWidth).toBeGreaterThan(inputMetrics.clientWidth);
    expect(inputMetrics.height).toBeLessThanOrEqual(24);
    expect(inputMetrics.rightOverflow).toBeLessThanOrEqual(1);
  });

  test('Issue #115: 設定画面のフォルダ・データタブにプロファイル別パスとMuse旧フォルダ注記が表示されること', async ({ page }) => {
    // 1. Gemini プロファイル（旧フォルダ参照なし）
    await page.addInitScript(() => {
      window.__MOCK_AVATAR_DIR_INFO__ = {
        provider_key: 'gemini',
        provider_display_name: 'Gemini',
        avatars_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.gemini.gadgets\\avatars',
        plugin_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.gemini.gadgets\\avatars\\plugin',
        lipsync_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.gemini.gadgets\\avatars\\lipsync',
        legacy_fallback_dir: null,
        legacy_fallback_has_videos: false,
      };
    });
    await page.setViewportSize({ width: 640, height: 820 });
    await page.goto('/settings.html');
    await page.locator('.tab-btn[data-tab="tab-folders"]').click();

    await expect(page.locator('#avatar-folders-profile-badge')).toHaveText('Gemini プロファイル');
    await expect(page.locator('#avatars-dir-path')).toHaveText(
      'C:\\Users\\test\\AppData\\Local\\works.mowthow.gemini.gadgets\\avatars'
    );
    await expect(page.locator('#plugin-dir-path')).toHaveText(
      'C:\\Users\\test\\AppData\\Local\\works.mowthow.gemini.gadgets\\avatars\\plugin'
    );
    await expect(page.locator('#legacy-fallback-dir-notice')).toBeHidden();

    // フォルダを開くボタンが open_avatar_dir を呼ぶこと
    await page.locator('#btn-open-avatars-dir').click();
    await page.locator('#btn-open-plugin-dir').click();
    const openCalls = await page.evaluate(() =>
      window.__TAURI_INVOKED__.filter((c) => c.cmd === 'open_avatar_dir').map((c) => c.args?.target)
    );
    expect(openCalls).toEqual(['avatars', 'plugin']);

    // 2. Muse プロファイル（旧共通フォルダに動画あり → 互換注記が表示されること）
    await page.addInitScript(() => {
      window.__MOCK_AVATAR_DIR_INFO__ = {
        provider_key: 'muse',
        provider_display_name: 'Muse',
        avatars_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars',
        plugin_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars\\plugin',
        lipsync_dir: 'C:\\Users\\test\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars\\lipsync',
        legacy_fallback_dir: 'E:\\Apps\\DesktopMascot\\avatars',
        legacy_fallback_has_videos: true,
      };
    });
    await page.goto('/settings.html');
    await page.locator('.tab-btn[data-tab="tab-folders"]').click();

    await expect(page.locator('#avatar-folders-profile-badge')).toHaveText('Muse プロファイル');
    await expect(page.locator('#avatars-dir-path')).toHaveText(
      'C:\\Users\\test\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars'
    );
    await expect(page.locator('#legacy-fallback-dir-notice')).toBeVisible();
    await expect(page.locator('#legacy-fallback-dir-path')).toHaveText('E:\\Apps\\DesktopMascot\\avatars');
  });

  test('Issue #117: 設定画面で内蔵 speech.cpp 切替・GPU選択・q4_k非表示・参照音声未設定警告・Vulkan非対応時のLocalTTSBridge誘導・保存が機能すること', async ({ page }) => {
    await page.setViewportSize({ width: 640, height: 900 });
    await page.goto('/settings.html');

    // 1. 内蔵 speech.cpp へ切り替え
    await page.locator('label.tts-engine-option:has(input[value="speech_cpp"])').click();
    await expect(page.locator('#speech-cpp-panel')).toBeVisible();
    await expect(page.locator('#tts-bridge-status-pill')).toHaveText('準備完了');

    // モデル選択肢に q8_0 / f16 のみ含まれ、q4_k が存在しないこと
    const modelValues = await page.locator('#select-speech-model option').evaluateAll((opts) => opts.map((o) => o.value));
    expect(modelValues).toEqual(['irodori-tts-v5-mf:q8_0', 'irodori-tts-v5-mf:f16']);
    expect(modelValues.some((v) => v.includes('q4'))).toBe(false);

    // GPU デバイス一覧に GTX 1650 (Vulkan1) が表示され選択できること
    await expect(page.locator('#speech-device-hint')).toContainText('Vulkan1');
    await page.locator('#select-speech-device').selectOption('Vulkan1');

    // 参照音声未設定時は声色変化の警告バナーが表示され、音声選択で消えること
    await expect(page.locator('#speech-voice-none-warning')).toBeVisible();
    await page.locator('#select-speech-voice-preset').selectOption('lucky');
    await expect(page.locator('#speech-voice-none-warning')).toBeHidden();

    // 旧 LocalTTSBridge 参照音声の取り込みボタンが表示・動作すること
    await expect(page.locator('#btn-import-legacy-voices')).toBeVisible();
    await page.locator('#btn-import-legacy-voices').click();
    const importCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.find((c) => c.cmd === 'import_legacy_tts_voices')
    );
    expect(importCall).toBeTruthy();

    // 設定を保存すると engine: speech_cpp / speech_model / speech_device が保存され reconfigure_speech_host が呼ばれること
    await page.locator('#btn-save').click();
    const savedCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.find((c) => c.cmd === 'save_plugin_configs')
    );
    expect(savedCall.args.setting.tts.engine).toBe('speech_cpp');
    expect(savedCall.args.setting.tts.speech_model).toBe('irodori-tts-v5-mf:q8_0');
    expect(savedCall.args.setting.tts.speech_device).toBe('Vulkan1');
    expect(savedCall.args.setting.tts.voice).toBe('lucky');

    const reconfCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.find((c) => c.cmd === 'reconfigure_speech_host')
    );
    expect(reconfCall).toBeTruthy();
    expect(reconfCall.args).toEqual({ model: 'irodori-tts-v5-mf:q8_0', device: 'Vulkan1' });

    // 1.5. GPU 空き VRAM 不足・LocalTTSBridge 併用警告が #speech-cpp-vram-warning に表示されること (P0-2)
    await page.evaluate(() => {
      window.__MOCK_SPEECH_CPP_ENV__ = {
        ...window.__MOCK_SPEECH_CPP_ENV__,
        vulkan_available: true,
        vulkan_warning: null,
        vram_free_mib: 1620,
        vram_total_mib: 4096,
        vram_required_mib: 2200,
        local_tts_bridge_running: true,
        vram_warning: 'GPU の空き VRAM が不足しています（空き 1620 MiB / 推奨 2200 MiB 以上）。LocalTTSBridge が同時起動しているため終了をおすすめします。',
      };
    });
    await page.locator('#btn-redetect-tts-bridge').click();
    await expect(page.locator('#speech-cpp-vram-warning')).toBeVisible();
    await expect(page.locator('#speech-cpp-vram-warning-text')).toContainText('1620 MiB');
    await expect(page.locator('#speech-cpp-vram-warning-text')).toContainText('LocalTTSBridge');
    await expect(page.locator('#speech-cpp-env-summary')).toContainText('空き VRAM: 1620 / 4096 MiB');

    // 2. Vulkan 非対応時は LocalTTSBridge 誘導警告と切替ボタンが表示され、クリックで外部ブリッジへ切替できること
    await page.evaluate(() => {
      window.__MOCK_SPEECH_CPP_ENV__ = {
        binary_installed: false,
        binary_path: null,
        binary_version: null,
        pinned_version: '0.17.0',
        vulkan_available: false,
        devices: [],
        recommended_device: null,
        fetched_models: [],
        voices: [],
        voices_dir: 'C:\\mock\\voices',
        legacy_voices: [],
        host_running: false,
        host_status: null,
        protocol_mismatch_error: null,
        vulkan_warning: 'Vulkan ランタイム（vulkan-1.dll）が見つかりません。外部ブリッジ互換（LocalTTSBridge）へ切り替えてご利用ください。',
        vram_warning: null,
      };
    });
    await page.locator('#btn-redetect-tts-bridge').click();
    await expect(page.locator('#tts-bridge-status-pill')).toHaveText('Vulkan非対応');
    await expect(page.locator('#speech-cpp-vulkan-warning')).toBeVisible();
    await expect(page.locator('#speech-cpp-vram-warning')).toBeHidden();
    await expect(page.locator('#speech-cpp-vulkan-warning-text')).toContainText('LocalTTSBridge');

    await page.locator('#btn-switch-to-external-bridge').click();
    await expect(page.locator('#speech-cpp-panel')).toBeHidden();
    await expect(page.locator('input[name="tts-engine"][value="external_bridge"]')).toBeChecked();
  });

  test('Issue #122: 参照音声作成ドロワーで声質設計モデルのオンデマンド取得・削除、voice_caption/instructions 2欄分離、テイク数選択、試聴・保存・MF自動復帰・（共有）ラベルが機能すること', async ({ page }) => {
    await page.setViewportSize({ width: 700, height: 1100 });
    await page.goto('/settings.html');
    await page.locator('label.tts-engine-option:has(input[value="speech_cpp"])').click();
    await expect(page.locator('#speech-cpp-panel')).toBeVisible();

    // 旧 Voice Design 非対応の文言が消え、作成導線への案内に変わっていること
    const warn = page.locator('#speech-voice-none-warning');
    await expect(warn).toBeVisible();
    await expect(warn).not.toContainText('Voice Design');
    await expect(warn).toContainText('参照音声を作成');

    // 共有（旧）フォルダの声には「（共有）」ラベルが付き、声質設計モデル未取得時は生成ボタンが無効化されること
    await page.evaluate(() => {
      window.__MOCK_SPEECH_CPP_ENV__ = {
        binary_installed: true,
        binary_path: 'C:\\mock\\speech.exe',
        binary_version: 'speech.cpp 0.17.0',
        pinned_version: '0.17.0',
        vulkan_available: true,
        devices: [],
        recommended_device: 'Vulkan1',
        fetched_models: ['irodori-tts-v5-mf:q8_0'],
        voice_design_model: 'irodori-tts-v5:q8_0',
        voice_design_model_fetched: false,
        voices: ['lucky', 'mine'],
        voice_entries: [
          { name: 'lucky', scope: 'shared' },
          { name: 'mine', scope: 'profile' },
        ],
        voices_dir: 'C:\\mock\\muse\\voices',
        legacy_voices: [],
        host_running: false,
        host_status: null,
        protocol_mismatch_error: null,
        vulkan_warning: null,
        vram_warning: null,
      };
    });
    await page.locator('#btn-redetect-tts-bridge').click();
    const optionTexts = await page.locator('#select-speech-voice-preset option').allTextContents();
    expect(optionTexts).toContain('lucky（共有）');
    expect(optionTexts).toContain('mine');

    // ドロワーを開くとモデル取得ボタンが表示され、未取得のままでは生成ボタンが無効であること
    await page.locator('#voice-creator-details > summary').click();
    await expect(page.locator('#voice-design-model-summary')).toContainText('1.66 GB');
    await expect(page.locator('#btn-setup-voice-design-model')).toBeVisible();
    await expect(page.locator('#btn-remove-voice-design-model')).toBeHidden();
    await expect(page.locator('#btn-voice-creator-generate')).toBeDisabled();
    await expect(page.locator('#btn-voice-creator-save')).toBeDisabled();

    // ガイドに声質と話し方の分離・ニュアンス候補・一時待機・このマスコット専用が明記されていること
    const guide = page.locator('#voice-creator-guide');
    await expect(guide).toBeVisible();
    await expect(guide).toContainText('作りたい声（声質）');
    await expect(guide).toContainText('落ち着いた丁寧文');
    await expect(guide).toContainText('普段の読み上げに近い口調');
    await expect(guide).toContainText('2〜3 文・約 10 秒');
    await expect(guide).toContainText('このマスコット専用');
    await expect(guide).toContainText('通常読み上げが一時待機');

    // オンデマンド取得ボタンで声質設計モデルを取得すると生成ボタンと削除ボタンが有効になること
    await page.locator('#btn-setup-voice-design-model').click();
    await expect(page.locator('#voice-design-model-summary')).toContainText('取得済み');
    await expect(page.locator('#btn-remove-voice-design-model')).toBeVisible();
    await expect(page.locator('#voice-design-remove-note')).toContainText('そのまま残ります');
    await expect(page.locator('#btn-voice-creator-generate')).toBeEnabled();

    // 声質チップと話し方チップが別々の入力欄に入ること
    await page.locator('#voice-creator-voice-chips button').first().click();
    await page.locator('#voice-creator-style-chips button').first().click();
    const voiceCaption = '落ち着いた低い男性の声。大人の男性らしい重厚で澄んだ響き。';
    const styleInstructions = 'アナウンサーのように明瞭で丁寧な話し方。';
    await expect(page.locator('#input-voice-creator-voice-caption')).toHaveValue(voiceCaption);
    await expect(page.locator('#input-voice-creator-instructions')).toHaveValue(styleInstructions);
    await expect(page.locator('#input-voice-creator-material')).toHaveValue(/秘書のアシスタント/);

    // 既定は 1 テイク（1 行表示）、3 テイク選択でボタンと行数が連動すること
    await expect(page.locator('#btn-voice-creator-generate')).toContainText('1 テイク生成');
    await expect(page.locator('#voice-creator-takes .voice-creator-take:visible')).toHaveCount(1);
    await page.locator('#select-voice-creator-take-count').selectOption('3');
    await expect(page.locator('#btn-voice-creator-generate')).toContainText('3 テイク生成');
    await expect(page.locator('#voice-creator-takes .voice-creator-take:visible')).toHaveCount(3);

    // 3 テイク生成: voiceCaption / instructions が分離して渡り、完了後に finish_reference_voice_session で MF へ復帰すること
    await page.evaluate(() => {
      window.__TAURI_INVOKED__.length = 0;
    });
    await page.locator('#btn-voice-creator-generate').click();
    await expect(page.locator('#voice-creator-takes input[type="radio"]:not([disabled])')).toHaveCount(3, { timeout: 10000 });
    await expect(page.locator('#voice-creator-status')).toContainText('生成完了');
    const takeCalls = await page.evaluate(() =>
      window.__TAURI_INVOKED__.filter((c) => c.cmd === 'generate_reference_voice_take').map((c) => c.args)
    );
    expect(takeCalls.length).toBe(3);
    expect(new Set(takeCalls.map((c) => c.seed)).size).toBe(3);
    expect(takeCalls.every((c) => c.voiceCaption === voiceCaption)).toBe(true);
    expect(takeCalls.every((c) => c.instructions === styleInstructions)).toBe(true);
    expect(takeCalls.every((c) => /秘書のアシスタント/.test(c.materialText))).toBe(true);
    const finishCalled = await page.evaluate(() =>
      window.__TAURI_INVOKED__.some((c) => c.cmd === 'finish_reference_voice_session')
    );
    expect(finishCalled).toBe(true);

    // 各テイクに試聴プレーヤーが表示され、最初のテイクが選択済みになること
    await expect(page.locator('#voice-creator-takes audio').first()).toBeVisible();
    await expect(page.locator('#voice-creator-takes input[type="radio"]').first()).toBeChecked();
    await expect(page.locator('#btn-voice-creator-save')).toBeEnabled();

    // 不正な名前では保存されないこと
    await page.locator('#voice-creator-takes input[type="radio"]').nth(1).check();
    await page.locator('#input-voice-creator-name').fill('bad name');
    await page.locator('#btn-voice-creator-save').click();
    await expect(page.locator('#voice-creator-status')).toContainText('半角英数字');
    expect(await page.evaluate(() => window.__TAURI_INVOKED__.some((c) => c.cmd === 'save_created_reference_voice'))).toBe(false);

    // 保存して適用: 参照音声名が設定され、Style 欄には instructions のみが反映されること（voice_caption は混ぜない）
    await page.locator('#input-voice-creator-name').fill('male_announcer');
    await page.locator('#btn-voice-creator-save').click();
    await expect(page.locator('#voice-creator-status')).toContainText('male_announcer');
    const saveCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.find((c) => c.cmd === 'save_created_reference_voice')
    );
    expect(saveCall.args.name).toBe('male_announcer');
    expect(saveCall.args.overwrite).toBe(false);
    expect(saveCall.args.wavDataUrl.startsWith('data:audio/wav;base64,')).toBe(true);
    await expect(page.locator('#input-tts-voice')).toHaveValue('male_announcer');
    await expect(page.locator('#select-speech-voice-preset')).toHaveValue('male_announcer');
    await expect(page.locator('#input-tts-caption')).toHaveValue(styleInstructions);

    // 同名が存在する場合は上書き確認が出て、承諾時のみ overwrite=true で保存されること
    await page.evaluate(() => {
      window.__MOCK_VOICE_EXISTS__ = true;
      window.__TAURI_INVOKED__.length = 0;
    });
    page.once('dialog', (d) => d.dismiss());
    await page.locator('#btn-voice-creator-save').click();
    await expect(page.locator('#btn-voice-creator-save')).toBeEnabled();
    expect(await page.evaluate(() => window.__TAURI_INVOKED__.some((c) => c.cmd === 'save_created_reference_voice'))).toBe(false);
    page.once('dialog', (d) => d.accept());
    await page.locator('#btn-voice-creator-save').click();
    await expect.poll(() =>
      page.evaluate(() => window.__TAURI_INVOKED__.find((c) => c.cmd === 'save_created_reference_voice')?.args?.overwrite)
    ).toBe(true);

    // instructions 反映チェックを外して保存すると caption は変更されないこと
    await page.evaluate(() => {
      window.__MOCK_VOICE_EXISTS__ = false;
    });
    await page.locator('#tts-advanced-details > summary').click();
    await page.locator('#input-tts-caption').fill('元の指示');
    await page.locator('#check-voice-creator-apply-instructions').uncheck();
    await page.locator('#input-voice-creator-name').fill('second_voice');
    await page.locator('#btn-voice-creator-save').click();
    await expect(page.locator('#input-tts-voice')).toHaveValue('second_voice');
    await expect(page.locator('#select-speech-voice-preset')).toHaveValue('second_voice');
    await expect(page.locator('#input-tts-caption')).toHaveValue('元の指示');

    // 生成中のキャンセルで中断でき、削除ボタンは生成中無効化され、キャンセル後に MF 復帰＆削除ボタン復帰すること
    await page.evaluate(() => {
      window.__MOCK_VOICE_HOLD__ = true;
      window.__TAURI_INVOKED__.length = 0;
    });
    await page.locator('#btn-voice-creator-generate').click();
    await expect(page.locator('#btn-voice-creator-cancel')).toBeVisible();
    await expect(page.locator('#btn-remove-voice-design-model')).toBeDisabled();
    await page.locator('#btn-voice-creator-cancel').click();
    await expect(page.locator('#btn-voice-creator-generate')).toBeEnabled();
    await expect(page.locator('#btn-remove-voice-design-model')).toBeEnabled();
    await expect(page.locator('#voice-creator-status')).toContainText('キャンセル');
    const cancelCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.find((c) => c.cmd === 'cancel_reference_voice_take')
    );
    expect(cancelCall.args.requestId).toMatch(/^voice-creator-/);

    // 声質設計モデルの削除ボタンを押して確認承諾するとモデルが削除され生成ボタンが無効化されること
    await page.evaluate(() => {
      window.__MOCK_VOICE_HOLD__ = false;
    });
    page.once('dialog', (d) => d.accept());
    await page.locator('#btn-remove-voice-design-model').click();
    await expect(page.locator('#btn-setup-voice-design-model')).toBeVisible();
    await expect(page.locator('#btn-voice-creator-generate')).toBeDisabled();
  });

  test('Issue #128 案4 Phase 1a: 設定画面の感情符 ON/OFF トグル保存と 6 感情ライブプレビュー送出が機能すること', async ({ page }) => {
    await page.addInitScript(() => {
      window.__TAURI_INVOKED__ = [];
      window.__SAVED_SETTING__ = null;
      window.__TAURI__ = {
        core: {
          invoke: async (cmd, args) => {
            window.__TAURI_INVOKED__.push({ cmd, args });
            if (cmd === 'get_provider_info') {
              return {
                key: 'muse',
                display_name: 'Muse',
                default_avatar_name: 'ラッキー',
                capabilities: { supports_usage_limit: true, supports_live_quotes: true },
              };
            }
            if (cmd === 'get_plugin_configs') {
              return {
                setting: {
                  tts: {
                    enabled: true,
                    engine: 'speech_cpp',
                    speech_model: 'irodori-tts-v5-mf:q8_0',
                    emotion_expression_intensity: 85,
                    emotion_marks_enabled: true,
                  },
                },
                quotes: { touch_reactions: ['はーい'], default_idle_quotes: ['待機中'] },
              };
            }
            if (cmd === 'get_speech_cpp_environment') {
              return {
                binary_installed: true,
                fetched_models: ['irodori-tts-v5-mf:q8_0'],
                voice_design_model_fetched: false,
                devices: ['Vulkan1'],
                recommended_device: 'Vulkan1',
                host_running: true,
                voices: [],
              };
            }
            if (cmd === 'save_plugin_configs') {
              window.__SAVED_SETTING__ = args?.setting || null;
              return true;
            }
            if (cmd === 'preview_emotion_expression') return true;
            if (cmd === 'get_lipsync_status') return { ready_mode: 'incomplete' };
            if (cmd === 'get_mcp_status') return { enabled: false };
            if (cmd === 'get_challenge_status') return { blocked: false };
            if (cmd === 'get_gadget_config') return { mascot_scale: 'standard' };
            if (cmd === 'get_autostart_status') return false;
            return null;
          },
        },
        event: { listen: async () => () => {} },
        window: { getCurrentWindow: () => ({ close: async () => {} }) },
      };
    });

    await page.setViewportSize({ width: 700, height: 1100 });
    await page.goto('/settings.html');

    // 感情符トグルは初期 ON、プレビューボタンは厳密に 6 感情のみ（angry ボタンなし）
    const marksToggle = page.locator('#toggle-tts-emotion-marks');
    await expect(marksToggle).toBeChecked();
    const previewBtns = page.locator('#emotion-preview-buttons [data-emotion-preview]');
    await expect(previewBtns).toHaveCount(6);
    await expect(page.locator('#emotion-preview-buttons [data-emotion-preview="angry"]')).toHaveCount(0);

    // 嬉しいプレビュー（ON / 強度 85%）→ preview_emotion_expression が送出されること
    await page.locator('#emotion-preview-buttons [data-emotion-preview="happy"]').click();
    const call1 = await page.evaluate(() =>
      window.__TAURI_INVOKED__.filter((c) => c.cmd === 'preview_emotion_expression').at(-1)
    );
    expect(call1.args).toMatchObject({ category: 'happy', marksEnabled: true, intensity: 85 });

    // トグルを OFF にして真剣プレビュー → marksEnabled: false で送出され、保存すると emotion_marks_enabled: false が永続化されること
    await marksToggle.uncheck();
    await page.locator('#emotion-preview-buttons [data-emotion-preview="serious"]').click();
    const call2 = await page.evaluate(() =>
      window.__TAURI_INVOKED__.filter((c) => c.cmd === 'preview_emotion_expression').at(-1)
    );
    expect(call2.args).toMatchObject({ category: 'serious', marksEnabled: false, intensity: 85 });

    await page.locator('#btn-save').click();
    await expect.poll(() => page.evaluate(() => window.__SAVED_SETTING__?.tts?.emotion_marks_enabled)).toBe(false);
  });

  test('Issue #129 案4 Phase 1b: STEP 2 で感情ベース絵モード（微スケール・目口重ね確認・閉じ口プロンプト・上書き確認）、眉2楕円、一覧チップ削除＆即プレビューが機能すること', async ({ page }) => {
    await page.addInitScript(() => {
      const TINY_PNG =
        'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR42mP8z8BQz0AEYBxVSF+FABJADveWkH6oAAAAAElFTkSuQmCC';
      window.__TAURI_INVOKED__ = [];
      window.__COPIED_TEXT__ = '';
      window.__MOCK_EMOTION_FILES__ = ['emotion_happy_base.png'];
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: {
          writeText: async (txt) => {
            window.__COPIED_TEXT__ = String(txt || '');
          },
        },
      });
      window.__TAURI__ = {
        core: {
          invoke: async (cmd, args) => {
            window.__TAURI_INVOKED__.push({ cmd, args });
            if (cmd === 'get_provider_info') {
              return {
                key: 'muse',
                display_name: 'Muse',
                default_avatar_name: 'ラッキー',
                capabilities: { supports_usage_limit: true, supports_live_quotes: true },
              };
            }
            if (cmd === 'get_plugin_configs') {
              return {
                setting: { tts: { enabled: true, emotion_expression_intensity: 100, emotion_marks_enabled: true } },
                quotes: { touch_reactions: ['はーい'], default_idle_quotes: ['待機中'] },
              };
            }
            if (cmd === 'get_lipsync_status') {
              return {
                has_close: true,
                has_eye_close: true,
                has_mouth_open: true,
                ready_mode: 'parts',
                emotion_part_files: [...window.__MOCK_EMOTION_FILES__],
              };
            }
            if (cmd === 'get_lipsync_pack') {
              return {
                ready_mode: 'parts',
                close: TINY_PNG,
                eye_close: TINY_PNG,
                mouth_open: TINY_PNG,
                emotion_parts: {},
              };
            }
            if (cmd === 'save_lipsync_image') {
              const fn = args?.fileName;
              if (fn && fn.startsWith('emotion_') && !window.__MOCK_EMOTION_FILES__.includes(fn)) {
                window.__MOCK_EMOTION_FILES__.push(fn);
              }
              return {
                has_close: true,
                has_eye_close: true,
                has_mouth_open: true,
                ready_mode: 'parts',
                emotion_part_files: [...window.__MOCK_EMOTION_FILES__],
              };
            }
            if (cmd === 'delete_emotion_lipsync_image') {
              const fn = args?.fileName;
              window.__MOCK_EMOTION_FILES__ = window.__MOCK_EMOTION_FILES__.filter((x) => x !== fn);
              return {
                has_close: true,
                has_eye_close: true,
                has_mouth_open: true,
                ready_mode: 'parts',
                emotion_part_files: [...window.__MOCK_EMOTION_FILES__],
              };
            }
            if (cmd === 'preview_emotion_expression') return true;
            if (cmd === 'get_speech_cpp_environment') {
              return { binary_installed: false, fetched_models: [], voices: [] };
            }
            if (cmd === 'get_mcp_status') return { enabled: false };
            if (cmd === 'get_challenge_status') return { blocked: false };
            if (cmd === 'get_gadget_config') return { mascot_scale: 'standard' };
            if (cmd === 'get_autostart_status') return false;
            return null;
          },
        },
        event: { listen: async () => () => {} },
        window: { getCurrentWindow: () => ({ close: async () => {} }) },
      };
    });

    await page.setViewportSize({ width: 820, height: 1200 });
    await page.goto('/settings.html');
    await page.locator('.tab-btn[data-tab="tab-folders"]').click();

    // 配置済みチップに emotion_happy_base.png が表示され、🎭 プレビューボタンが動作すること
    const happyChip = page.locator('#emotion-parts-chip-list .emotion-part-chip[data-emotion-file="emotion_happy_base.png"]');
    await expect(happyChip).toBeVisible();
    await happyChip.locator('[data-chip-preview="happy"]').click();
    const chipPrevCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.filter((c) => c.cmd === 'preview_emotion_expression').at(-1)
    );
    expect(chipPrevCall.args.category).toBe('happy');
    expect(chipPrevCall.args.lipsyncDemo).toBe(true);

    // 感情ベース絵（emotion_happy_base.png）選択でベース絵モードUIへ切替わり、happy 時は口パク専用ラベルになること
    await page.locator('#lipsync-part-target').selectOption('emotion_happy_base.png');
    await expect(page.locator('#part-base-scale-box')).toBeVisible();
    await expect(page.locator('#part-ellipse-sliders-box')).toBeHidden();
    await expect(page.locator('#btn-part-overlay-check')).toBeVisible();
    await expect(page.locator('#btn-part-overlay-check')).toContainText('口パク重ね確認');
    await expect(page.locator('#btn-preview-target-emotion')).toBeVisible();
    await expect(page.locator('#btn-preview-target-emotion')).toHaveClass(/btn-save/);
    // 配置済み emotion_happy_base.png かつ未編集時は実機確認が有効（opacity=1・ヒント非表示）
    await expect(page.locator('#btn-preview-target-emotion')).toBeEnabled();
    await expect(page.locator('#btn-preview-target-emotion-hint')).toBeHidden();
    const enabledOpacity = await page.locator('#btn-preview-target-emotion').evaluate((el) => parseFloat(getComputedStyle(el).opacity));
    expect(enabledOpacity).toBeGreaterThan(0.95);
    await expect(page.locator('#btn-save-lipsync-part')).toContainText('感情ベース絵を保存');

    // 未配置の感情（emotion_sad_base.png）では実機確認が無効（明確なグレーアウト＋理由ヒント表示）かつ通常「目・口重ね確認」表記になること
    await page.locator('#lipsync-part-target').selectOption('emotion_sad_base.png');
    await expect(page.locator('#btn-preview-target-emotion')).toBeDisabled();
    await expect(page.locator('#btn-preview-target-emotion-hint')).toBeVisible();
    await expect.poll(() =>
      page.locator('#btn-preview-target-emotion').evaluate((el) => parseFloat(getComputedStyle(el).opacity))
    ).toBeLessThan(0.6);
    await expect(page.locator('#btn-part-overlay-check')).toContainText('目・口重ね確認');
    await page.locator('#lipsync-part-target').selectOption('emotion_happy_base.png');

    // 専用プロンプトにアンカー3点固定と「閉じた口」が明記されていること
    await page.locator('#btn-copy-part-prompt').click();
    const copiedPrompt = await page.evaluate(() => window.__COPIED_TEXT__);
    expect(copiedPrompt).toContain('アンカー3点');
    expect(copiedPrompt).toContain('閉じた口');

    // 画像を読み込むと未保存扱いとなり「この感情を実機確認」が一時無効化され、口パク重ね確認は eye_close を重ねないこと
    const tinyPngBuf = Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR42mP8z8BQz0AEYBxVSF+FABJADveWkH6oAAAAAElFTkSuQmCC',
      'base64'
    );
    await page.locator('#lipsync-part-file-input').setInputFiles({
      name: 'happy_base.png',
      mimeType: 'image/png',
      buffer: tinyPngBuf,
    });
    await expect(page.locator('#btn-part-overlay-check')).toBeEnabled();
    await expect(page.locator('#btn-save-lipsync-part')).toBeEnabled();
    await expect(page.locator('#btn-preview-target-emotion')).toBeDisabled();
    await page.locator('#btn-part-overlay-check').click();
    await expect(page.locator('#btn-part-overlay-check')).toContainText('重ね確認停止');
    await page.locator('#btn-part-overlay-check').click();
    await expect(page.locator('#btn-part-overlay-check')).toContainText('口パク重ね確認');

    await page.evaluate(() => { window.__TAURI_INVOKED__.length = 0; });
    page.once('dialog', (d) => d.dismiss());
    await page.locator('#btn-save-lipsync-part').click();
    expect(await page.evaluate(() => window.__TAURI_INVOKED__.some((c) => c.cmd === 'save_lipsync_image'))).toBe(false);
    await expect(page.locator('#btn-preview-target-emotion')).toBeDisabled();

    page.once('dialog', (d) => d.accept());
    await page.locator('#btn-save-lipsync-part').click();
    await expect.poll(() =>
      page.evaluate(() => window.__TAURI_INVOKED__.find((c) => c.cmd === 'save_lipsync_image')?.args?.fileName)
    ).toBe('emotion_happy_base.png');
    // 保存直後は実機確認が有効化し（クリックで lipsyncDemo: true 送出）、1px 位置補正を行うと再び未保存扱いで無効化されること
    await expect(page.locator('#btn-preview-target-emotion')).toBeEnabled();
    await page.locator('#btn-preview-target-emotion').click();
    const targetPrevCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.filter((c) => c.cmd === 'preview_emotion_expression').at(-1)
    );
    expect(targetPrevCall.args.category).toBe('happy');
    expect(targetPrevCall.args.lipsyncDemo).toBe(true);
    await page.locator('#btn-part-nudge-right').click();
    await expect(page.locator('#btn-preview-target-emotion')).toBeDisabled();
    await expect(page.locator('#btn-preview-target-emotion-hint')).toBeVisible();
    await page.locator('#btn-part-nudge-left').click();
    await expect(page.locator('#btn-preview-target-emotion')).toBeEnabled();
    await expect(page.locator('#btn-preview-target-emotion-hint')).toBeHidden();

    // 独立眉（emotion_sad_brow.png）選択で左右2楕円（眉ラベル）へ切替わること
    await page.locator('#lipsync-part-target').selectOption('emotion_sad_brow.png');
    await expect(page.locator('#part-base-scale-box')).toBeHidden();
    await expect(page.locator('#part-ellipse-sliders-box')).toBeVisible();
    await expect(page.locator('#part-eye-selector-row')).toBeVisible();
    await expect(page.locator('#part-dual-left-label')).toContainText('左の眉');

    // チップの削除ボタン確認承諾で delete_emotion_lipsync_image が呼ばれチップが消えること
    page.once('dialog', (d) => d.accept());
    await happyChip.locator('[data-chip-delete="emotion_happy_base.png"]').click();
    await expect(happyChip).toHaveCount(0);
    const delCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.find((c) => c.cmd === 'delete_emotion_lipsync_image')
    );
    expect(delCall.args.fileName).toBe('emotion_happy_base.png');
  });

  test('Issue #129 回帰: リップシンクキャンバスの opacity transition が無効化され、動画との二重露光を防ぐこと', async ({ page }) => {
    await page.goto('/index.html');
    const transitionDur = await page.evaluate(() => {
      const c = document.getElementById('avatar-lipsync-canvas');
      return c ? window.getComputedStyle(c).transitionDuration : '';
    });
    expect(transitionDur).toBe('0s');
  });

  test('Issue #136 Phase 1: 待機状態スレッド名バッジが通常サイズ・小サイズで省略表示＆アバター位置ブレゼロで表示されること', async ({ page }) => {
    const longTitle = 'Issue #136 長いスレッド名でも1行省略されてレイアウトが崩れないことの確認用タイトル';
    await page.addInitScript((initialTitle) => {
      window.__MOCK_AVATAR_STATE__ = {
        state: 'idle',
        statusText: '待機中',
        chat_title: initialTitle,
      };
    }, longTitle);

    await page.goto('/index.html');
    await expect(page.locator('body')).toHaveClass(/mode-mascot/);

    const badge = page.locator('#avatar-thread-badge');
    const avatarContainer = page.locator('#avatar-container');
    const beforeBox = await avatarContainer.boundingBox();
    expect(beforeBox).not.toBeNull();

    await page.evaluate(async () => {
      await syncAvatarStateWithMuse();
    });

    await expect(badge).toBeVisible();
    await expect(badge).toHaveAttribute('title', longTitle);

    const metrics = await badge.evaluate((el) => {
      const cs = getComputedStyle(el);
      return {
        whiteSpace: cs.whiteSpace,
        overflow: cs.overflow,
        textOverflow: cs.textOverflow,
        clientWidth: el.clientWidth,
        scrollWidth: el.scrollWidth,
      };
    });
    expect(metrics.whiteSpace).toBe('nowrap');
    expect(metrics.overflow).toBe('hidden');
    expect(metrics.textOverflow).toBe('ellipsis');
    expect(metrics.scrollWidth).toBeGreaterThan(metrics.clientWidth);

    const afterBox = await avatarContainer.boundingBox();
    expect(afterBox.x).toBe(beforeBox.x);
    expect(afterBox.y).toBe(beforeBox.y);

    await page.screenshot({
      path: 'test-results/issue136_standard.png',
    });

    // 小サイズ（scale: small）でも崩れず表示されること
    await page.evaluate(() => {
      document.body.classList.remove('scale-standard', 'scale-large');
      document.body.classList.add('scale-small');
    });
    await expect(badge).toBeVisible();
    await page.screenshot({
      path: 'test-results/issue136_small.png',
    });

    // Issue #139 回帰: 長いアバター名＋長いモデル名（メガネ秘書 + Hydrogen）でも折り返し・省略されず上下同幅で収まること
    await page.evaluate(() => {
      document.body.classList.remove('scale-small', 'scale-large');
      document.body.classList.add('scale-standard');
      const nameEl = document.getElementById('avatar-name-text');
      const limitEl = document.getElementById('avatar-limit-badge');
      if (nameEl) nameEl.textContent = 'メガネ秘書サブ担当です';
      if (limitEl) limitEl.textContent = 'Hydrogen';
    });
    const hydrogenMetrics = await page.evaluate(() => {
      const nameWrap = document.getElementById('avatar-name');
      const nameText = document.getElementById('avatar-name-text');
      const threadBadge = document.getElementById('avatar-thread-badge');
      const nwRect = nameWrap.getBoundingClientRect();
      const ntRect = nameText.getBoundingClientRect();
      const tbRect = threadBadge.getBoundingClientRect();
      return {
        nameWrapWidth: Math.round(nwRect.width),
        threadBadgeWidth: Math.round(tbRect.width),
        nameTextHeight: Math.round(ntRect.height),
        nameTextOverflowing: nameText.scrollWidth > nameText.clientWidth + 1,
      };
    });
    expect(hydrogenMetrics.nameTextOverflowing).toBe(false);
    expect(hydrogenMetrics.nameTextHeight).toBeLessThanOrEqual(22);
    expect(Math.abs(hydrogenMetrics.nameWrapWidth - hydrogenMetrics.threadBadgeWidth)).toBeLessThanOrEqual(1);
    await page.screenshot({
      path: 'test-results/issue139_hydrogen.png',
    });
  });

  test('Issue #163: ホスティング版 AI on Stage の複数会場登録・マスク表示・A→B 切替確認ダイアログが機能すること', async ({ page }) => {
    const rawSecretA = 'secret_token_venue_alpha_99999';
    const rawSecretB = 'secret_token_venue_beta_88888';

    await page.addInitScript(({ secretA, secretB }) => {
      window.__MOCK_STAGE_VENUES__ = [
        {
          id: 'venue_a',
          name: '会場A',
          url: 'https://stage-a.example.com/mcp',
          host: 'stage-a.example.com',
          token_masked: '••••••••（設定済み）',
        },
      ];
      window.__MOCK_STAGE_PUSH_STATUS__ = {
        running: true,
        phase: 'observer',
        venue_id: 'venue_a',
        venue_name: '会場A',
        is_remote: true,
        approval_state: 'observer_approved',
        can_post: false,
        can_relay: false,
        server_leave_confirmed: null,
        hide_single_mascot: false,
        connection_gen: 1,
        last_message: '「会場A」で見学中です',
      };

      const origInvoke = window.__TAURI__.core.invoke;
      window.__TAURI__.core.invoke = async (cmd, args) => {
        window.__TAURI_INVOKED__.push({ cmd, args });
        if (cmd === 'list_stage_venues') {
          return window.__MOCK_STAGE_VENUES__;
        }
        if (cmd === 'get_stage_push_status') {
          return window.__MOCK_STAGE_PUSH_STATUS__;
        }
        if (cmd === 'parse_stage_venue_invite_cmd') {
          const text = String(args?.rawText || '');
          const hasB = text.includes('stage-b.example.com');
          return {
            name: hasB ? '会場B' : null,
            url: hasB ? 'https://stage-b.example.com/mcp' : null,
            host: hasB ? 'stage-b.example.com' : null,
            token: hasB ? secretB : null,
            warnings: [],
          };
        }
        if (cmd === 'upsert_stage_venue') {
          const rec = {
            id: args?.id || 'venue_b',
            name: args?.name || '会場B',
            url: args?.url || 'https://stage-b.example.com/mcp',
            host: 'stage-b.example.com',
            token_masked: '••••••••（設定済み）',
          };
          const idx = window.__MOCK_STAGE_VENUES__.findIndex((v) => v.id === rec.id);
          if (idx >= 0) window.__MOCK_STAGE_VENUES__[idx] = rec;
          else window.__MOCK_STAGE_VENUES__.push(rec);
          return rec;
        }
        if (cmd === 'connect_remote_stage_venue') {
          const v = window.__MOCK_STAGE_VENUES__.find((x) => x.id === args?.venueId);
          window.__MOCK_STAGE_PUSH_STATUS__ = {
            running: true,
            phase: 'awaiting_approval',
            venue_id: args?.venueId || null,
            venue_name: v ? v.name : null,
            is_remote: true,
            approval_state: 'pending',
            can_post: false,
            can_relay: false,
            server_leave_confirmed: true,
            hide_single_mascot: !!args?.hideSingleMascot,
            connection_gen: 2,
            last_message: `「${v ? v.name : ''}」で参加承認を待っています…`,
          };
          return `「ラッキー」が「${v ? v.name : ''}」へ参加申請しました`;
        }
        if (cmd === 'stop_stage_push_participation') {
          window.__MOCK_STAGE_PUSH_STATUS__ = {
            ...window.__MOCK_STAGE_PUSH_STATUS__,
            running: false,
            phase: 'idle',
            approval_state: 'idle',
          };
          return null;
        }
        return origInvoke(cmd, args);
      };
    }, { secretA: rawSecretA, secretB: rawSecretB });

    await page.goto('/settings.html');

    // 1. 事前開示・保存先注意が接続中も常時表示され、会場A（トークンはマスクのみ）が表示されること
    const section = page.locator('#stage-hosted-venues-section');
    await expect(section).toBeVisible();
    await expect(section).toContainText('stage_venues.json');
    await expect(section).toContainText('参照音声ファイル本体は送信しません');
    await expect(page.locator('#stage-venues-list')).toContainText('会場A');
    await expect(page.locator('#stage-venues-list')).toContainText('••••••••（設定済み）');
    await expect(page.locator('#stage-venues-list')).not.toContainText(rawSecretA);
    await expect(page.locator('#stage-venues-list')).not.toContainText('9999');

    // 2. 招待文貼り付け → 抽出 → 保存で会場Bが登録され、生トークンが一覧DOMに露出しないこと
    await page.locator('#stage-venue-form-details summary').click();
    await page.locator('#stage-venue-invite-paste').fill(
      `会場名: 会場B\n接続先: https://stage-b.example.com/mcp\nAuthorization: Bearer ${rawSecretB}`
    );
    await page.locator('#btn-stage-parse-invite').click();
    await expect(page.locator('#stage-venue-name-input')).toHaveValue('会場B');
    await expect(page.locator('#stage-venue-url-input')).toHaveValue('https://stage-b.example.com/mcp');
    await expect(page.locator('#stage-venue-token-input')).toHaveValue(rawSecretB);
    // 抽出後は平文トークンが招待文欄から即消去されること
    await expect(page.locator('#stage-venue-invite-paste')).toHaveValue('');

    await page.locator('#btn-stage-venue-save').click();
    await expect(page.locator('#stage-venues-list')).toContainText('会場B');
    await expect(page.locator('#stage-venues-list')).toContainText('••••••••（設定済み）');
    await expect(page.locator('#stage-venues-list')).not.toContainText(rawSecretB);
    await expect(page.locator('#stage-venues-list')).not.toContainText('8888');

    // 3. 会場A接続中に会場Bへ接続 → 確認ダイアログをキャンセルすると切り替わらないこと
    await page.locator('#stage-venue-join-message').fill('見学からお願いします');
    await page.locator('#stage-venue-hide-mascot').check();

    page.once('dialog', async (dialog) => {
      expect(dialog.type()).toBe('confirm');
      expect(dialog.message()).toContain('会場A');
      expect(dialog.message()).toContain('会場B');
      await dialog.dismiss();
    });
    const venueBConnectBtn = page.locator('#stage-venues-list > div', { hasText: '会場B' }).getByRole('button', { name: '🔀 切替' });
    await venueBConnectBtn.click();

    const cancelledConnectCalls = await page.evaluate(() =>
      window.__TAURI_INVOKED__.filter((c) => c.cmd === 'connect_remote_stage_venue')
    );
    expect(cancelledConnectCalls.length).toBe(0);

    // 4. 確認ダイアログを OK すると connect_remote_stage_venue が会場B・ひと言・単体非表示指定付きで呼ばれること
    page.once('dialog', async (dialog) => {
      expect(dialog.type()).toBe('confirm');
      await dialog.accept();
    });
    await venueBConnectBtn.click();

    const confirmedCall = await page.evaluate(() =>
      window.__TAURI_INVOKED__.find((c) => c.cmd === 'connect_remote_stage_venue' && c.args?.venueId === 'venue_b')
    );
    expect(confirmedCall).toBeTruthy();
    expect(confirmedCall.args.joinMessage).toBe('見学からお願いします');
    expect(confirmedCall.args.hideSingleMascot).toBe(true);
    await expect(page.locator('#stage-push-status-badge')).toContainText('承認待ち');
  });
});
