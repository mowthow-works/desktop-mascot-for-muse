// settings.js - Desktop Mascot for PersonalAI 設定画面コントローラー

const invoke = window.__TAURI__ ? window.__TAURI__.core.invoke : async (cmd, args) => {
  console.log(`[Mock Settings Invoke] ${cmd}`, args);
  if (cmd === 'get_plugin_configs') {
    if (cmd === 'get_mcp_status' || cmd === 'update_mcp_config' || cmd === 'regenerate_mcp_token') {
      return {
        enabled: !!args?.enabled,
        running: !!args?.enabled,
        port: Number(args?.port) || 18765,
        endpoint_url: `http://127.0.0.1:${Number(args?.port) || 18765}/mcp`,
        auth_token: cmd === 'regenerate_mcp_token' ? 'mock_regenerated_token_0123456789' : 'mock_token_0123456789',
        last_error: null,
        active_job_id: null
      };
    }
    return {
      setting: {
        idle_threshold_sec: 180,
        action_interval_sec: 180,
        default_duration_sec: 30,
        bubble_display_duration_sec: 30,
        touch_reaction_duration_sec: 8,
        avatar_name: "ラッキー"
      },
      quotes: {
        touch_reactions: [
          "はーい！呼んだ？",
          "なになに〜？",
          "ここにいるよ！",
          "がんばろうね！"
        ],
        default_idle_quotes: [
          "いつでも呼んでね！",
          "今日もいい天気だね〜",
          "お茶でも飲んで一息つこう！"
        ],
        videos: {
          "eating.mp4": {
            enabled: true,
            duration_sec: 20,
            weight: 2,
            quotes: [
              "もぐもぐ…たい焼き、甘くておいしい〜！",
              "ちょっとおやつタイムにするね♪"
            ]
          },
          "makeup.mp4": {
            enabled: true,
            duration_sec: 20,
            weight: 1,
            quotes: [
              "ちょっと身だしなみチェック中…♪",
              "よし、今日もバッチリかな！"
            ]
          },
          "sleeping.mp4": {
            enabled: true,
            duration_sec: 40,
            weight: 1,
            quotes: [
              "すやぁ…ちょっとだけうたた寝…",
              "ふぁ〜…少し眠くなってきちゃった…zzZ"
            ]
          },
          "smartphone.mp4": {
            enabled: true,
            duration_sec: 20,
            weight: 3,
            quotes: [
              "スマホでちょっとトレンドチェック中〜",
              "ふむふむ、面白いニュース見つけたよ！"
            ]
          }
        }
      }
    };
  }
  if (cmd === 'get_gadget_config') {
    return {
      mascot_scale: 'standard',
      update_notify_enabled: true
    };
  }
  if (cmd === 'get_lipsync_status') {
    return {
      has_close: false,
      has_small: false,
      has_mid: false,
      has_open: false,
      has_blink: false,
      has_eye_half: false,
      has_eye_close: false,
      has_mouth_small: false,
      has_mouth_mid: false,
      has_mouth_open: false,
      ready_mode: 'incomplete'
    };
  }
  if (cmd === 'get_lipsync_pack') {
    return {
      ready_mode: 'incomplete',
      close: null,
      small: null,
      mid: null,
      open: null,
      blink: null,
      eye_half: null,
      eye_close: null,
      mouth_small: null,
      mouth_mid: null,
      mouth_open: null
    };
  }
  if (cmd === 'get_avatar_dir_info') {
    return {
      provider_key: 'muse',
      provider_display_name: 'Muse',
      avatars_dir: 'C:\\Users\\mock\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars',
      plugin_dir: 'C:\\Users\\mock\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars\\plugin',
      lipsync_dir: 'C:\\Users\\mock\\AppData\\Local\\works.mowthow.muse.gadgets\\avatars\\lipsync',
      legacy_fallback_dir: null,
      legacy_fallback_has_videos: false
    };
  }
  if (cmd === 'get_speech_cpp_environment') {
    return {
      binary_installed: false,
      binary_path: null,
      binary_version: null,
      pinned_version: '0.17.0',
      vulkan_available: true,
      devices: [],
      recommended_device: null,
      fetched_models: [],
      voices: [],
      voices_dir: 'C:\\Users\\mock\\AppData\\Local\\works.mowthow.desktop-mascot\\voices',
      legacy_voices: [],
      host_running: false,
      host_status: null,
      protocol_mismatch_error: null,
      vulkan_warning: null
    };
  }
  return true;
};

// 状態保持
let activeProviderInfo = {
  key: 'muse',
  display_name: 'Muse',
  window_title: 'Desktop Mascot for PersonalAI (Muse)',
  settings_window_title: 'Desktop Mascot for PersonalAI (Muse) - 設定',
  default_avatar_name: 'ラッキー',
  default_session_url: 'https://muse.ai/?__pwa=1',
  default_hotkey: 'Ctrl+Shift+M',
  default_mcp_port: 18765,
  mcp_server_name: 'desktop-mascot-for-muse',
  mcp_tool_prefix: 'muse',
  capabilities: {
    supports_usage_limit: true,
    supports_model_name_badge: false,
    syncs_avatar_name_from_session: true,
    supports_remote_avatar_video: true,
    supports_custom_session_url: false,
    supports_live_quotes: true
  }
};
let currentSetting = {};
let currentQuotes = {
  touch_reactions: [],
  default_idle_quotes: [],
  videos: {}
};

// DOM要素
const tabs = document.querySelectorAll('.tab-btn');
const tabPanes = document.querySelectorAll('.tab-pane');

const settingsHeaderTitle = document.getElementById('settings-header-title');
const inputAvatarName = document.getElementById('input-avatar-name');
const inputAvatarNameManual = document.getElementById('input-avatar-name-manual');
const inputDefaultSessionUrl = document.getElementById('input-default-session-url');
const btnFillCurrentSessionUrl = document.getElementById('btn-fill-current-session-url');
const mcpPortHint = document.getElementById('mcp-port-hint');
const inputIdleThreshold = document.getElementById('input-idle-threshold');
const inputActionInterval = document.getElementById('input-action-interval');
const inputDefaultDuration = document.getElementById('input-default-duration');
const inputBubbleDuration = document.getElementById('input-bubble-duration');
const inputTouchDuration = document.getElementById('input-touch-duration');

const toggleSoundEnabled = document.getElementById('toggle-sound-enabled');
const inputSoundVolume = document.getElementById('input-sound-volume');
const soundVolumeDisplay = document.getElementById('sound-volume-display');
const btnTestSound = document.getElementById('btn-test-sound');
const toggleTtsEnabled = document.getElementById('toggle-tts-enabled');
const inputTtsEndpointUrl = document.getElementById('input-tts-endpoint-url');
const inputTtsVoice = document.getElementById('input-tts-voice');
const inputTtsCaption = document.getElementById('input-tts-caption');
const inputTtsSpeaker = document.getElementById('input-tts-speaker');
const inputTtsTimeout = document.getElementById('input-tts-timeout');
const inputTtsVolume = document.getElementById('input-tts-volume');
const toggleTtsCoordination = document.getElementById('toggle-tts-coordination');
const toggleMonologueCooldown = document.getElementById('toggle-monologue-cooldown');
const ttsVolumeDisplay = document.getElementById('tts-volume-display');
const inputTtsEmotionIntensity = document.getElementById('input-tts-emotion-intensity');
const ttsEmotionIntensityDisplay = document.getElementById('tts-emotion-intensity-display');
const toggleTtsEmotionMarks = document.getElementById('toggle-tts-emotion-marks');
const emotionPreviewButtonsWrap = document.getElementById('emotion-preview-buttons');
const btnTestTts = document.getElementById('btn-test-tts');
const btnRedetectTtsBridge = document.getElementById('btn-redetect-tts-bridge');
const btnTestTtsHealth = document.getElementById('btn-test-tts-health');
const btnOpenTtsDownload = document.getElementById('btn-open-tts-download');
const ttsBridgeStatusPill = document.getElementById('tts-bridge-status-pill');
const ttsTestResultEl = document.getElementById('tts-test-result');
const ttsBridgeGuideBox = document.getElementById('tts-bridge-guide-box');
const ttsBridgeGuideText = document.getElementById('tts-bridge-guide-text');
const ttsInstallGuide = document.getElementById('tts-install-guide');
const ttsEngineRadios = document.querySelectorAll('input[name="tts-engine"]');
const speechCppPanel = document.getElementById('speech-cpp-panel');
const speechCppProtocolWarning = document.getElementById('speech-cpp-protocol-warning');
const speechCppProtocolWarningText = document.getElementById('speech-cpp-protocol-warning-text');
const speechCppVulkanWarning = document.getElementById('speech-cpp-vulkan-warning');
const speechCppVulkanWarningText = document.getElementById('speech-cpp-vulkan-warning-text');
const speechCppVramWarning = document.getElementById('speech-cpp-vram-warning');
const speechCppVramWarningText = document.getElementById('speech-cpp-vram-warning-text');
const btnSwitchToExternalBridge = document.getElementById('btn-switch-to-external-bridge');
const speechCppEnvSummary = document.getElementById('speech-cpp-env-summary');
const selectSpeechModel = document.getElementById('select-speech-model');
const selectSpeechDevice = document.getElementById('select-speech-device');
const speechDeviceHint = document.getElementById('speech-device-hint');
const btnSetupSpeechCpp = document.getElementById('btn-setup-speech-cpp');
const btnCancelSpeechSetup = document.getElementById('btn-cancel-speech-setup');
const speechSetupProgressWrap = document.getElementById('speech-setup-progress-wrap');
const speechSetupProgressBar = document.getElementById('speech-setup-progress-bar');
const speechSetupProgressText = document.getElementById('speech-setup-progress-text');
const selectSpeechVoicePreset = document.getElementById('select-speech-voice-preset');
const speechVoiceNoneWarning = document.getElementById('speech-voice-none-warning');
const btnImportLegacyVoices = document.getElementById('btn-import-legacy-voices');
const btnUploadSpeechVoice = document.getElementById('btn-upload-speech-voice');
const inputSpeechVoiceFile = document.getElementById('input-speech-voice-file');
const btnOpenSpeechVoicesDir = document.getElementById('btn-open-speech-voices-dir');
const voiceCreatorDetails = document.getElementById('voice-creator-details');
const voiceDesignModelSummary = document.getElementById('voice-design-model-summary');
const btnSetupVoiceDesignModel = document.getElementById('btn-setup-voice-design-model');
const btnCancelVoiceDesignSetup = document.getElementById('btn-cancel-voice-design-setup');
const btnRemoveVoiceDesignModel = document.getElementById('btn-remove-voice-design-model');
const voiceDesignRemoveNote = document.getElementById('voice-design-remove-note');
const voiceDesignProgressWrap = document.getElementById('voice-design-progress-wrap');
const voiceDesignProgressBar = document.getElementById('voice-design-progress-bar');
const voiceDesignProgressText = document.getElementById('voice-design-progress-text');
const inputVoiceCreatorVoiceCaption = document.getElementById('input-voice-creator-voice-caption');
const inputVoiceCreatorInstructions = document.getElementById('input-voice-creator-instructions');
const inputVoiceCreatorMaterial = document.getElementById('input-voice-creator-material');
const selectVoiceCreatorTakeCount = document.getElementById('select-voice-creator-take-count');
const btnVoiceCreatorGenerate = document.getElementById('btn-voice-creator-generate');
const btnVoiceCreatorCancel = document.getElementById('btn-voice-creator-cancel');
const voiceCreatorStatus = document.getElementById('voice-creator-status');
const voiceCreatorTakeRows = Array.from(document.querySelectorAll('.voice-creator-take'));
const inputVoiceCreatorName = document.getElementById('input-voice-creator-name');
const checkVoiceCreatorApplyInstructions = document.getElementById('check-voice-creator-apply-instructions');
const btnVoiceCreatorSave = document.getElementById('btn-voice-creator-save');
const voiceCreatorVoiceChips = document.getElementById('voice-creator-voice-chips');
const voiceCreatorStyleChips = document.getElementById('voice-creator-style-chips');
const ttsExternalUrlGroup = document.getElementById('tts-external-url-group');
const ttsExternalSpeakerGroup = document.getElementById('tts-external-speaker-group');
const ttsExternalTestActions = document.getElementById('tts-external-test-actions');
const labelTtsCaption = document.getElementById('label-tts-caption');
const hintTtsCaption = document.getElementById('hint-tts-caption');
const toggleSttEnabled = document.getElementById('toggle-stt-enabled');
const toggleSttAutoSend = document.getElementById('toggle-stt-auto-send');
const toggleSttSilenceAutoStop = document.getElementById('toggle-stt-silence-auto-stop');
const selectSttRecordingMode = document.getElementById('select-stt-recording-mode');
const inputSttPttKey = document.getElementById('input-stt-ptt-key');
const btnCaptureSttPttKey = document.getElementById('btn-capture-stt-ptt-key');
const btnResetSttPttKey = document.getElementById('btn-reset-stt-ptt-key');
const inputSttEndpointUrl = document.getElementById('input-stt-endpoint-url');
const inputSttTimeout = document.getElementById('input-stt-timeout');
const btnTestSttHealth = document.getElementById('btn-test-stt-health');
const btnTestSttRecognize = document.getElementById('btn-test-stt-recognize');
const btnRedetectSttBridge = document.getElementById('btn-redetect-stt-bridge');
const btnOpenSttDownload = document.getElementById('btn-open-stt-download');
const sttBridgeStatusPill = document.getElementById('stt-bridge-status-pill');
const sttTestResultEl = document.getElementById('stt-test-result');
const sttBridgeGuideBox = document.getElementById('stt-bridge-guide-box');
const sttBridgeGuideText = document.getElementById('stt-bridge-guide-text');
const sttInstallGuide = document.getElementById('stt-install-guide');
const toggleUpdateNotifyEnabled = document.getElementById('toggle-update-notify-enabled');
const toggleMcpEnabled = document.getElementById('toggle-mcp-enabled');
const toggleStageBridgeEnabled = document.getElementById('toggle-stage-bridge-enabled');
const btnExportStageManifest = document.getElementById('btn-export-stage-manifest');
const btnRevokeStageDropApprovals = document.getElementById('btn-revoke-stage-drop-approvals');
const stagePushStatusBadge = document.getElementById('stage-push-status-badge');
const stagePushStatusDetail = document.getElementById('stage-push-status-detail');
const stageVenueJoinMessage = document.getElementById('stage-venue-join-message');
const stageVenueHideMascot = document.getElementById('stage-venue-hide-mascot');
const btnStagePushLeave = document.getElementById('btn-stage-push-leave');
const btnStagePushReapply = document.getElementById('btn-stage-push-reapply');
const stageVenuesListEl = document.getElementById('stage-venues-list');
const stageVenueFormDetails = document.getElementById('stage-venue-form-details');
const stageVenueInvitePaste = document.getElementById('stage-venue-invite-paste');
const btnStageParseInvite = document.getElementById('btn-stage-parse-invite');
const stageVenueEditId = document.getElementById('stage-venue-edit-id');
const stageVenueNameInput = document.getElementById('stage-venue-name-input');
const stageVenueUrlInput = document.getElementById('stage-venue-url-input');
const stageVenueTokenInput = document.getElementById('stage-venue-token-input');
const btnStageVenueSave = document.getElementById('btn-stage-venue-save');
const btnStageVenueReset = document.getElementById('btn-stage-venue-reset');
const inputMcpPort = document.getElementById('input-mcp-port');
const inputMcpToken = document.getElementById('input-mcp-token');
const btnRegenerateMcpToken = document.getElementById('btn-regenerate-mcp-token');
const btnCopyMcpSnippet = document.getElementById('btn-copy-mcp-snippet');
const mcpConfigSnippetEl = document.getElementById('mcp-config-snippet');
const mcpStatusBadgeEl = document.getElementById('mcp-status-badge');
const mcpEndpointDisplayEl = document.getElementById('mcp-endpoint-display');
const mcpErrorDisplayEl = document.getElementById('mcp-error-display');
const btnForceResumeChallenge = document.getElementById('btn-force-resume-challenge');
const challengeGateStatusText = document.getElementById('challenge-gate-status-text');

const scaleRadios = document.querySelectorAll('input[name="mascot-scale"]');

const touchQuotesListEl = document.getElementById('touch-quotes-list');
const btnAddTouchQuote = document.getElementById('btn-add-touch-quote');
const idleQuotesListEl = document.getElementById('idle-quotes-list');
const btnAddIdleQuote = document.getElementById('btn-add-idle-quote');

const morningQuotesListEl = document.getElementById('morning-quotes-list');
const btnAddMorningQuote = document.getElementById('btn-add-morning-quote');
const afternoonQuotesListEl = document.getElementById('afternoon-quotes-list');
const btnAddAfternoonQuote = document.getElementById('btn-add-afternoon-quote');
const eveningQuotesListEl = document.getElementById('evening-quotes-list');
const btnAddEveningQuote = document.getElementById('btn-add-evening-quote');
const nightQuotesListEl = document.getElementById('night-quotes-list');
const btnAddNightQuote = document.getElementById('btn-add-night-quote');

// ライブつぶやき生成（ウェイク方式）要素 (Issue #37)
const liveQuotesEnabled = document.getElementById('live-quotes-enabled');
const liveQuotesTargetRadios = document.querySelectorAll('input[name="live-quotes-target-mode"]');
const liveQuotesCustomUrlGroup = document.getElementById('live-quotes-custom-url-group');
const liveQuotesCustomUrl = document.getElementById('live-quotes-custom-url');
const btnFillCurrentChatUrl = document.getElementById('btn-fill-current-chat-url');
const liveQuotesBatchCount = document.getElementById('live-quotes-batch-count');
const liveQuotesMinInterval = document.getElementById('live-quotes-min-interval');
const liveQuotesDailyLimit = document.getElementById('live-quotes-daily-limit');
const liveQuotesQuietStart = document.getElementById('live-quotes-quiet-start');
const liveQuotesQuietEnd = document.getElementById('live-quotes-quiet-end');

function updateLiveQuotesCustomUrlVisibility() {
  const checked = document.querySelector('input[name="live-quotes-target-mode"]:checked');
  const isCustom = checked && checked.value === 'custom';
  if (liveQuotesCustomUrlGroup) {
    liveQuotesCustomUrlGroup.style.display = isCustom ? 'flex' : 'none';
  }
}

liveQuotesTargetRadios.forEach(radio => {
  radio.addEventListener('change', updateLiveQuotesCustomUrlVisibility);
});

if (btnFillCurrentChatUrl) {
  btnFillCurrentChatUrl.addEventListener('click', async () => {
    try {
      btnFillCurrentChatUrl.disabled = true;
      btnFillCurrentChatUrl.textContent = '取得中...';
      const status = await invoke('get_session_status');
      if (status && status.url && (status.url.startsWith('http://') || status.url.startsWith('https://'))) {
        if (liveQuotesCustomUrl) {
          liveQuotesCustomUrl.value = status.url;
        }
        showStatus('現在開いているチャットURLを反映しました', 'success');
      } else {
        showStatus('有効なチャットURLを取得できませんでした（セッションでチャットを開いてから再試行してください）', 'error');
      }
    } catch (err) {
      console.error('Failed to get session status:', err);
      showStatus('URLの取得に失敗しました: ' + (err?.message || err), 'error');
    } finally {
      btnFillCurrentChatUrl.disabled = false;
      btnFillCurrentChatUrl.textContent = '📍 今開いているチャットを登録';
    }
  });
}

const videoSettingsList = document.getElementById('video-settings-list');
const btnAddVideo = document.getElementById('btn-add-video');
const btnOpenAvatarsDir = document.getElementById('btn-open-avatars-dir');
const btnOpenPluginDir = document.getElementById('btn-open-plugin-dir');
const avatarFoldersProfileBadge = document.getElementById('avatar-folders-profile-badge');
const avatarsDirPathEl = document.getElementById('avatars-dir-path');
const pluginDirPathEl = document.getElementById('plugin-dir-path');
const legacyFallbackDirNotice = document.getElementById('legacy-fallback-dir-notice');
const legacyFallbackDirPathEl = document.getElementById('legacy-fallback-dir-path');
const btnResetDefaults = document.getElementById('btn-reset-defaults');

// リップシンク基準画像（close.png）作成要素 (Issue #79)
const lipsyncSourceSelect = document.getElementById('lipsync-source-video');
const lipsyncPreviewVideo = document.getElementById('lipsync-preview-video');
const lipsyncPreviewEmpty = document.getElementById('lipsync-preview-empty');
const btnLipsyncPlayToggle = document.getElementById('btn-lipsync-play-toggle');
const lipsyncSeekSlider = document.getElementById('lipsync-seek-slider');
const lipsyncTimeDisplay = document.getElementById('lipsync-time-display');
const btnExportLipsyncClose = document.getElementById('btn-export-lipsync-close');
const btnCopyLipsyncPrompt = document.getElementById('btn-copy-lipsync-prompt');
const btnImportLipsyncGrid = document.getElementById('btn-import-lipsync-grid');
const lipsyncGridFileInput = document.getElementById('lipsync-grid-file-input');
const btnOpenLipsyncDir = document.getElementById('btn-open-lipsync-dir');
const lipsyncReadySummary = document.getElementById('lipsync-ready-summary');
const lipsyncStatusBadges = document.getElementById('lipsync-status-badges');

const LIPSYNC_AI_PROMPT = [
  '添付したキャラクター画像を編集して、口の開き具合だけを「小さく開けた形（い）」に変えてください。',
  '口の中心位置と横幅は元のまま変えず、縦の開きだけを変えてください。',
  '口元以外は一切変更しないでください：顔の位置と大きさ、頭の角度、目・鼻・輪郭、髪型、服装、背景、画角はすべて元の画像のままにしてください。'
].join('\n');

let lipsyncVideoMap = new Map();
let lipsyncActiveBlobUrl = null;

const btnCancel = document.getElementById('btn-cancel');
const btnSave = document.getElementById('btn-save');
const statusMessage = document.getElementById('status-message');

// タブ切り替え制御
tabs.forEach(tab => {
  tab.addEventListener('click', () => {
    tabs.forEach(t => t.classList.remove('active'));
    tabPanes.forEach(p => p.classList.remove('active'));

    tab.classList.add('active');
    const targetId = tab.getAttribute('data-tab');
    const pane = document.getElementById(targetId);
    if (pane) pane.classList.add('active');
  });
});

// ステータスメッセージ表示
function showStatus(text, type = 'success', durationMs = 3000) {
  statusMessage.textContent = text;
  statusMessage.className = `status-message ${type}`;
  setTimeout(() => {
    if (statusMessage.textContent === text) {
      statusMessage.textContent = '';
      statusMessage.className = 'status-message';
    }
  }, durationMs);
}

// 汎用文字列セリフリストのレンダリング
function renderSimpleQuotesList(containerEl, quoteArray, emptyPlaceholder) {
  if (!containerEl) return;
  containerEl.innerHTML = '';

  if (!quoteArray || quoteArray.length === 0) {
    containerEl.innerHTML = `<p class="form-hint" style="padding: 6px 0;">${emptyPlaceholder}</p>`;
    return;
  }

  quoteArray.forEach((text, idx) => {
    const row = document.createElement('div');
    row.className = 'quote-row';
    row.innerHTML = `
      <input type="text" value="${(text || '').replace(/"/g, '&quot;')}" placeholder="セリフを入力...">
      <button class="btn-icon-del btn-del" title="削除">×</button>
    `;

    row.querySelector('input').addEventListener('input', (e) => {
      quoteArray[idx] = e.target.value;
    });

    row.querySelector('.btn-del').addEventListener('click', () => {
      quoteArray.splice(idx, 1);
      renderSimpleQuotesList(containerEl, quoteArray, emptyPlaceholder);
    });

    containerEl.appendChild(row);
  });
}

// プラグイン動画カードのレンダリング
function renderVideoList() {
  if (!videoSettingsList) return;
  videoSettingsList.innerHTML = '';

  const videosObj = currentQuotes.videos || {};
  const entries = Object.entries(videosObj);
  if (entries.length === 0) {
    videoSettingsList.innerHTML = '<p class="form-hint" style="padding: 16px; text-align: center;">登録されている放置動画プラグインはありません。</p>';
    return;
  }

  entries.forEach(([videoName, config]) => {
    const card = document.createElement('div');
    card.className = 'video-card';

    const isEnabled = config.enabled !== false;
    const duration = config.duration_sec ?? 30;
    const weight = config.weight ?? 10;
    if (!Array.isArray(config.quotes)) {
      config.quotes = [];
    }

    card.innerHTML = `
      <div class="video-card-header">
        <div class="video-title-area">
          <label class="toggle-switch">
            <input type="checkbox" class="video-enabled-toggle" ${isEnabled ? 'checked' : ''}>
            <span class="slider"></span>
          </label>
          <span class="video-name">${videoName}</span>
        </div>
        <button class="btn-icon-del btn-del-video" title="この動画設定を削除">🗑️</button>
      </div>

      <div class="video-card-meta">
        <div class="meta-field">
          <label>再生時間 (秒):</label>
          <input type="number" class="video-duration-input" min="5" max="300" value="${duration}">
        </div>
        <div class="meta-field">
          <label>出現ウェイト (比率):</label>
          <input type="number" class="video-weight-input" min="1" max="100" value="${weight}">
        </div>
      </div>

      <div class="quotes-section">
        <div class="quotes-header">
          <span>専用セリフ一覧 (${config.quotes.length}件):</span>
        </div>
        <div class="quotes-list"></div>
        <button class="btn-add-quote">＋ 専用セリフを追加</button>
      </div>
    `;

    // セリフ一覧のレンダリング
    const quotesListEl = card.querySelector('.quotes-list');
    renderSimpleQuotesList(quotesListEl, config.quotes, '専用セリフはありません（無言または標準セリフ再生）');

    // セリフ追加ボタン
    card.querySelector('.btn-add-quote').addEventListener('click', () => {
      config.quotes.push('新しいセリフ');
      renderVideoList();
    });

    // 有効/無効トグル
    card.querySelector('.video-enabled-toggle').addEventListener('change', (e) => {
      config.enabled = e.target.checked;
    });

    // 再生時間
    card.querySelector('.video-duration-input').addEventListener('change', (e) => {
      config.duration_sec = parseInt(e.target.value, 10) || 30;
    });

    // ウェイト
    card.querySelector('.video-weight-input').addEventListener('change', (e) => {
      config.weight = parseInt(e.target.value, 10) || 10;
    });

    // 動画設定削除
    card.querySelector('.btn-del-video').addEventListener('click', () => {
      if (confirm(`動画設定「${videoName}」を削除してもよろしいですか？`)) {
        delete videosObj[videoName];
        renderVideoList();
      }
    });

    videoSettingsList.appendChild(card);
  });
}

// 全セクションの再描画
function renderAllQuotes() {
  renderSimpleQuotesList(touchQuotesListEl, currentQuotes.touch_reactions, 'リアクションセリフが登録されていません。');
  renderSimpleQuotesList(idleQuotesListEl, currentQuotes.default_idle_quotes, '通常つぶやきセリフが登録されていません。');
  if (currentQuotes.time_specific_quotes) {
    renderSimpleQuotesList(morningQuotesListEl, currentQuotes.time_specific_quotes.morning, '朝のセリフが登録されていません。');
    renderSimpleQuotesList(afternoonQuotesListEl, currentQuotes.time_specific_quotes.afternoon, '昼のセリフが登録されていません。');
    renderSimpleQuotesList(eveningQuotesListEl, currentQuotes.time_specific_quotes.evening, '夕方のセリフが登録されていません。');
    renderSimpleQuotesList(nightQuotesListEl, currentQuotes.time_specific_quotes.night, '深夜のセリフが登録されていません。');
  }
  renderVideoList();
}

// 設定ロード
async function loadConfigs() {
  try {
    const res = await invoke('get_plugin_configs');
    currentSetting = res.setting || {};
    const rawQuotes = res.quotes || {};
    const timeQuotes = rawQuotes.time_specific_quotes || {};

    // 構造の正規化
    currentQuotes = {
      touch_reactions: Array.isArray(rawQuotes.touch_reactions) ? rawQuotes.touch_reactions : [],
      default_idle_quotes: Array.isArray(rawQuotes.default_idle_quotes) ? rawQuotes.default_idle_quotes : [],
      time_specific_quotes: {
        morning: Array.isArray(timeQuotes.morning) ? timeQuotes.morning : [],
        afternoon: Array.isArray(timeQuotes.afternoon) ? timeQuotes.afternoon : [],
        evening: Array.isArray(timeQuotes.evening) ? timeQuotes.evening : [],
        night: Array.isArray(timeQuotes.night) ? timeQuotes.night : []
      },
      videos: (rawQuotes.videos && typeof rawQuotes.videos === 'object') ? rawQuotes.videos : {}
    };

    // タイマー・基本設定のバインド
    if (inputAvatarName) inputAvatarName.value = currentSetting.avatar_name || 'ラッキー';
    if (inputIdleThreshold) inputIdleThreshold.value = currentSetting.idle_threshold_sec ?? 180;
    if (inputActionInterval) inputActionInterval.value = currentSetting.action_interval_sec ?? 180;
    if (inputDefaultDuration) inputDefaultDuration.value = currentSetting.default_duration_sec ?? 30;
    if (inputBubbleDuration) inputBubbleDuration.value = currentSetting.bubble_display_duration_sec ?? 30;
    if (inputTouchDuration) inputTouchDuration.value = currentSetting.touch_reaction_duration_sec ?? 8;

    // 効果音設定のバインド (Issue #24)
    if (toggleSoundEnabled) toggleSoundEnabled.checked = currentSetting.sound_enabled !== false;
    const vol = currentSetting.sound_volume ?? 30;
    if (inputSoundVolume) inputSoundVolume.value = vol;
    if (soundVolumeDisplay) soundVolumeDisplay.textContent = `${vol}%`;

    // TTS 設定のバインド (Issue #72, #88, #117)
    const ttsCfg = currentSetting.tts || {};
    ttsEngineWasExplicit = ttsCfg.engine === 'speech_cpp' || ttsCfg.engine === 'external_bridge';
    const loadedEngine = ttsCfg.engine === 'speech_cpp' ? 'speech_cpp' : 'external_bridge';
    ttsEngineRadios.forEach((r) => {
      r.checked = r.value === loadedEngine;
    });
    if (selectSpeechModel) {
      selectSpeechModel.value =
        ttsCfg.speech_model === 'irodori-tts-v5-mf:f16'
          ? 'irodori-tts-v5-mf:f16'
          : 'irodori-tts-v5-mf:q8_0';
    }
    pendingSavedSpeechDevice =
      typeof ttsCfg.speech_device === 'string' && ttsCfg.speech_device.trim()
        ? ttsCfg.speech_device.trim()
        : 'auto';
    if (toggleTtsEnabled) toggleTtsEnabled.checked = ttsCfg.enabled === true;
    if (inputTtsEndpointUrl) inputTtsEndpointUrl.value = ttsCfg.endpoint_url || 'http://127.0.0.1:8080/tts';
    if (inputTtsVoice) inputTtsVoice.value = typeof ttsCfg.voice === 'string' ? ttsCfg.voice : '';
    if (inputTtsCaption) inputTtsCaption.value = typeof ttsCfg.caption === 'string' ? ttsCfg.caption : '';
    if (inputTtsSpeaker) {
      inputTtsSpeaker.value =
        ttsCfg.speaker !== null && ttsCfg.speaker !== undefined && ttsCfg.speaker !== ''
          ? String(ttsCfg.speaker)
          : '';
    }
    if (inputTtsTimeout) inputTtsTimeout.value = ttsCfg.timeout_sec ?? 30;
    const ttsVol = ttsCfg.volume ?? 80;
    if (inputTtsVolume) inputTtsVolume.value = ttsVol;
    if (ttsVolumeDisplay) ttsVolumeDisplay.textContent = `${ttsVol}%`;
    const emoInt =
      typeof ttsCfg.emotion_expression_intensity === 'number'
        ? Math.max(0, Math.min(100, Math.round(ttsCfg.emotion_expression_intensity)))
        : 100;
    if (inputTtsEmotionIntensity) inputTtsEmotionIntensity.value = emoInt;
    if (ttsEmotionIntensityDisplay) {
      ttsEmotionIntensityDisplay.textContent = emoInt === 0 ? '0% (OFF)' : `${emoInt}%`;
    }
    if (toggleTtsEmotionMarks) {
      toggleTtsEmotionMarks.checked = ttsCfg.emotion_marks_enabled !== false;
    }
    if (toggleTtsCoordination) toggleTtsCoordination.checked = ttsCfg.coordination_enabled !== false;
    if (toggleMonologueCooldown) toggleMonologueCooldown.checked = currentSetting.monologue_cooldown_enabled !== false;
    updateTtsEngineUiVisibility();

    // プロバイダ capability に基づく設定カードの表示切替 (Stage 2 / Stage 3)
    try {
      const pInfo = await invoke('get_provider_info');
      if (pInfo && typeof pInfo === 'object' && pInfo.key) {
        activeProviderInfo = {
          ...activeProviderInfo,
          ...pInfo,
          capabilities: {
            ...activeProviderInfo.capabilities,
            ...(pInfo.capabilities || {})
          }
        };
      }
    } catch (_) {}
    if (activeProviderInfo.settings_window_title) {
      document.title = activeProviderInfo.settings_window_title;
    }
    if (settingsHeaderTitle && activeProviderInfo.display_name) {
      settingsHeaderTitle.textContent = `Desktop Mascot for ${activeProviderInfo.display_name} 設定`;
    }
    const ttsReadingHint = document.getElementById('tts-reading-hint');
    if (ttsReadingHint && activeProviderInfo.display_name) {
      ttsReadingHint.textContent = `ひとりごと・タッチ反応・${activeProviderInfo.display_name}返信を文単位で読み上げます（コード・URL・1000文字超は除外）`;
    }
    const mcpCardDesc = document.getElementById('mcp-card-desc');
    if (mcpCardDesc && activeProviderInfo.display_name) {
      mcpCardDesc.textContent = `Antigravity などの外部 MCP クライアントから、ログイン済み ${activeProviderInfo.display_name} チャットへ直接メッセージ送信・返信取得を行えるローカル HTTP サーバーを内蔵します（127.0.0.1 固定・Bearer 認証必須）。アカウント安全のため、MCP 送信には共通レート上限（最小 10 秒間隔 / 最大 3 件/分 / 最大 30 件/時）が自動適用されます。`;
    }
    if (mcpPortHint && activeProviderInfo.default_mcp_port) {
      mcpPortHint.textContent = `既定は ${activeProviderInfo.default_mcp_port} です。他アプリと競合する場合は変更してください。`;
    }
    if (activeProviderInfo.capabilities) {
      document.querySelectorAll('[data-capability]').forEach((el) => {
        const capKey = el.getAttribute('data-capability');
        if (capKey && Object.prototype.hasOwnProperty.call(activeProviderInfo.capabilities, capKey)) {
          el.style.display = activeProviderInfo.capabilities[capKey] ? '' : 'none';
        }
      });
      document.querySelectorAll('[data-capability-not]').forEach((el) => {
        const capKey = el.getAttribute('data-capability-not');
        if (capKey && Object.prototype.hasOwnProperty.call(activeProviderInfo.capabilities, capKey)) {
          el.style.display = activeProviderInfo.capabilities[capKey] ? 'none' : '';
        }
      });
    }
    // 設定画面を開いたときに現在選択中エンジンの自動検出を実行（常時ポーリングはしない）
    refreshActiveTtsStatus({ silent: true });

    // 外部 STT ブリッジ音声入力設定のバインド (Issue #84, #88)
    const sttCfg = currentSetting.stt || {};
    if (toggleSttEnabled) toggleSttEnabled.checked = sttCfg.enabled === true;
    if (toggleSttAutoSend) toggleSttAutoSend.checked = sttCfg.auto_send === true;
    if (toggleSttSilenceAutoStop) toggleSttSilenceAutoStop.checked = sttCfg.silence_auto_stop === true;
    if (selectSttRecordingMode) selectSttRecordingMode.value = sttCfg.recording_mode === 'ptt' ? 'ptt' : 'toggle';
    setSttPttKeyValue(sttCfg.ptt_key || 'ControlRight');
    if (inputSttEndpointUrl) inputSttEndpointUrl.value = sttCfg.endpoint_url || 'http://127.0.0.1:8081';
    if (inputSttTimeout) inputSttTimeout.value = sttCfg.timeout_sec ?? 30;
    // 設定画面を開いたときに自動検出を実行（常時ポーリングはしない）
    runSttHealthCheck({ silent: true, maxOfflineRetries: 1, maxStartingRetries: 6 });

    // ライブつぶやき生成（ウェイク方式）のバインド (Issue #37)
    const lq = currentSetting.live_quotes || {};
    if (liveQuotesEnabled) liveQuotesEnabled.checked = lq.enabled === true;
    const targetMode = lq.target_mode === 'custom' ? 'custom' : 'main';
    const targetModeRadio = document.querySelector(`input[name="live-quotes-target-mode"][value="${targetMode}"]`);
    if (targetModeRadio) targetModeRadio.checked = true;
    updateLiveQuotesCustomUrlVisibility();
    if (liveQuotesCustomUrl) liveQuotesCustomUrl.value = lq.custom_chat_url || '';
    if (liveQuotesBatchCount) liveQuotesBatchCount.value = lq.batch_count ?? 4;
    if (liveQuotesMinInterval) liveQuotesMinInterval.value = lq.min_interval_min ?? 60;
    if (liveQuotesDailyLimit) liveQuotesDailyLimit.value = lq.daily_limit ?? 6;
    if (liveQuotesQuietStart) liveQuotesQuietStart.value = lq.quiet_hours_start || '22:00';
    if (liveQuotesQuietEnd) liveQuotesQuietEnd.value = lq.quiet_hours_end || '07:00';

    // マスコット表示サイズ（スケール）・アップデート通知設定のバインド (Issue #25, #70)
    try {
      const gConfig = await invoke('get_gadget_config');
      if (gConfig) {
        if (inputAvatarNameManual) {
          inputAvatarNameManual.value = (gConfig.avatar_name || activeProviderInfo.default_avatar_name || 'Gemini').trim();
        }
        if (inputDefaultSessionUrl) {
          inputDefaultSessionUrl.value = typeof gConfig.default_session_url === 'string' ? gConfig.default_session_url : '';
        }
        if (gConfig.mascot_scale) {
          const targetRadio = document.querySelector(`input[name="mascot-scale"][value="${gConfig.mascot_scale}"]`);
          if (targetRadio) targetRadio.checked = true;
        }
        if (toggleUpdateNotifyEnabled) {
          toggleUpdateNotifyEnabled.checked = gConfig.update_notify_enabled !== false;
        }
      }
    } catch (_) {}

    await refreshMcpStatus();

    renderAllQuotes();
  } catch (err) {
    console.error('Failed to load configs:', err);
    showStatus('設定の読み込みに失敗しました', 'error');
  }
}

// リアクションセリフ追加ボタン
if (btnAddTouchQuote) {
  btnAddTouchQuote.addEventListener('click', () => {
    currentQuotes.touch_reactions.push('呼んだ？');
    renderSimpleQuotesList(touchQuotesListEl, currentQuotes.touch_reactions, 'リアクションセリフが登録されていません。');
  });
}

// 通常つぶやき追加ボタン
if (btnAddIdleQuote) {
  btnAddIdleQuote.addEventListener('click', () => {
    currentQuotes.default_idle_quotes.push('今日もがんばろうね！');
    renderSimpleQuotesList(idleQuotesListEl, currentQuotes.default_idle_quotes, '通常つぶやきセリフが登録されていません。');
  });
}

// 時間帯別つぶやき追加ボタン
if (btnAddMorningQuote) {
  btnAddMorningQuote.addEventListener('click', () => {
    if (!currentQuotes.time_specific_quotes) currentQuotes.time_specific_quotes = { morning: [], afternoon: [], evening: [], night: [] };
    currentQuotes.time_specific_quotes.morning.push('おはよう！今日も一日がんばろうね！');
    renderSimpleQuotesList(morningQuotesListEl, currentQuotes.time_specific_quotes.morning, '朝のセリフが登録されていません。');
  });
}

if (btnAddAfternoonQuote) {
  btnAddAfternoonQuote.addEventListener('click', () => {
    if (!currentQuotes.time_specific_quotes) currentQuotes.time_specific_quotes = { morning: [], afternoon: [], evening: [], night: [] };
    currentQuotes.time_specific_quotes.afternoon.push('こんにちは！お昼からもファイトだよ！');
    renderSimpleQuotesList(afternoonQuotesListEl, currentQuotes.time_specific_quotes.afternoon, '昼のセリフが登録されていません。');
  });
}

if (btnAddEveningQuote) {
  btnAddEveningQuote.addEventListener('click', () => {
    if (!currentQuotes.time_specific_quotes) currentQuotes.time_specific_quotes = { morning: [], afternoon: [], evening: [], night: [] };
    currentQuotes.time_specific_quotes.evening.push('今日も一日お疲れさま！よくがんばったね！');
    renderSimpleQuotesList(eveningQuotesListEl, currentQuotes.time_specific_quotes.evening, '夕方のセリフが登録されていません。');
  });
}

if (btnAddNightQuote) {
  btnAddNightQuote.addEventListener('click', () => {
    if (!currentQuotes.time_specific_quotes) currentQuotes.time_specific_quotes = { morning: [], afternoon: [], evening: [], night: [] };
    currentQuotes.time_specific_quotes.night.push('夜更かししすぎないようにね！');
    renderSimpleQuotesList(nightQuotesListEl, currentQuotes.time_specific_quotes.night, '深夜のセリフが登録されていません。');
  });
}

// 新しい動画設定の追加
if (btnAddVideo) {
  btnAddVideo.addEventListener('click', () => {
    const fileName = prompt('追加する動画ファイル名を入力してください（例: dance.mp4）:');
    if (!fileName || !fileName.trim()) return;

    const cleanName = fileName.trim().toLowerCase();
    const validName = cleanName.endsWith('.mp4') ? cleanName : `${cleanName}.mp4`;

    if (!currentQuotes.videos) currentQuotes.videos = {};

    if (currentQuotes.videos[validName]) {
      alert(`「${validName}」は既に登録されています。`);
      return;
    }

    currentQuotes.videos[validName] = {
      enabled: true,
      min_idle_sec: 0,
      max_idle_sec: null,
      time_ranges: ["00:00-23:59"],
      duration_sec: 25,
      weight: 2,
      quote_probability: 1.0,
      quotes: ['新しい動画のアクションだよ！']
    };

    renderVideoList();
  });
}

// 音量スライダー変更時
if (inputSoundVolume) {
  inputSoundVolume.addEventListener('input', (e) => {
    if (soundVolumeDisplay) soundVolumeDisplay.textContent = `${e.target.value}%`;
  });
}

// テスト再生処理 (Web Audio API)
let settingsAudioCtx = null;
function playTestPreviewSound() {
  if (!settingsAudioCtx) {
    const AudioContextClass = window.AudioContext || window.webkitAudioContext;
    if (AudioContextClass) settingsAudioCtx = new AudioContextClass();
  }
  if (settingsAudioCtx && settingsAudioCtx.state === 'suspended') {
    settingsAudioCtx.resume().catch(() => {});
  }
  if (!settingsAudioCtx) return;

  const isEnabled = toggleSoundEnabled ? toggleSoundEnabled.checked : true;
  if (!isEnabled) {
    showStatus('効果音が無効化されています（トグルをONにすると音が鳴ります）', 'error');
    return;
  }

  const volumeRatio = (inputSoundVolume ? parseInt(inputSoundVolume.value, 10) : 30) / 100;
  const ctx = settingsAudioCtx;
  const now = ctx.currentTime;

  // 1. ピコン♪ 通知音
  const osc1 = ctx.createOscillator();
  const gain1 = ctx.createGain();
  osc1.type = 'sine';
  osc1.frequency.setValueAtTime(1046.5, now);
  gain1.gain.setValueAtTime(volumeRatio * 0.45, now);
  gain1.gain.exponentialRampToValueAtTime(0.001, now + 0.12);
  osc1.connect(gain1);
  gain1.connect(ctx.destination);
  osc1.start(now);
  osc1.stop(now + 0.12);

  const osc2 = ctx.createOscillator();
  const gain2 = ctx.createGain();
  osc2.type = 'sine';
  osc2.frequency.setValueAtTime(1567.98, now + 0.08);
  gain2.gain.setValueAtTime(0.001, now);
  gain2.gain.setValueAtTime(volumeRatio * 0.55, now + 0.08);
  gain2.gain.exponentialRampToValueAtTime(0.0001, now + 0.35);
  osc2.connect(gain2);
  gain2.connect(ctx.destination);
  osc2.start(now + 0.08);
  osc2.stop(now + 0.35);

  // 2. カタカタカタ… 打鍵音（通知音の直後、0.38秒後に70ms間隔で7打鍵プレビュー）
  const configs = [
    { startFreq: 1400, endFreq: 480, lowFreq: 320, noiseMix: 0.08 },
    { startFreq: 1250, endFreq: 420, lowFreq: 280, noiseMix: 0.06 },
    { startFreq: 1550, endFreq: 520, lowFreq: 350, noiseMix: 0.07 },
    { startFreq: 1350, endFreq: 450, lowFreq: 300, noiseMix: 0.09 },
  ];

  for (let k = 0; k < 7; k++) {
    const keyTime = now + 0.38 + (k * 0.07);
    const duration = 0.035;
    const length = Math.floor(ctx.sampleRate * duration);
    const buf = ctx.createBuffer(1, length, ctx.sampleRate);
    const d = buf.getChannelData(0);
    const cfg = configs[k % configs.length];

    for (let j = 0; j < length; j++) {
      const t = j / ctx.sampleRate;
      const freq1 = cfg.startFreq * Math.exp(-t * 180) + cfg.endFreq;
      const attack = Math.sin(2 * Math.PI * freq1 * t) * Math.exp(-t * 150);
      const bottom = Math.sin(2 * Math.PI * cfg.lowFreq * t) * Math.exp(-t * 100);
      const noise = (Math.random() * 2 - 1) * Math.exp(-t * 260) * cfg.noiseMix;
      d[j] = (attack * 0.7 + bottom * 0.3 + noise) * (1 - t / duration);
    }
    const s = ctx.createBufferSource();
    s.buffer = buf;
    const g = ctx.createGain();
    g.gain.value = volumeRatio * 0.45;
    s.connect(g);
    g.connect(ctx.destination);
    s.start(keyTime);
  }
}

if (btnTestSound) {
  btnTestSound.addEventListener('click', playTestPreviewSound);
}

// TTS 音量スライダー変更時 (Issue #72)
if (inputTtsVolume) {
  inputTtsVolume.addEventListener('input', (e) => {
    if (ttsVolumeDisplay) ttsVolumeDisplay.textContent = `${e.target.value}%`;
  });
}
if (inputTtsEmotionIntensity) {
  inputTtsEmotionIntensity.addEventListener('input', (e) => {
    const v = parseInt(e.target.value, 10) || 0;
    if (ttsEmotionIntensityDisplay) {
      ttsEmotionIntensityDisplay.textContent = v === 0 ? '0% (OFF)' : `${v}%`;
    }
  });
}

// 案 4 Phase 1a: 6 感情ライブプレビュー（自プロバイダのみ・無音・吹き出しなし） (Issue #128)
if (emotionPreviewButtonsWrap) {
  emotionPreviewButtonsWrap.querySelectorAll('[data-emotion-preview]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const category = btn.getAttribute('data-emotion-preview') || 'neutral';
      const intensity = Math.max(0, Math.min(100, parseInt(inputTtsEmotionIntensity?.value ?? '100', 10)));
      const marksEnabled = toggleTtsEmotionMarks ? toggleTtsEmotionMarks.checked : true;
      try {
        await invoke('preview_emotion_expression', {
          category,
          durationMs: 2400,
          marksEnabled,
          intensity,
        });
      } catch (err) {
        console.warn('[Settings] preview_emotion_expression failed:', err);
      }
    });
  });
}

// TTS テスト再生 (Issue #72, #117)
let previewTtsAudio = null;
if (btnTestTts) {
  btnTestTts.addEventListener('click', async () => {
    const selectedEngine = getSelectedTtsEngine();
    const endpointUrl = (inputTtsEndpointUrl?.value || '').trim() || 'http://127.0.0.1:8080/tts';
    const timeoutSec = Math.max(2, Math.min(60, parseInt(inputTtsTimeout?.value, 10) || 30));
    const volumeRatio = Math.max(0, Math.min(100, parseInt(inputTtsVolume?.value ?? '80', 10))) / 100;

    if (previewTtsAudio) {
      try {
        previewTtsAudio.pause();
        previewTtsAudio.src = '';
      } catch (_) {}
      previewTtsAudio = null;
    }

    btnTestTts.disabled = true;
    const origText = btnTestTts.textContent;
    btnTestTts.textContent = '生成中...';
    try {
      const rawVoice = inputTtsVoice ? inputTtsVoice.value.trim() : '';
      const rawCaption = inputTtsCaption ? inputTtsCaption.value.trim() : '';
      const rawSpeakerStr = inputTtsSpeaker ? inputTtsSpeaker.value.trim() : '';
      const parsedSpeaker = rawSpeakerStr !== '' && Number.isInteger(Number(rawSpeakerStr))
        ? Number(rawSpeakerStr)
        : null;
      const synthArgs = {
        text: 'こんにちは！デスクトップマスコットからの音声テストです。',
        endpointUrl,
        timeoutSec,
        voice: rawVoice || null,
        caption: rawCaption || null,
        speaker: parsedSpeaker,
        priority: 'reply',
      };
      if (selectedEngine === 'speech_cpp') {
        synthArgs.engine = 'speech_cpp';
        synthArgs.speechModel = selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0';
        synthArgs.speechDevice = selectSpeechDevice?.value || 'auto';
      }
      const dataUrl = await invoke('synthesize_tts_audio', synthArgs);
      if (typeof dataUrl === 'string' && dataUrl.startsWith('data:audio/') && typeof Audio !== 'undefined') {
        const audio = new Audio(dataUrl);
        audio.volume = volumeRatio;
        previewTtsAudio = audio;
        audio.addEventListener('ended', () => {
          if (previewTtsAudio === audio) previewTtsAudio = null;
        });
        await audio.play();
        showStatus('TTS テスト音声を再生しました！', 'success');
      } else {
        showStatus('TTS エンジンから有効な音声データを受信できませんでした', 'error');
      }
    } catch (err) {
      console.warn('TTS test playback failed:', err);
      const errMsg = err?.message || String(err);
      if (selectedEngine === 'speech_cpp') {
        showStatus(`speech.cpp テスト再生に失敗しました: ${errMsg}`, 'error', 6000);
      } else {
        showStatus('TTS サーバーへ接続できませんでした（サーバー起動状態・URL を確認してください）', 'error', 5000);
      }
    } finally {
      btnTestTts.disabled = false;
      btnTestTts.textContent = origText;
    }
  });
}

// ==========================================
// 内蔵 speech.cpp エンジン切替・環境検出・オンデマンド導入 UI (Issue #117)
// ==========================================
let ttsEngineWasExplicit = false;
let pendingSavedSpeechDevice = 'auto';
let lastSpeechCppEnv = null;
let speechCppEnvCheckToken = 0;

function getSelectedTtsEngine() {
  const checked = document.querySelector('input[name="tts-engine"]:checked');
  return checked && checked.value === 'speech_cpp' ? 'speech_cpp' : 'external_bridge';
}

function updateSpeechVoiceNoneWarning() {
  if (!speechVoiceNoneWarning) return;
  if (getSelectedTtsEngine() !== 'speech_cpp') {
    speechVoiceNoneWarning.style.display = 'none';
    return;
  }
  const curVoice = (inputTtsVoice?.value || '').trim();
  const isUnset = curVoice === '' || curVoice.toLowerCase() === 'none';
  speechVoiceNoneWarning.style.display = isUnset ? 'block' : 'none';
}

function updateTtsEngineUiVisibility() {
  const isSpeechCpp = getSelectedTtsEngine() === 'speech_cpp';
  if (speechCppPanel) speechCppPanel.style.display = isSpeechCpp ? 'flex' : 'none';
  if (ttsExternalUrlGroup) ttsExternalUrlGroup.style.display = isSpeechCpp ? 'none' : '';
  if (ttsExternalSpeakerGroup) ttsExternalSpeakerGroup.style.display = isSpeechCpp ? 'none' : '';
  if (ttsExternalTestActions) ttsExternalTestActions.style.display = isSpeechCpp ? 'none' : '';
  if (isSpeechCpp) {
    if (ttsBridgeGuideBox) ttsBridgeGuideBox.style.display = 'none';
    if (ttsInstallGuide) ttsInstallGuide.style.display = 'none';
  }
  if (labelTtsCaption) {
    labelTtsCaption.innerHTML = isSpeechCpp
      ? '話し方の指示（Style / instructions） <span class="unit">任意</span>'
      : '声質説明文 caption（Irodori-TTS） <span class="unit">任意 / none で無効化</span>';
  }
  if (hintTtsCaption) {
    hintTtsCaption.innerHTML = isSpeechCpp
      ? '例：落ち着いた優しい声でゆっくりと（Irodori-TTS v5 の話し方スタイルとして反映されます。旧 caption 設定も引き継がれます）'
      : '空欄でブリッジ既定値を使用。<code>none</code> で caption を明示的にクリアします。';
  }
  updateSpeechVoiceNoneWarning();
}

function formatBytesGiB(bytes) {
  const n = Number(bytes) || 0;
  if (n <= 0) return '';
  return `${(n / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

function renderSpeechCppEnvironment(env, { silent = false } = {}) {
  lastSpeechCppEnv = env;
  if (getSelectedTtsEngine() !== 'speech_cpp') return;

  const selectedModel = selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0';
  const fetchedModels = Array.isArray(env?.fetched_models) ? env.fetched_models : [];
  const hasModel = fetchedModels.includes(selectedModel);
  const binReady = !!env?.binary_installed;
  const vulkanOk = env?.vulkan_available !== false;
  const protoErr = env?.protocol_mismatch_error || null;

  if (speechCppProtocolWarning && speechCppProtocolWarningText) {
    if (protoErr) {
      speechCppProtocolWarningText.textContent = `⚠️ ${protoErr}`;
      speechCppProtocolWarning.style.display = 'block';
    } else {
      speechCppProtocolWarning.style.display = 'none';
    }
  }

  if (speechCppVulkanWarning && speechCppVulkanWarningText) {
    if (env?.vulkan_warning) {
      speechCppVulkanWarningText.textContent = `⚠️ ${env.vulkan_warning}`;
      speechCppVulkanWarning.style.display = 'block';
    } else {
      speechCppVulkanWarning.style.display = 'none';
    }
  }

  const effectiveVramWarning =
    env && Object.prototype.hasOwnProperty.call(env, 'vram_warning')
      ? env.vram_warning || null
      : env?.host_status?.vram_warning || null;
  if (speechCppVramWarning && speechCppVramWarningText) {
    if (effectiveVramWarning && !env?.vulkan_warning) {
      speechCppVramWarningText.textContent = `⚠️ ${effectiveVramWarning}`;
      speechCppVramWarning.style.display = 'block';
    } else {
      speechCppVramWarning.style.display = 'none';
    }
  }

  if (ttsBridgeStatusPill) {
    ttsBridgeStatusPill.classList.remove('is-unknown', 'is-detecting', 'is-ready', 'is-starting', 'is-offline', 'is-error');
    if (protoErr) {
      ttsBridgeStatusPill.classList.add('is-error');
      ttsBridgeStatusPill.textContent = '要再起動';
    } else if (!vulkanOk) {
      ttsBridgeStatusPill.classList.add('is-error');
      ttsBridgeStatusPill.textContent = 'Vulkan非対応';
    } else if (binReady && hasModel) {
      ttsBridgeStatusPill.classList.add('is-ready');
      ttsBridgeStatusPill.textContent = env?.host_running ? '共有ホスト稼働中' : '準備完了';
    } else {
      ttsBridgeStatusPill.classList.add('is-offline');
      ttsBridgeStatusPill.textContent = '未導入';
    }
  }

  if (speechCppEnvSummary) {
    const binText = binReady
      ? `バイナリ: 導入済み (${env.binary_version || `v${env.pinned_version || '0.17.0'}`})`
      : `バイナリ: 未導入（固定版 v${env?.pinned_version || '0.17.0'} をオンデマンド取得）`;
    const modelText = hasModel
      ? `モデル: ${selectedModel} 取得済み`
      : `モデル: ${selectedModel} 未取得`;
    const devText = env?.recommended_device
      ? `推奨 GPU: ${env.recommended_device}`
      : (vulkanOk ? '推奨 GPU: 導入後に自動検出' : '推奨 GPU: 未検出');
    const vramFree = typeof env?.vram_free_mib === 'number' ? env.vram_free_mib : env?.host_status?.vram_free_mib;
    const vramTotal = typeof env?.vram_total_mib === 'number' ? env.vram_total_mib : env?.host_status?.vram_total_mib;
    const workerLoaded = env?.host_status?.worker_state === 'ready';
    const vramSuffix = workerLoaded ? '（共有ホスト確保済み）' : '';
    const vramText =
      typeof vramFree === 'number' && typeof vramTotal === 'number' && vramTotal > 0
        ? ` ／ 空き VRAM: ${vramFree} / ${vramTotal} MiB${vramSuffix}`
        : '';
    speechCppEnvSummary.textContent = `${binText} ／ ${modelText} ／ ${devText}${vramText}`;
  }

  if (btnSetupSpeechCpp) {
    btnSetupSpeechCpp.textContent = binReady && hasModel
      ? '✅ 再確認 / モデル再検証'
      : '📦 speech.cpp ＆ モデルをセットアップ';
  }

  // GPU デバイス選択肢を更新
  if (selectSpeechDevice) {
    const desired = pendingSavedSpeechDevice || selectSpeechDevice.value || 'auto';
    selectSpeechDevice.innerHTML = '<option value="auto">自動（ディスクリート GPU を優先）</option>';
    const devices = Array.isArray(env?.devices) ? env.devices : [];
    devices.forEach((d) => {
      const opt = document.createElement('option');
      opt.value = d.name;
      const mem = formatBytesGiB(d.memory_total);
      const kindLabel = d.kind === 'gpu' ? 'ディスクリートGPU' : d.kind === 'igpu' ? '内蔵GPU' : 'CPU';
      opt.textContent = `${d.name} — ${d.description} (${kindLabel}${mem ? ` / ${mem}` : ''})`;
      selectSpeechDevice.appendChild(opt);
    });
    const matched = Array.from(selectSpeechDevice.options).some((o) => o.value === desired);
    selectSpeechDevice.value = matched ? desired : 'auto';
    if (speechDeviceHint && env?.recommended_device) {
      speechDeviceHint.textContent = `自動選択時の推奨デバイス: ${env.recommended_device}（内蔵 GPU による低速化を自動回避します）`;
    }
  }

  // 参照音声ドロップダウンを更新
  if (selectSpeechVoicePreset) {
    const curVoice = (inputTtsVoice?.value || '').trim();
    const entries = Array.isArray(env?.voice_entries) ? env.voice_entries : null;
    const voices = entries ? entries.map((e) => e.name) : (Array.isArray(env?.voices) ? env.voices : []);
    selectSpeechVoicePreset.innerHTML = '<option value="">（参照音声なし / ランダム声）</option>';
    voices.forEach((v, idx) => {
      const opt = document.createElement('option');
      opt.value = v;
      const isShared = entries && entries[idx] && entries[idx].scope === 'shared';
      opt.textContent = isShared ? `${v}（共有）` : v;
      selectSpeechVoicePreset.appendChild(opt);
    });
    if (curVoice && voices.includes(curVoice)) {
      selectSpeechVoicePreset.value = curVoice;
    } else {
      selectSpeechVoicePreset.value = '';
    }
  }

  // 旧 LocalTTSBridge 参照音声移行ボタン
  if (btnImportLegacyVoices) {
    const legacy = Array.isArray(env?.legacy_voices) ? env.legacy_voices : [];
    if (legacy.length > 0) {
      btnImportLegacyVoices.style.display = '';
      btnImportLegacyVoices.textContent = `📥 LocalTTSBridge の参照音声を取り込む（${legacy.length}件）`;
    } else {
      btnImportLegacyVoices.style.display = 'none';
    }
  }

  updateSpeechVoiceNoneWarning();
  updateVoiceDesignModelUi(env);

  if (!silent) {
    if (protoErr) {
      showStatus(protoErr, 'error', 6000);
    } else if (!vulkanOk) {
      showStatus('Vulkan GPU が検出できませんでした。外部ブリッジ（LocalTTSBridge）への切り替えをご検討ください。', 'error', 5000);
    } else if (binReady && hasModel) {
      showStatus('内蔵 speech.cpp は準備完了です！', 'success');
    } else {
      showStatus('speech.cpp バイナリまたはモデルが未導入です。「セットアップ」ボタンから導入できます。', 'error', 4000);
    }
  }
}

async function refreshSpeechCppEnvironment({ silent = false } = {}) {
  const myToken = ++speechCppEnvCheckToken;
  if (btnRedetectTtsBridge) {
    btnRedetectTtsBridge.disabled = true;
    btnRedetectTtsBridge.textContent = '🔄 確認中…';
  }
  try {
    const env = await invoke('get_speech_cpp_environment', {
      preferredDevice: selectSpeechDevice?.value || pendingSavedSpeechDevice || 'auto',
      selectedModel: selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0',
    });
    if (myToken !== speechCppEnvCheckToken) return;
    renderSpeechCppEnvironment(env, { silent });
  } catch (err) {
    if (myToken !== speechCppEnvCheckToken) return;
    const msg = err?.message || String(err);
    if (speechCppEnvSummary) {
      speechCppEnvSummary.textContent = `環境確認エラー: ${msg}`;
    }
    if (!silent) showStatus(`speech.cpp 環境確認に失敗しました: ${msg}`, 'error', 5000);
  } finally {
    if (myToken === speechCppEnvCheckToken && btnRedetectTtsBridge) {
      btnRedetectTtsBridge.disabled = false;
      btnRedetectTtsBridge.textContent = '🔄 再検出';
    }
  }
}

function refreshActiveTtsStatus({ silent = false } = {}) {
  if (getSelectedTtsEngine() === 'speech_cpp') {
    return refreshSpeechCppEnvironment({ silent });
  }
  return runTtsHealthCheck({ silent });
}

ttsEngineRadios.forEach((radio) => {
  radio.addEventListener('change', () => {
    ttsEngineWasExplicit = true;
    updateTtsEngineUiVisibility();
    refreshActiveTtsStatus({ silent: true });
  });
});

if (btnSwitchToExternalBridge) {
  btnSwitchToExternalBridge.addEventListener('click', () => {
    ttsEngineWasExplicit = true;
    ttsEngineRadios.forEach((r) => {
      r.checked = r.value === 'external_bridge';
    });
    updateTtsEngineUiVisibility();
    refreshActiveTtsStatus({ silent: true });
    showStatus('外部ブリッジ互換（LocalTTSBridge）へ切り替えました。「保存して適用」で確定します。', 'success', 4500);
  });
}

if (selectSpeechModel) {
  selectSpeechModel.addEventListener('change', () => {
    if (getSelectedTtsEngine() === 'speech_cpp') {
      refreshSpeechCppEnvironment({ silent: true });
    } else if (lastSpeechCppEnv) {
      renderSpeechCppEnvironment(lastSpeechCppEnv, { silent: true });
    }
  });
}

if (selectSpeechDevice) {
  selectSpeechDevice.addEventListener('change', () => {
    pendingSavedSpeechDevice = selectSpeechDevice.value || 'auto';
  });
}

if (selectSpeechVoicePreset) {
  selectSpeechVoicePreset.addEventListener('change', () => {
    if (inputTtsVoice) {
      inputTtsVoice.value = selectSpeechVoicePreset.value;
    }
    updateSpeechVoiceNoneWarning();
  });
}

if (inputTtsVoice) {
  inputTtsVoice.addEventListener('input', () => {
    const val = inputTtsVoice.value.trim();
    if (selectSpeechVoicePreset) {
      const matched = Array.from(selectSpeechVoicePreset.options).some((o) => o.value === val);
      selectSpeechVoicePreset.value = matched ? val : '';
    }
    updateSpeechVoiceNoneWarning();
  });
}

if (btnSetupSpeechCpp) {
  btnSetupSpeechCpp.addEventListener('click', async () => {
    const model = selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0';
    const device = selectSpeechDevice?.value || 'auto';
    btnSetupSpeechCpp.disabled = true;
    if (btnCancelSpeechSetup) btnCancelSpeechSetup.style.display = '';
    if (speechSetupProgressWrap) speechSetupProgressWrap.style.display = 'flex';
    if (speechSetupProgressBar) speechSetupProgressBar.style.width = '5%';
    if (speechSetupProgressText) speechSetupProgressText.textContent = 'セットアップを開始しています...';

    try {
      const res = await invoke('setup_speech_cpp', { model, device });
      if (speechSetupProgressBar) speechSetupProgressBar.style.width = '100%';
      if (speechSetupProgressText) speechSetupProgressText.textContent = res?.message || 'セットアップ完了';
      showStatus(res?.message || 'speech.cpp のセットアップが完了しました！', 'success', 5000);
      await refreshSpeechCppEnvironment({ silent: true });
    } catch (err) {
      const msg = err?.message || String(err);
      if (speechSetupProgressText) speechSetupProgressText.textContent = `中断／失敗: ${msg}`;
      showStatus(`セットアップに失敗しました: ${msg}`, 'error', 6000);
    } finally {
      btnSetupSpeechCpp.disabled = false;
      if (btnCancelSpeechSetup) btnCancelSpeechSetup.style.display = 'none';
    }
  });
}

if (btnCancelSpeechSetup) {
  btnCancelSpeechSetup.addEventListener('click', async () => {
    try {
      await invoke('cancel_speech_cpp_setup');
      if (speechSetupProgressText) speechSetupProgressText.textContent = 'キャンセルを要求しています...';
    } catch (_) {}
  });
}

if (btnImportLegacyVoices) {
  btnImportLegacyVoices.addEventListener('click', async () => {
    const model = selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0';
    btnImportLegacyVoices.disabled = true;
    const orig = btnImportLegacyVoices.textContent;
    btnImportLegacyVoices.textContent = '変換中...';
    try {
      const res = await invoke('import_legacy_tts_voices', { model });
      const imp = Array.isArray(res?.imported) ? res.imported : [];
      const skip = Array.isArray(res?.skipped) ? res.skipped : [];
      const fail = Array.isArray(res?.failed) ? res.failed : [];
      if (imp.length > 0 && inputTtsVoice && !inputTtsVoice.value.trim()) {
        inputTtsVoice.value = imp[0];
      }
      await refreshSpeechCppEnvironment({ silent: true });
      showStatus(
        `参照音声取り込み完了（新規: ${imp.length}件 / 既存スキップ: ${skip.length}件${fail.length > 0 ? ` / 失敗: ${fail.length}件` : ''}）`,
        fail.length > 0 && imp.length === 0 ? 'error' : 'success',
        5500
      );
    } catch (err) {
      showStatus(`参照音声の取り込みに失敗しました: ${err?.message || err}`, 'error', 6000);
    } finally {
      btnImportLegacyVoices.disabled = false;
      btnImportLegacyVoices.textContent = orig;
    }
  });
}

if (btnUploadSpeechVoice && inputSpeechVoiceFile) {
  btnUploadSpeechVoice.addEventListener('click', () => {
    inputSpeechVoiceFile.value = '';
    inputSpeechVoiceFile.click();
  });
  inputSpeechVoiceFile.addEventListener('change', async () => {
    const file = inputSpeechVoiceFile.files && inputSpeechVoiceFile.files[0];
    if (!file) return;
    const stem = file.name.replace(/\.wav$/i, '').replace(/[^a-zA-Z0-9_-]/g, '_') || 'custom_voice';
    const model = selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0';
    btnUploadSpeechVoice.disabled = true;
    try {
      const dataUrl = await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result);
        reader.onerror = () => reject(new Error('ファイル読み込み失敗'));
        reader.readAsDataURL(file);
      });
      const registeredName = await invoke('import_speech_voice_file', {
        voiceName: stem,
        fileDataBase64: String(dataUrl),
        model,
      });
      if (inputTtsVoice && registeredName) {
        inputTtsVoice.value = registeredName;
      }
      await refreshSpeechCppEnvironment({ silent: true });
      showStatus(`参照音声「${registeredName}」を登録しました！`, 'success', 4500);
    } catch (err) {
      showStatus(`参照音声の追加に失敗しました: ${err?.message || err}`, 'error', 6000);
    } finally {
      btnUploadSpeechVoice.disabled = false;
    }
  });
}

if (btnOpenSpeechVoicesDir) {
  btnOpenSpeechVoicesDir.addEventListener('click', async () => {
    try {
      await invoke('open_speech_voices_dir');
    } catch (err) {
      showStatus(`音声フォルダを開けませんでした: ${err?.message || err}`, 'error');
    }
  });
}

// ==========================================
// 参照音声の作成（声質設計モデル irodori-tts-v5 による Voice Design → 試聴 → 保存して適用） (Issue #122)
// ==========================================
const VOICE_DESIGN_MODEL_ID = 'irodori-tts-v5:q8_0';
const VOICE_CREATOR_MAX_TAKES = 3;
const VOICE_CREATOR_NAME_PATTERN = /^[A-Za-z0-9_-]{1,40}$/;
const voiceCreator = {
  running: false,
  modelBusy: false,
  sessionSwitched: false,
  cancelled: false,
  currentRequestId: null,
  takes: new Array(VOICE_CREATOR_MAX_TAKES).fill(null),
  instructionsAtGeneration: '',
};

function isVoiceDesignModelFetched(env) {
  if (!env) return false;
  if (typeof env.voice_design_model_fetched === 'boolean') return env.voice_design_model_fetched;
  const fetched = Array.isArray(env.fetched_models) ? env.fetched_models : [];
  return fetched.includes(VOICE_DESIGN_MODEL_ID);
}

function getSelectedVoiceCreatorTakeCount() {
  const n = parseInt(selectVoiceCreatorTakeCount?.value || '1', 10);
  if (!Number.isFinite(n)) return 1;
  return Math.max(1, Math.min(VOICE_CREATOR_MAX_TAKES, n));
}

function syncVoiceCreatorTakeCountUi() {
  const count = getSelectedVoiceCreatorTakeCount();
  if (btnVoiceCreatorGenerate) {
    btnVoiceCreatorGenerate.textContent = `🎲 ${count} テイク生成`;
  }
  voiceCreatorTakeRows.forEach((row, i) => {
    const visible = i < count || !!voiceCreator.takes[i];
    row.style.display = visible ? '' : 'none';
  });
}

function setVoiceCreatorStatus(text, isError = false) {
  if (!voiceCreatorStatus) return;
  voiceCreatorStatus.textContent = text;
  voiceCreatorStatus.classList.toggle('is-error', !!isError);
}

function updateVoiceDesignModelUi(env = lastSpeechCppEnv) {
  const binReady = !!env?.binary_installed;
  const vdFetched = isVoiceDesignModelFetched(env);
  const busy = voiceCreator.running || voiceCreator.modelBusy;

  if (voiceDesignModelSummary) {
    if (!env) {
      voiceDesignModelSummary.textContent = '声質設計モデル（irodori-tts-v5:q8_0・約 1.66 GB）の状態を確認中…';
    } else if (!binReady) {
      voiceDesignModelSummary.textContent = '先に上の「speech.cpp ＆ モデルをセットアップ」を完了してから、声質設計モデル（約 1.66 GB）を取得してください。';
    } else if (vdFetched) {
      voiceDesignModelSummary.textContent = '✅ 声質設計モデル（irodori-tts-v5:q8_0）取得済み（生成時のみ自動で一時切替します）';
    } else {
      voiceDesignModelSummary.textContent = '声質設計には通常版モデル irodori-tts-v5:q8_0（約 1.66 GB・初回のみ／ダウンロード目安 1〜3 分）が必要です。取得前は生成を実行しません。';
    }
  }
  if (btnSetupVoiceDesignModel) {
    btnSetupVoiceDesignModel.style.display = !vdFetched ? '' : 'none';
    btnSetupVoiceDesignModel.disabled = !binReady || busy;
  }
  if (btnCancelVoiceDesignSetup) {
    btnCancelVoiceDesignSetup.style.display = voiceCreator.modelBusy ? '' : 'none';
  }
  if (btnRemoveVoiceDesignModel) {
    btnRemoveVoiceDesignModel.style.display = vdFetched ? '' : 'none';
    btnRemoveVoiceDesignModel.disabled = busy;
  }
  if (voiceDesignRemoveNote) {
    voiceDesignRemoveNote.style.display = vdFetched ? '' : 'none';
  }
  if (btnVoiceCreatorGenerate) {
    btnVoiceCreatorGenerate.disabled = busy || !binReady || !vdFetched;
  }
  if (selectVoiceCreatorTakeCount) {
    selectVoiceCreatorTakeCount.disabled = busy;
  }
  refreshVoiceCreatorSelectionUi();
}

function finishVoiceDesignSessionAsync() {
  if (!voiceCreator.sessionSwitched) return;
  voiceCreator.sessionSwitched = false;
  try {
    Promise.resolve(invoke('finish_reference_voice_session')).catch(() => {});
  } catch (_) {}
}

function pickDistinctVoiceSeeds(count) {
  const seeds = new Set();
  while (seeds.size < count) {
    let n;
    if (window.crypto && window.crypto.getRandomValues) {
      const buf = new Uint32Array(1);
      window.crypto.getRandomValues(buf);
      n = buf[0] % 2147483646;
    } else {
      n = Math.floor(Math.random() * 2147483646);
    }
    seeds.add(n + 1);
  }
  return Array.from(seeds);
}

function getSelectedVoiceCreatorTake() {
  const checked = document.querySelector('input[name="voice-creator-take"]:checked');
  const idx = checked ? parseInt(checked.value, 10) : -1;
  return idx >= 0 && idx < VOICE_CREATOR_MAX_TAKES && voiceCreator.takes[idx] ? idx : -1;
}

function renderVoiceCreatorTake(idx) {
  const row = voiceCreatorTakeRows[idx];
  if (!row) return;
  const radio = row.querySelector('input[type="radio"]');
  const info = row.querySelector('.voice-creator-take-info');
  const audio = row.querySelector('audio');
  const take = voiceCreator.takes[idx];
  if (take) {
    if (radio) radio.disabled = false;
    const modelTag = take.model_name ? ` / ${take.model_name}` : '';
    if (info) info.textContent = `約 ${take.duration_sec.toFixed(1)} 秒 / seed=${take.seed}${modelTag}`;
    if (audio) {
      try { audio.pause(); } catch (_) {}
      audio.src = take.wav_data_url;
      audio.style.display = '';
      try { audio.load(); } catch (_) {}
    }
  } else {
    if (radio) {
      radio.disabled = true;
      radio.checked = false;
    }
    if (info) info.textContent = '未生成';
    if (audio) {
      try { audio.pause(); } catch (_) {}
      audio.removeAttribute('src');
      try { audio.load(); } catch (_) {}
      audio.style.display = 'none';
    }
    row.classList.remove('is-selected');
  }
}

function refreshVoiceCreatorSelectionUi() {
  const sel = getSelectedVoiceCreatorTake();
  voiceCreatorTakeRows.forEach((row, i) => row.classList.toggle('is-selected', i === sel));
  if (btnVoiceCreatorSave) btnVoiceCreatorSave.disabled = voiceCreator.running || voiceCreator.modelBusy || sel < 0;
}

function setVoiceCreatorRunning(running) {
  voiceCreator.running = running;
  if (btnVoiceCreatorCancel) btnVoiceCreatorCancel.style.display = running ? '' : 'none';
  updateVoiceDesignModelUi();
}

function checkVoiceCreatorPrerequisites() {
  const env = lastSpeechCppEnv;
  if (!env) return null;
  if (!env.binary_installed) {
    return '先に上の「speech.cpp ＆ モデルをセットアップ」を完了してください。';
  }
  if (!isVoiceDesignModelFetched(env)) {
    return '先に「📦 声質設計モデルを取得（1.66 GB）」を実行してください。';
  }
  return null;
}

async function runVoiceCreatorGeneration() {
  if (voiceCreator.running || voiceCreator.modelBusy) return;
  const voiceCaption = (inputVoiceCreatorVoiceCaption?.value || '').trim();
  const instructions = (inputVoiceCreatorInstructions?.value || '').trim();
  const material = (inputVoiceCreatorMaterial?.value || '').trim();
  if (!voiceCaption) {
    setVoiceCreatorStatus('作りたい声（声質）の説明を入力してください。', true);
    inputVoiceCreatorVoiceCaption?.focus();
    return;
  }
  if (!material) {
    setVoiceCreatorStatus('生成用の素材文を入力してください。', true);
    inputVoiceCreatorMaterial?.focus();
    return;
  }
  const prereq = checkVoiceCreatorPrerequisites();
  if (prereq) {
    setVoiceCreatorStatus(prereq, true);
    return;
  }

  const takeCount = getSelectedVoiceCreatorTakeCount();
  voiceCreator.cancelled = false;
  voiceCreator.instructionsAtGeneration = instructions;
  for (let i = 0; i < VOICE_CREATOR_MAX_TAKES; i += 1) {
    voiceCreator.takes[i] = null;
    renderVoiceCreatorTake(i);
  }
  syncVoiceCreatorTakeCountUi();
  setVoiceCreatorRunning(true);

  const seeds = pickDistinctVoiceSeeds(takeCount);
  const speechModel = selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0';
  const speechDevice = selectSpeechDevice?.value || 'auto';
  let generated = 0;

  try {
    voiceCreator.sessionSwitched = true;
    for (let i = 0; i < takeCount; i += 1) {
      if (voiceCreator.cancelled) break;
      const row = voiceCreatorTakeRows[i];
      const info = row?.querySelector('.voice-creator-take-info');
      if (info) info.textContent = '生成中…';
      setVoiceCreatorStatus(
        i === 0
          ? `テイク 1/${takeCount} を生成中…（声質設計モデルへ一時切替・約 15〜20 秒／この間マスコットの通常読み上げは待機します）`
          : `テイク ${i + 1}/${takeCount} を生成中…（約 15 秒）`
      );

      const requestId = `voice-creator-${Date.now()}-${i}`;
      voiceCreator.currentRequestId = requestId;
      const take = await invoke('generate_reference_voice_take', {
        requestId,
        voiceCaption,
        instructions: instructions || null,
        materialText: material,
        seed: seeds[i],
        speechModel,
        speechDevice,
      });
      voiceCreator.currentRequestId = null;

      if (take) {
        voiceCreator.takes[i] = take;
        generated += 1;
        renderVoiceCreatorTake(i);
        const radio = row?.querySelector('input[type="radio"]');
        if (radio && getSelectedVoiceCreatorTake() < 0) radio.checked = true;
        refreshVoiceCreatorSelectionUi();
      } else if (info) {
        info.textContent = voiceCreator.cancelled ? '中断' : '生成できませんでした';
      }
    }

    if (voiceCreator.cancelled) {
      setVoiceCreatorStatus(generated > 0 ? `キャンセルしました（${generated} テイク生成済み）。高速モデルへ戻します。` : 'キャンセルしました。高速モデルへ戻します。');
    } else if (generated === takeCount) {
      setVoiceCreatorStatus('生成完了！各テイクを試聴して、気に入ったものを選んで保存してください（高速モデルへ復帰済み）。');
    } else if (generated > 0) {
      setVoiceCreatorStatus(`${generated} テイクを生成しました。足りない場合はもう一度生成できます。`, true);
    } else {
      setVoiceCreatorStatus('生成できませんでした。もう一度お試しください。', true);
    }
  } catch (err) {
    const msg = err?.message || String(err);
    setVoiceCreatorStatus(`生成に失敗しました: ${msg}`, true);
    for (let i = 0; i < VOICE_CREATOR_MAX_TAKES; i += 1) {
      if (!voiceCreator.takes[i]) renderVoiceCreatorTake(i);
    }
  } finally {
    voiceCreator.currentRequestId = null;
    setVoiceCreatorRunning(false);
    // 生成終了・キャンセル後に非同期で高速モデル（MF）へ自動復帰させる
    finishVoiceDesignSessionAsync();
  }
}

async function saveVoiceCreatorSelection() {
  const sel = getSelectedVoiceCreatorTake();
  if (sel < 0) {
    setVoiceCreatorStatus('保存するテイクを選択してください。', true);
    return;
  }
  const name = (inputVoiceCreatorName?.value || '').trim();
  if (!VOICE_CREATOR_NAME_PATTERN.test(name)) {
    setVoiceCreatorStatus('保存名は半角英数字・アンダースコア（_）・ハイフン（-）のみ、40 文字以内で入力してください。', true);
    inputVoiceCreatorName?.focus();
    return;
  }

  btnVoiceCreatorSave.disabled = true;
  const origSaveLabel = btnVoiceCreatorSave.textContent;
  try {
    let overwrite = false;
    const exists = await invoke('reference_voice_exists', { name });
    if (exists) {
      if (!window.confirm(`参照音声「${name}」は既に存在します。上書きしてもよろしいですか？`)) {
        refreshVoiceCreatorSelectionUi();
        return;
      }
      overwrite = true;
    }
    btnVoiceCreatorSave.textContent = '⏳ 保存・変換中…（十数秒かかります）';
    setVoiceCreatorStatus('保存して高速ロード形式へ変換中…（十数秒かかります）');
    const saved = await invoke('save_created_reference_voice', {
      name,
      wavDataUrl: voiceCreator.takes[sel].wav_data_url,
      overwrite,
      model: selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0',
    });
    const savedName = saved?.name || name;

    if (inputTtsVoice) {
      inputTtsVoice.value = savedName;
    }
    // 話し方の指示（instructions）のみ普段の Style 欄へ引き継ぐ（声質 voice_caption は参照音声に焼き込まれるため混ぜない）
    const applyInstructions = !!checkVoiceCreatorApplyInstructions?.checked;
    if (applyInstructions && inputTtsCaption && voiceCreator.instructionsAtGeneration) {
      inputTtsCaption.value = voiceCreator.instructionsAtGeneration;
    }
    await refreshSpeechCppEnvironment({ silent: true });
    if (selectSpeechVoicePreset) selectSpeechVoicePreset.value = savedName;
    updateSpeechVoiceNoneWarning();
    setVoiceCreatorStatus(`参照音声「${savedName}」を保存し、このマスコットの声に設定しました。画面下の「保存して適用」で確定してください。`);
    showStatus(`参照音声「${savedName}」を保存しました。「保存して適用」で確定します。`, 'success', 5000);
  } catch (err) {
    const msg = err?.message || String(err);
    setVoiceCreatorStatus(`保存に失敗しました: ${msg}`, true);
    showStatus(`参照音声の保存に失敗しました: ${msg}`, 'error', 6000);
  } finally {
    btnVoiceCreatorSave.textContent = origSaveLabel;
    refreshVoiceCreatorSelectionUi();
  }
}

if (btnSetupVoiceDesignModel) {
  btnSetupVoiceDesignModel.addEventListener('click', async () => {
    if (voiceCreator.running || voiceCreator.modelBusy) return;
    voiceCreator.modelBusy = true;
    updateVoiceDesignModelUi();
    if (voiceDesignProgressWrap) voiceDesignProgressWrap.style.display = 'flex';
    if (voiceDesignProgressBar) voiceDesignProgressBar.style.width = '5%';
    if (voiceDesignProgressText) voiceDesignProgressText.textContent = '声質設計モデル（irodori-tts-v5:q8_0・約 1.66 GB）の取得を開始しています…';
    try {
      await invoke('setup_voice_design_model');
      if (voiceDesignProgressBar) voiceDesignProgressBar.style.width = '100%';
      if (voiceDesignProgressText) voiceDesignProgressText.textContent = '声質設計モデルの取得が完了しました！';
      showStatus('声質設計モデル（irodori-tts-v5:q8_0）を取得しました！', 'success', 4500);
      await refreshSpeechCppEnvironment({ silent: true });
    } catch (err) {
      const msg = err?.message || String(err);
      if (voiceDesignProgressText) voiceDesignProgressText.textContent = `中断／失敗: ${msg}`;
      showStatus(`声質設計モデルの取得に失敗しました: ${msg}`, 'error', 6000);
    } finally {
      voiceCreator.modelBusy = false;
      updateVoiceDesignModelUi();
    }
  });
}

if (btnCancelVoiceDesignSetup) {
  btnCancelVoiceDesignSetup.addEventListener('click', async () => {
    try {
      await invoke('cancel_voice_design_model_setup');
      if (voiceDesignProgressText) voiceDesignProgressText.textContent = 'キャンセルを要求しています…';
    } catch (_) {}
  });
}

if (btnRemoveVoiceDesignModel) {
  btnRemoveVoiceDesignModel.addEventListener('click', async () => {
    if (voiceCreator.running || voiceCreator.modelBusy) return;
    if (!window.confirm('声質設計モデル（irodori-tts-v5:q8_0・約 1.66 GB）を削除してディスク容量を解放しますか？\n※作成・保存済みの参照音声（.voice.gguf）はそのまま残ります。')) {
      return;
    }
    voiceCreator.modelBusy = true;
    updateVoiceDesignModelUi();
    try {
      await invoke('remove_voice_design_model');
      if (voiceDesignProgressWrap) voiceDesignProgressWrap.style.display = 'none';
      showStatus('声質設計モデルを削除し、約 1.66 GB を解放しました（保存済みの参照音声は残っています）。', 'success', 5000);
      await refreshSpeechCppEnvironment({ silent: true });
    } catch (err) {
      showStatus(`声質設計モデルの削除に失敗しました: ${err?.message || err}`, 'error', 6000);
    } finally {
      voiceCreator.modelBusy = false;
      updateVoiceDesignModelUi();
    }
  });
}

if (selectVoiceCreatorTakeCount) {
  selectVoiceCreatorTakeCount.addEventListener('change', () => {
    syncVoiceCreatorTakeCountUi();
  });
}

if (btnVoiceCreatorGenerate) {
  btnVoiceCreatorGenerate.addEventListener('click', () => {
    runVoiceCreatorGeneration();
  });
}

if (btnVoiceCreatorCancel) {
  btnVoiceCreatorCancel.addEventListener('click', async () => {
    voiceCreator.cancelled = true;
    setVoiceCreatorStatus('キャンセルしています…');
    const rid = voiceCreator.currentRequestId;
    if (rid) {
      try {
        await invoke('cancel_reference_voice_take', { requestId: rid });
      } catch (_) {}
    }
  });
}

if (btnVoiceCreatorSave) {
  btnVoiceCreatorSave.addEventListener('click', () => {
    saveVoiceCreatorSelection();
  });
}

voiceCreatorTakeRows.forEach((row) => {
  const radio = row.querySelector('input[type="radio"]');
  if (radio) radio.addEventListener('change', refreshVoiceCreatorSelectionUi);
  // 他のテイクの再生を開始したら、再生中の別テイクを止める（重なり防止）
  const audio = row.querySelector('audio');
  if (audio) {
    audio.addEventListener('play', () => {
      voiceCreatorTakeRows.forEach((other) => {
        const oa = other.querySelector('audio');
        if (oa && oa !== audio) {
          try { oa.pause(); } catch (_) {}
        }
      });
    });
  }
});

if (voiceCreatorVoiceChips && inputVoiceCreatorVoiceCaption) {
  voiceCreatorVoiceChips.addEventListener('click', (e) => {
    const btn = e.target instanceof Element ? e.target.closest('button[data-voice-example]') : null;
    if (!btn) return;
    inputVoiceCreatorVoiceCaption.value = btn.getAttribute('data-voice-example') || '';
    inputVoiceCreatorVoiceCaption.focus();
  });
}

if (voiceCreatorStyleChips && inputVoiceCreatorInstructions) {
  voiceCreatorStyleChips.addEventListener('click', (e) => {
    const btn = e.target instanceof Element ? e.target.closest('button[data-style-example]') : null;
    if (!btn) return;
    inputVoiceCreatorInstructions.value = btn.getAttribute('data-style-example') || '';
    inputVoiceCreatorInstructions.focus();
  });
}

if (voiceCreatorDetails) {
  voiceCreatorDetails.addEventListener('toggle', () => {
    if (!voiceCreatorDetails.open && !voiceCreator.running) {
      finishVoiceDesignSessionAsync();
    }
  });
}

window.addEventListener('beforeunload', () => {
  finishVoiceDesignSessionAsync();
});

syncVoiceCreatorTakeCountUi();
updateVoiceDesignModelUi();

// ==========================================
// 外部 TTS ブリッジ 状態検出・導入導線 (Issue #88)
// ==========================================
let lastTtsHealthResult = null;
let ttsHealthCheckToken = 0;

function renderTtsHealthResult(res, silent = false) {
  const state = res?.state || 'offline';
  const message = res?.message || '接続未確認';
  lastTtsHealthResult = { state, message };

  if (ttsBridgeStatusPill) {
    ttsBridgeStatusPill.classList.remove('is-unknown', 'is-detecting', 'is-ready', 'is-starting', 'is-offline', 'is-error');
    if (state === 'detecting') {
      ttsBridgeStatusPill.classList.add('is-detecting');
      ttsBridgeStatusPill.textContent = '検出中…';
    } else if (state === 'ready') {
      ttsBridgeStatusPill.classList.add('is-ready');
      ttsBridgeStatusPill.textContent = '稼働中';
    } else if (state === 'starting') {
      ttsBridgeStatusPill.classList.add('is-starting');
      ttsBridgeStatusPill.textContent = '準備中';
    } else if (state === 'engine_not_ready') {
      ttsBridgeStatusPill.classList.add('is-starting');
      ttsBridgeStatusPill.textContent = 'エンジン未準備';
    } else if (state === 'offline') {
      ttsBridgeStatusPill.classList.add('is-offline');
      ttsBridgeStatusPill.textContent = '未検出';
    } else {
      ttsBridgeStatusPill.classList.add('is-error');
      ttsBridgeStatusPill.textContent = 'エラー';
    }
  }

  if (ttsTestResultEl) {
    ttsTestResultEl.classList.remove('is-ok', 'is-error');
    if (state === 'ready') {
      ttsTestResultEl.classList.add('is-ok');
    } else if (state === 'offline' || state === 'error' || state === 'engine_not_ready') {
      ttsTestResultEl.classList.add('is-error');
    }
    ttsTestResultEl.textContent = message;
  }

  if (ttsInstallGuide) {
    ttsInstallGuide.style.display = state === 'offline' ? 'block' : 'none';
  }

  if (ttsBridgeGuideBox && ttsBridgeGuideText) {
    ttsBridgeGuideBox.classList.remove('is-ready', 'is-error');
    if (state === 'detecting' || state === 'starting' || state === 'engine_not_ready') {
      ttsBridgeGuideText.textContent = message;
      ttsBridgeGuideBox.style.display = 'block';
    } else if (state === 'error') {
      ttsBridgeGuideBox.classList.add('is-error');
      ttsBridgeGuideText.textContent = message || '指定された URL（ポート）に別のサービスが応答しています。詳細設定から接続先 URL を確認してください。';
      ttsBridgeGuideBox.style.display = 'block';
    } else if (state === 'ready' && toggleTtsEnabled && !toggleTtsEnabled.checked) {
      ttsBridgeGuideBox.classList.add('is-ready');
      ttsBridgeGuideText.textContent = '✅ LocalTTSBridge が稼働中です。下の「吹き出しの音声読み上げを有効にする」を ON にして使えます。';
      ttsBridgeGuideBox.style.display = 'block';
    } else {
      ttsBridgeGuideText.textContent = '';
      ttsBridgeGuideBox.style.display = 'none';
    }
  }

  if (!silent && state !== 'detecting') {
    if (state === 'ready') {
      showStatus(`TTS ブリッジに接続できました: ${message}`, 'success');
    } else {
      showStatus(message, 'error', 5000);
    }
  }
}

async function runTtsHealthCheck({ silent = false } = {}) {
  const myToken = ++ttsHealthCheckToken;
  const endpointUrl = (inputTtsEndpointUrl?.value || '').trim() || 'http://127.0.0.1:8080/tts';
  const timeoutSec = Math.max(2, Math.min(60, parseInt(inputTtsTimeout?.value, 10) || 30));

  if (btnTestTtsHealth) {
    btnTestTtsHealth.disabled = true;
    btnTestTtsHealth.textContent = '🔍 確認中...';
  }
  if (btnRedetectTtsBridge) {
    btnRedetectTtsBridge.disabled = true;
    btnRedetectTtsBridge.textContent = '🔄 検出中…';
  }

  renderTtsHealthResult({
    state: 'detecting',
    message: 'LocalTTSBridge の稼働状態を確認しています…',
  }, true);

  try {
    const res = await invoke('check_tts_bridge_health', { endpointUrl, timeoutSec });
    if (myToken !== ttsHealthCheckToken) return;
    renderTtsHealthResult(res, silent);
  } catch (err) {
    if (myToken !== ttsHealthCheckToken) return;
    const msg = (err && err.message) ? err.message : String(err);
    renderTtsHealthResult({ state: 'error', message: `接続テスト失敗: ${msg}` }, silent);
  } finally {
    if (myToken === ttsHealthCheckToken) {
      if (btnTestTtsHealth) {
        btnTestTtsHealth.disabled = false;
        btnTestTtsHealth.textContent = '🔍 接続テスト';
      }
      if (btnRedetectTtsBridge) {
        btnRedetectTtsBridge.disabled = false;
        btnRedetectTtsBridge.textContent = '🔄 再検出';
      }
    }
  }
}

if (btnRedetectTtsBridge) {
  btnRedetectTtsBridge.addEventListener('click', () => {
    refreshActiveTtsStatus({ silent: false });
  });
}

if (btnTestTtsHealth) {
  btnTestTtsHealth.addEventListener('click', () => {
    runTtsHealthCheck({ silent: false });
  });
}

if (btnOpenTtsDownload) {
  btnOpenTtsDownload.addEventListener('click', async () => {
    try {
      await invoke('open_tts_bridge_download_page');
    } catch (err) {
      console.error('Failed to open TTS bridge download page:', err);
      showStatus('ダウンロードページを開けませんでした', 'error');
    }
  });
}

if (toggleTtsEnabled) {
  toggleTtsEnabled.addEventListener('change', () => {
    if (toggleTtsEnabled.checked) {
      refreshActiveTtsStatus({ silent: true });
    } else if (getSelectedTtsEngine() === 'external_bridge' && lastTtsHealthResult && lastTtsHealthResult.state === 'ready') {
      renderTtsHealthResult(lastTtsHealthResult, true);
    }
  });
}

// ==========================================
// 外部 STT ブリッジ 接続テスト・認識テスト・PTTキー設定 (Issue #84, #88)
// ==========================================
let sttTestRecorder = null;
let isSttTestRecording = false;
let currentSttPttKey = 'ControlRight';
let isCapturingSttPttKey = false;
let sttPttCaptureCleanup = null;

function formatSttPttKeyDisplay(code) {
  const sttAudio = window.MascotSttAudio;
  const safeCode = (typeof code === 'string' && code.trim()) ? code.trim() : 'ControlRight';
  const label = (sttAudio && typeof sttAudio.formatPttKeyLabel === 'function')
    ? sttAudio.formatPttKeyLabel(safeCode)
    : safeCode;
  return label === safeCode ? safeCode : `${label} (${safeCode})`;
}

function setSttPttKeyValue(code) {
  const sttAudio = window.MascotSttAudio;
  const allowed = (sttAudio && typeof sttAudio.isAllowedPttKeyCode === 'function')
    ? sttAudio.isAllowedPttKeyCode(code)
    : (typeof code === 'string' && code.trim().length > 0);
  currentSttPttKey = allowed ? String(code).trim() : 'ControlRight';
  if (inputSttPttKey) {
    inputSttPttKey.value = formatSttPttKeyDisplay(currentSttPttKey);
  }
}

function stopSttPttKeyCapture() {
  isCapturingSttPttKey = false;
  if (typeof sttPttCaptureCleanup === 'function') {
    sttPttCaptureCleanup();
    sttPttCaptureCleanup = null;
  }
  if (btnCaptureSttPttKey) {
    btnCaptureSttPttKey.textContent = '⌨️ キーを変更';
  }
}

if (btnCaptureSttPttKey) {
  btnCaptureSttPttKey.addEventListener('click', () => {
    if (isCapturingSttPttKey) {
      stopSttPttKeyCapture();
      setSttPttKeyValue(currentSttPttKey);
      return;
    }
    isCapturingSttPttKey = true;
    btnCaptureSttPttKey.textContent = 'キーを押してください...';
    if (inputSttPttKey) {
      inputSttPttKey.value = '割り当てるキーを押してください（Esc でキャンセル）';
    }

    const onKeyDown = (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.code === 'Escape') {
        stopSttPttKeyCapture();
        setSttPttKeyValue(currentSttPttKey);
        showStatus('PTT キーの変更をキャンセルしました');
        return;
      }
      const sttAudio = window.MascotSttAudio;
      const isAllowed = (sttAudio && typeof sttAudio.isAllowedPttKeyCode === 'function')
        ? sttAudio.isAllowedPttKeyCode(e.code)
        : !!e.code;
      if (!isAllowed) {
        showStatus(`「${e.code}」は基本操作と競合するため割り当てできません`, 'error', 4000);
        return;
      }
      setSttPttKeyValue(e.code);
      stopSttPttKeyCapture();
      showStatus(`PTT キーを「${formatSttPttKeyDisplay(e.code)}」に変更しました（「保存して適用」で反映）`, 'success');
    };
    window.addEventListener('keydown', onKeyDown, true);
    sttPttCaptureCleanup = () => {
      window.removeEventListener('keydown', onKeyDown, true);
    };
  });
}

if (btnResetSttPttKey) {
  btnResetSttPttKey.addEventListener('click', () => {
    stopSttPttKeyCapture();
    setSttPttKeyValue('ControlRight');
    showStatus('PTT キーを既定（右 Ctrl）に戻しました');
  });
}

let lastSttHealthResult = null;
let sttHealthCheckToken = 0;

function sleepMs(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function renderSttHealthResult(res, silent = false) {
  const state = res?.state || 'offline';
  const message = res?.message || '接続未確認';
  lastSttHealthResult = { state, message };

  if (sttBridgeStatusPill) {
    sttBridgeStatusPill.classList.remove('is-unknown', 'is-detecting', 'is-ready', 'is-starting', 'is-offline', 'is-error');
    if (state === 'detecting') {
      sttBridgeStatusPill.classList.add('is-detecting');
      sttBridgeStatusPill.textContent = '検出中…';
    } else if (state === 'ready') {
      sttBridgeStatusPill.classList.add('is-ready');
      sttBridgeStatusPill.textContent = '稼働中';
    } else if (state === 'starting') {
      sttBridgeStatusPill.classList.add('is-starting');
      sttBridgeStatusPill.textContent = '起動中';
    } else if (state === 'offline') {
      sttBridgeStatusPill.classList.add('is-offline');
      sttBridgeStatusPill.textContent = '未検出';
    } else {
      sttBridgeStatusPill.classList.add('is-error');
      sttBridgeStatusPill.textContent = 'エラー';
    }
  }

  if (sttTestResultEl) {
    sttTestResultEl.classList.remove('is-ok', 'is-error');
    if (state === 'ready') {
      sttTestResultEl.classList.add('is-ok');
    } else if (state === 'offline' || state === 'error') {
      sttTestResultEl.classList.add('is-error');
    }
    sttTestResultEl.textContent = message;
  }

  if (sttInstallGuide) {
    sttInstallGuide.style.display = state === 'offline' ? 'block' : 'none';
  }

  if (sttBridgeGuideBox && sttBridgeGuideText) {
    sttBridgeGuideBox.classList.remove('is-ready', 'is-error');
    if (state === 'detecting') {
      sttBridgeGuideText.textContent = message;
      sttBridgeGuideBox.style.display = 'block';
    } else if (state === 'starting') {
      sttBridgeGuideText.textContent = message || 'LocalSTTBridge が起動準備中（モデル読み込みまたはウォームアップ中）です。初回は約60秒以上かかります。完了までしばらくお待ちのうえ「🔄 再検出」を押してください。';
      sttBridgeGuideBox.style.display = 'block';
    } else if (state === 'error') {
      sttBridgeGuideBox.classList.add('is-error');
      sttBridgeGuideText.textContent = message || '指定された URL（ポート）に別のサービスが応答しています。詳細設定から接続先 URL を確認してください。';
      sttBridgeGuideBox.style.display = 'block';
    } else if (state === 'ready' && toggleSttEnabled && !toggleSttEnabled.checked) {
      sttBridgeGuideBox.classList.add('is-ready');
      sttBridgeGuideText.textContent = '✅ LocalSTTBridge が稼働中です。下の「マイクによる音声入力を有効にする」を ON にして使えます。';
      sttBridgeGuideBox.style.display = 'block';
    } else {
      sttBridgeGuideText.textContent = '';
      sttBridgeGuideBox.style.display = 'none';
    }
  }

  if (!silent && state !== 'detecting') {
    if (state === 'ready') {
      showStatus(`STT ブリッジに接続できました: ${message}`, 'success');
    } else {
      showStatus(message, 'error', 5000);
    }
  }
}

async function runSttHealthCheck({
  silent = false,
  maxOfflineRetries = 3,
  maxStartingRetries = 8,
  retryIntervalMs = 2500,
} = {}) {
  const myToken = ++sttHealthCheckToken;
  const endpointUrl = (inputSttEndpointUrl?.value || '').trim() || 'http://127.0.0.1:8081';
  const timeoutSec = Math.max(5, Math.min(120, parseInt(inputSttTimeout?.value, 10) || 30));

  if (btnTestSttHealth) {
    btnTestSttHealth.disabled = true;
    btnTestSttHealth.textContent = '🔍 確認中...';
  }
  if (btnRedetectSttBridge) {
    btnRedetectSttBridge.disabled = true;
    btnRedetectSttBridge.textContent = '🔄 検出中…';
  }

  renderSttHealthResult({
    state: 'detecting',
    message: 'LocalSTTBridge の稼働状態を確認しています…',
  }, true);

  let offlineAttempts = 0;
  let startingAttempts = 0;

  try {
    while (myToken === sttHealthCheckToken) {
      let res;
      try {
        res = await invoke('check_stt_bridge_health', { endpointUrl, timeoutSec });
      } catch (err) {
        const msg = (err && err.message) ? err.message : String(err);
        if (myToken !== sttHealthCheckToken) return;
        renderSttHealthResult({ state: 'error', message: `接続テスト失敗: ${msg}` }, silent);
        return;
      }

      if (myToken !== sttHealthCheckToken) return;
      const state = res?.state || 'offline';

      if (state === 'ready' || state === 'error') {
        renderSttHealthResult(res, silent);
        return;
      }

      if (state === 'starting') {
        startingAttempts += 1;
        if (startingAttempts >= maxStartingRetries) {
          renderSttHealthResult(res, silent);
          return;
        }
        renderSttHealthResult({
          state: 'starting',
          message: `${res.message || '起動準備中です…'}（自動再確認 ${startingAttempts}/${maxStartingRetries}）`,
        }, true);
        await sleepMs(retryIntervalMs);
        continue;
      }

      // offline
      offlineAttempts += 1;
      if (offlineAttempts >= maxOfflineRetries) {
        renderSttHealthResult(res, silent);
        return;
      }
      renderSttHealthResult({
        state: 'detecting',
        message: `LocalSTTBridge を検出中…（起動直後のウォームアップを考慮して再確認しています ${offlineAttempts}/${maxOfflineRetries}）`,
      }, true);
      await sleepMs(retryIntervalMs);
    }
  } finally {
    if (myToken === sttHealthCheckToken) {
      if (btnTestSttHealth) {
        btnTestSttHealth.disabled = false;
        btnTestSttHealth.textContent = '🔍 接続テスト';
      }
      if (btnRedetectSttBridge) {
        btnRedetectSttBridge.disabled = false;
        btnRedetectSttBridge.textContent = '🔄 再検出';
      }
    }
  }
}

if (btnRedetectSttBridge) {
  btnRedetectSttBridge.addEventListener('click', () => {
    runSttHealthCheck({ silent: false, maxOfflineRetries: 3, maxStartingRetries: 8 });
  });
}

if (btnTestSttHealth) {
  btnTestSttHealth.addEventListener('click', () => {
    runSttHealthCheck({ silent: false, maxOfflineRetries: 1, maxStartingRetries: 1 });
  });
}

if (btnOpenSttDownload) {
  btnOpenSttDownload.addEventListener('click', async () => {
    try {
      await invoke('open_stt_bridge_download_page');
    } catch (err) {
      console.error('Failed to open STT bridge download page:', err);
      showStatus('ダウンロードページを開けませんでした', 'error');
    }
  });
}

if (toggleSttEnabled) {
  toggleSttEnabled.addEventListener('change', () => {
    if (toggleSttEnabled.checked) {
      runSttHealthCheck({ silent: true, maxOfflineRetries: 1, maxStartingRetries: 6 });
    } else if (lastSttHealthResult && lastSttHealthResult.state === 'ready') {
      renderSttHealthResult(lastSttHealthResult, true);
    }
  });
}

window.addEventListener('beforeunload', () => {
  sttHealthCheckToken += 1;
});

if (btnTestSttRecognize) {
  btnTestSttRecognize.addEventListener('click', async () => {
    const sttAudio = window.MascotSttAudio;
    if (!sttAudio || typeof sttAudio.createMicRecorder !== 'function') {
      showStatus('音声録音モジュールが読み込まれていません', 'error');
      return;
    }

    if (!isSttTestRecording) {
      sttTestRecorder = sttAudio.createMicRecorder({
        onTick: (sec) => {
          if (isSttTestRecording && sttTestResultEl) {
            sttTestResultEl.classList.remove('is-ok', 'is-error');
            sttTestResultEl.textContent = `● テスト録音中 (${sec}秒)... もう一度押すと認識します`;
          }
        }
      });
      try {
        isSttTestRecording = true;
        btnTestSttRecognize.textContent = '⏹ 停止して認識';
        if (sttTestResultEl) {
          sttTestResultEl.classList.remove('is-ok', 'is-error');
          sttTestResultEl.textContent = '● テスト録音中... 日本語で話しかけてください';
        }
        await sttTestRecorder.start();
      } catch (err) {
        isSttTestRecording = false;
        btnTestSttRecognize.textContent = '🎤 認識テスト';
        const msg = (err && err.message) ? err.message : String(err);
        if (sttTestResultEl) {
          sttTestResultEl.classList.add('is-error');
          sttTestResultEl.textContent = `マイク開始エラー: ${msg}`;
        }
        showStatus(`マイク開始エラー: ${msg}`, 'error', 5000);
      }
      return;
    }

    isSttTestRecording = false;
    btnTestSttRecognize.disabled = true;
    btnTestSttRecognize.textContent = '⏳ 認識中...';
    if (sttTestResultEl) {
      sttTestResultEl.classList.remove('is-ok', 'is-error');
      sttTestResultEl.textContent = '⏳ STTBridge で文字起こし中...';
    }

    try {
      const recorded = await sttTestRecorder.stop();
      const endpointUrl = (inputSttEndpointUrl?.value || '').trim() || 'http://127.0.0.1:8081';
      const timeoutSec = Math.max(5, Math.min(120, parseInt(inputSttTimeout?.value, 10) || 30));
      const res = await invoke('transcribe_stt_audio', {
        wavBase64: recorded.wavBase64,
        endpointUrl,
        timeoutSec
      });
      const text = (res && typeof res.text === 'string') ? res.text.trim() : '';
      if (!text) {
        if (sttTestResultEl) {
          sttTestResultEl.classList.add('is-error');
          sttTestResultEl.textContent = '認識結果が空でした（無音または聞き取れませんでした）';
        }
        showStatus('音声を認識できませんでした', 'error', 4000);
      } else {
        if (sttTestResultEl) {
          sttTestResultEl.classList.add('is-ok');
          sttTestResultEl.textContent = `認識結果: 「${text}」`;
        }
        showStatus(`認識テスト成功: 「${text}」`, 'success');
      }
    } catch (err) {
      const msg = (err && err.message) ? err.message : String(err);
      if (sttTestResultEl) {
        sttTestResultEl.classList.add('is-error');
        sttTestResultEl.textContent = `認識エラー: ${msg}`;
      }
      showStatus(`認識エラー: ${msg}`, 'error', 5000);
    } finally {
      btnTestSttRecognize.disabled = false;
      btnTestSttRecognize.textContent = '🎤 認識テスト';
    }
  });
}

// マスコット表示サイズ（スケール）のリアルタイム切替 (Issue #25)
scaleRadios.forEach(radio => {
  radio.addEventListener('change', async (e) => {
    if (e.target.checked) {
      try {
        await invoke('set_mascot_scale', { scale: e.target.value });
      } catch (err) {
        console.warn('Failed to set mascot scale:', err);
      }
    }
  });
});

// プロファイル別アバター動画フォルダパスの取得・表示 (Issue #115)
async function loadAvatarDirInfo() {
  try {
    const info = await invoke('get_avatar_dir_info');
    if (!info || typeof info !== 'object') return;

    if (avatarFoldersProfileBadge && info.provider_display_name) {
      avatarFoldersProfileBadge.textContent = `${info.provider_display_name} プロファイル`;
    }
    if (avatarsDirPathEl && typeof info.avatars_dir === 'string') {
      avatarsDirPathEl.textContent = info.avatars_dir;
      avatarsDirPathEl.title = info.avatars_dir;
    }
    if (pluginDirPathEl && typeof info.plugin_dir === 'string') {
      pluginDirPathEl.textContent = info.plugin_dir;
      pluginDirPathEl.title = info.plugin_dir;
    }
    if (legacyFallbackDirNotice) {
      if (info.legacy_fallback_has_videos && info.legacy_fallback_dir) {
        if (legacyFallbackDirPathEl) {
          legacyFallbackDirPathEl.textContent = info.legacy_fallback_dir;
        }
        legacyFallbackDirNotice.style.display = 'block';
      } else {
        legacyFallbackDirNotice.style.display = 'none';
      }
    }
  } catch (err) {
    console.warn('Failed to load avatar dir info:', err);
  }
}

// フォルダを開くボタン
btnOpenAvatarsDir.addEventListener('click', async () => {
  try {
    await invoke('open_avatar_dir', { target: 'avatars' });
  } catch (err) {
    console.error(err);
    showStatus('フォルダを開けませんでした', 'error');
  }
});

btnOpenPluginDir.addEventListener('click', async () => {
  try {
    await invoke('open_avatar_dir', { target: 'plugin' });
  } catch (err) {
    console.error(err);
    showStatus('フォルダを開けませんでした', 'error');
  }
});

// ==========================================
// リップシンク基準画像（close.png）作成制御 (Issue #79)
// ==========================================
function renderLipsyncStatus(status) {
  if (!lipsyncStatusBadges || !lipsyncReadySummary) return;
  const st = status || {
    has_close: false,
    has_small: false,
    has_mid: false,
    has_open: false,
    has_blink: false,
    has_eye_half: false,
    has_eye_close: false,
    has_mouth_small: false,
    has_mouth_mid: false,
    has_mouth_open: false,
    ready_mode: 'incomplete',
  };

  if (st.ready_mode === 'parts') {
    const hasMouth = st.has_mouth_open || st.has_mouth_mid || st.has_mouth_small;
    const hasEyes = st.has_eye_half || st.has_eye_close;
    if (hasMouth && hasEyes) {
      lipsyncReadySummary.textContent = 'パーツ分離（口＋3段階まばたき）準備OK';
    } else if (hasMouth) {
      lipsyncReadySummary.textContent = 'パーツ分離（口パーツのみ）準備OK';
    } else {
      lipsyncReadySummary.textContent = 'パーツ分離（目まばたきのみ）準備OK';
    }
  } else if (st.ready_mode === '4step') {
    lipsyncReadySummary.textContent = st.has_blink
      ? '4段階リップシンク＋まばたき準備OK'
      : '4段階リップシンク準備OK';
  } else if (st.ready_mode === '2step') {
    lipsyncReadySummary.textContent = st.has_blink
      ? '2段階リップシンク＋まばたき準備OK'
      : '2段階リップシンク準備OK';
  } else if (st.has_close) {
    lipsyncReadySummary.textContent = 'close.png 作成済み（パーツ切り出し または 2×2 取り込みで準備OK）';
  } else {
    lipsyncReadySummary.textContent = '未配置（まず close.png を書き出してください）';
  }

  const items = [
    { label: 'close.png', ok: st.has_close },
    { label: 'mouth_small', ok: st.has_mouth_small },
    { label: 'mouth_mid', ok: st.has_mouth_mid },
    { label: 'mouth_open', ok: st.has_mouth_open },
    { label: 'eye_half', ok: st.has_eye_half },
    { label: 'eye_close', ok: st.has_eye_close },
    { label: 'small.png', ok: st.has_small },
    { label: 'mid.png', ok: st.has_mid },
    { label: 'open.png', ok: st.has_open },
  ];
  lipsyncStatusBadges.innerHTML = items
    .map(
      (item) =>
        `<span class="lipsync-badge ${item.ok ? 'is-present' : ''}">${item.ok ? '✓' : '・'} ${item.label}</span>`
    )
    .join('');

  if (typeof renderInstalledEmotionPartChips === 'function') {
    const emoFiles = Array.isArray(st.emotion_part_files) ? st.emotion_part_files : [];
    renderInstalledEmotionPartChips(emoFiles);
  }
}

async function refreshLipsyncStatus() {
  try {
    const status = await invoke('get_lipsync_status');
    renderLipsyncStatus(status);
  } catch (err) {
    console.warn('get_lipsync_status failed:', err);
    renderLipsyncStatus(null);
  }
}

function loadSelectedLipsyncVideo(key) {
  if (!lipsyncPreviewVideo) return;
  if (lipsyncActiveBlobUrl) {
    try {
      URL.revokeObjectURL(lipsyncActiveBlobUrl);
    } catch (_) {}
    lipsyncActiveBlobUrl = null;
  }

  const dataUrl = lipsyncVideoMap.get(key);
  if (!dataUrl) {
    lipsyncPreviewVideo.style.display = 'none';
    lipsyncPreviewVideo.removeAttribute('src');
    if (lipsyncPreviewEmpty) lipsyncPreviewEmpty.style.display = 'block';
    if (lipsyncSeekSlider) {
      lipsyncSeekSlider.disabled = true;
      lipsyncSeekSlider.value = '0';
    }
    if (lipsyncTimeDisplay) lipsyncTimeDisplay.textContent = '0.0s';
    return;
  }

  lipsyncPreviewVideo.src = dataUrl;
  lipsyncPreviewVideo.style.display = 'block';
  if (lipsyncPreviewEmpty) lipsyncPreviewEmpty.style.display = 'none';
  if (btnLipsyncPlayToggle) btnLipsyncPlayToggle.textContent = '▶';
  lipsyncPreviewVideo.load();
}

async function loadLipsyncSourceVideos() {
  if (!lipsyncSourceSelect) return;
  lipsyncVideoMap.clear();
  try {
    const pack = await invoke('get_avatar_video_pack');
    const baseEntries = [
      { key: 'idle.mp4', label: '基本: idle.mp4（待機）', dataUrl: pack?.idle },
      { key: 'waking.mp4', label: '基本: waking.mp4（起動）', dataUrl: pack?.waking },
      { key: 'working.mp4', label: '基本: working.mp4（作業中）', dataUrl: pack?.working },
      { key: 'making_something.mp4', label: '基本: making_something.mp4（作成中）', dataUrl: pack?.making_something },
      { key: 'milestone_level_up.mp4', label: '基本: milestone_level_up.mp4（喜び）', dataUrl: pack?.milestone_level_up },
    ];

    const options = [];
    for (const entry of baseEntries) {
      if (typeof entry.dataUrl === 'string' && entry.dataUrl.startsWith('data:video/')) {
        lipsyncVideoMap.set(entry.key, entry.dataUrl);
        options.push({ key: entry.key, label: entry.label });
      }
    }

    if (Array.isArray(pack?.plugins)) {
      for (const p of pack.plugins) {
        if (p && p.name && typeof p.data_url === 'string' && p.data_url.startsWith('data:video/')) {
          const key = `plugin/${p.name}`;
          lipsyncVideoMap.set(key, p.data_url);
          options.push({ key, label: `プラグイン: ${p.name}` });
        }
      }
    }

    lipsyncSourceSelect.innerHTML = '';
    if (options.length === 0) {
      lipsyncSourceSelect.innerHTML = '<option value="">配置済みの動画（.mp4）が見つかりません</option>';
      loadSelectedLipsyncVideo('');
      return;
    }

    for (const opt of options) {
      const el = document.createElement('option');
      el.value = opt.key;
      el.textContent = opt.label;
      lipsyncSourceSelect.appendChild(el);
    }
    loadSelectedLipsyncVideo(options[0].key);
  } catch (err) {
    console.warn('Failed to load avatar videos for lipsync exporter:', err);
    lipsyncSourceSelect.innerHTML = '<option value="">動画一覧の読み込みに失敗しました</option>';
    loadSelectedLipsyncVideo('');
  }
}

if (lipsyncSourceSelect) {
  lipsyncSourceSelect.addEventListener('change', (e) => {
    loadSelectedLipsyncVideo(e.target.value);
  });
}

if (lipsyncPreviewVideo) {
  lipsyncPreviewVideo.addEventListener('loadedmetadata', () => {
    const dur = Number.isFinite(lipsyncPreviewVideo.duration) ? lipsyncPreviewVideo.duration : 0;
    if (lipsyncSeekSlider) {
      lipsyncSeekSlider.max = String(Math.max(0.1, dur));
      lipsyncSeekSlider.value = '0';
      lipsyncSeekSlider.disabled = dur <= 0;
    }
    if (lipsyncTimeDisplay) lipsyncTimeDisplay.textContent = '0.0s';
    lipsyncPreviewVideo.pause();
  });

  lipsyncPreviewVideo.addEventListener('timeupdate', () => {
    const cur = Number.isFinite(lipsyncPreviewVideo.currentTime) ? lipsyncPreviewVideo.currentTime : 0;
    if (lipsyncSeekSlider && !lipsyncSeekSlider.disabled) {
      lipsyncSeekSlider.value = String(cur);
    }
    if (lipsyncTimeDisplay) lipsyncTimeDisplay.textContent = `${cur.toFixed(1)}s`;
  });

  lipsyncPreviewVideo.addEventListener('ended', () => {
    if (btnLipsyncPlayToggle) btnLipsyncPlayToggle.textContent = '▶';
  });
}

if (lipsyncSeekSlider) {
  lipsyncSeekSlider.addEventListener('input', (e) => {
    const t = parseFloat(e.target.value) || 0;
    if (lipsyncPreviewVideo) {
      lipsyncPreviewVideo.pause();
      lipsyncPreviewVideo.currentTime = t;
    }
    if (btnLipsyncPlayToggle) btnLipsyncPlayToggle.textContent = '▶';
    if (lipsyncTimeDisplay) lipsyncTimeDisplay.textContent = `${t.toFixed(1)}s`;
  });
}

if (btnLipsyncPlayToggle) {
  btnLipsyncPlayToggle.addEventListener('click', () => {
    if (!lipsyncPreviewVideo || !lipsyncPreviewVideo.src) return;
    if (lipsyncPreviewVideo.paused) {
      lipsyncPreviewVideo.play().catch(() => {});
      btnLipsyncPlayToggle.textContent = '⏸';
    } else {
      lipsyncPreviewVideo.pause();
      btnLipsyncPlayToggle.textContent = '▶';
    }
  });
}

async function copyTextToClipboard(text) {
  if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
    await navigator.clipboard.writeText(text);
    return;
  }
  const ta = document.createElement('textarea');
  ta.value = text;
  document.body.appendChild(ta);
  ta.select();
  document.execCommand('copy');
  document.body.removeChild(ta);
}

if (btnExportLipsyncClose) {
  btnExportLipsyncClose.addEventListener('click', async () => {
    if (!lipsyncPreviewVideo || !lipsyncPreviewVideo.src || lipsyncPreviewVideo.videoWidth <= 0) {
      showStatus('書き出す動画フレームが読み込まれていません', 'error');
      return;
    }
    try {
      lipsyncPreviewVideo.pause();
      if (btnLipsyncPlayToggle) btnLipsyncPlayToggle.textContent = '▶';

      const vw = lipsyncPreviewVideo.videoWidth;
      const vh = lipsyncPreviewVideo.videoHeight;
      const edge = Math.min(vw, vh);
      const sx = Math.floor((vw - edge) / 2);
      const sy = Math.floor((vh - edge) / 2);
      const outSize = Math.min(512, edge);

      const canvas = document.createElement('canvas');
      canvas.width = outSize;
      canvas.height = outSize;
      const ctx = canvas.getContext('2d');
      ctx.drawImage(lipsyncPreviewVideo, sx, sy, edge, edge, 0, 0, outSize, outSize);
      const pngDataUrl = canvas.toDataURL('image/png');

      const status = await invoke('save_lipsync_image', {
        fileName: 'close.png',
        dataUrl: pngDataUrl,
      });
      renderLipsyncStatus(status);
      loadPartCutoutBaseImage();
      showStatus('avatars/lipsync/close.png を書き出しました！', 'success', 4000);
    } catch (err) {
      console.error('Failed to export lipsync close.png:', err);
      showStatus(`書き出しエラー: ${err?.message || err}`, 'error', 5000);
    }
  });
}

if (btnCopyLipsyncPrompt) {
  btnCopyLipsyncPrompt.addEventListener('click', async () => {
    try {
      await copyTextToClipboard(LIPSYNC_AI_PROMPT);
      showStatus('口差分生成用プロンプトをコピーしました！', 'success', 4000);
    } catch (err) {
      console.error('Clipboard copy failed:', err);
      showStatus('プロンプトのコピーに失敗しました', 'error');
    }
  });
}

if (btnImportLipsyncGrid && lipsyncGridFileInput) {
  btnImportLipsyncGrid.addEventListener('click', () => {
    lipsyncGridFileInput.value = '';
    lipsyncGridFileInput.click();
  });

  lipsyncGridFileInput.addEventListener('change', async (e) => {
    const file = e.target.files && e.target.files[0];
    if (!file) return;

    btnImportLipsyncGrid.disabled = true;
    const origText = btnImportLipsyncGrid.textContent;
    btnImportLipsyncGrid.textContent = '4分割中...';
    let objectUrl = null;
    try {
      objectUrl = URL.createObjectURL(file);
      const img = await new Promise((resolve, reject) => {
        const el = new Image();
        el.onload = () => resolve(el);
        el.onerror = () => reject(new Error('画像の読み込みに失敗しました'));
        el.src = objectUrl;
      });

      const iw = img.naturalWidth || img.width;
      const ih = img.naturalHeight || img.height;
      if (iw < 64 || ih < 64) {
        throw new Error('画像サイズが小さすぎます（2×2 グリッド画像を選択してください）');
      }

      const cellW = Math.floor(iw / 2);
      const cellH = Math.floor(ih / 2);
      const cellEdge = Math.min(cellW, cellH);
      const outSize = Math.min(512, cellEdge);

      // 左上: close / 右上: small / 左下: mid / 右下: open
      const targets = [
        { fileName: 'close.png', col: 0, row: 0 },
        { fileName: 'small.png', col: 1, row: 0 },
        { fileName: 'mid.png', col: 0, row: 1 },
        { fileName: 'open.png', col: 1, row: 1 },
      ];

      let latestStatus = null;
      const canvas = document.createElement('canvas');
      canvas.width = outSize;
      canvas.height = outSize;
      const ctx = canvas.getContext('2d');

      for (const t of targets) {
        const sx = t.col * cellW + Math.floor((cellW - cellEdge) / 2);
        const sy = t.row * cellH + Math.floor((cellH - cellEdge) / 2);
        ctx.clearRect(0, 0, outSize, outSize);
        ctx.drawImage(img, sx, sy, cellEdge, cellEdge, 0, 0, outSize, outSize);
        const pngDataUrl = canvas.toDataURL('image/png');
        latestStatus = await invoke('save_lipsync_image', {
          fileName: t.fileName,
          dataUrl: pngDataUrl,
        });
      }

      renderLipsyncStatus(latestStatus);
      loadPartCutoutBaseImage();
      showStatus('2×2 画像を 4 分割して close / small / mid / open.png を保存しました！', 'success', 5000);
    } catch (err) {
      console.error('Failed to import 2x2 lipsync grid:', err);
      showStatus(`2×2 取り込みエラー: ${err?.message || err}`, 'error', 5000);
    } finally {
      if (objectUrl) {
        try {
          URL.revokeObjectURL(objectUrl);
        } catch (_) {}
      }
      btnImportLipsyncGrid.disabled = false;
      btnImportLipsyncGrid.textContent = origText;
    }
  });
}

if (btnOpenLipsyncDir) {
  btnOpenLipsyncDir.addEventListener('click', async () => {
    try {
      await invoke('open_avatar_dir', { target: 'lipsync' });
      await refreshLipsyncStatus();
      await loadPartCutoutBaseImage();
    } catch (err) {
      console.error(err);
      showStatus('lipsync フォルダを開けませんでした', 'error');
    }
  });
}

// ==========================================
// 目・口パーツ＆感情パーツ（案4 Phase 1b）作成・切り出しツール (Issue #81, #129)
// ==========================================
const partTargetSelect = document.getElementById('lipsync-part-target');
const btnCopyPartPrompt = document.getElementById('btn-copy-part-prompt');
const btnLoadPartSource = document.getElementById('btn-load-part-source');
const partFileInput = document.getElementById('lipsync-part-file-input');
const partCanvas = document.getElementById('lipsync-part-canvas');
const partCanvasEmpty = document.getElementById('lipsync-part-canvas-empty');
const btnPartBlinkPreview = document.getElementById('btn-part-blink-preview');
const btnPartOverlayCheck = document.getElementById('btn-part-overlay-check');
const partGuideToggleWrap = document.getElementById('part-guide-toggle-wrap');
const partPreviewHint = document.getElementById('part-preview-hint');
const togglePartGuide = document.getElementById('toggle-part-guide');
const partEyeSelectorRow = document.getElementById('part-eye-selector-row');
const partDualSelectorLabel = document.getElementById('part-dual-selector-label');
const partDualLeftLabel = document.getElementById('part-dual-left-label');
const partDualRightLabel = document.getElementById('part-dual-right-label');
const partActiveEllipseRadios = document.querySelectorAll('input[name="part-active-ellipse"]');
const partEllipseSlidersBox = document.getElementById('part-ellipse-sliders-box');
const partBaseScaleBox = document.getElementById('part-base-scale-box');
const inputPartBaseScale = document.getElementById('lipsync-base-scale');
const partBaseScaleVal = document.getElementById('lipsync-base-scale-val');
const btnPartScaleReset = document.getElementById('btn-part-scale-reset');
const inputPartMaskRx = document.getElementById('lipsync-mask-rx');
const inputPartMaskRy = document.getElementById('lipsync-mask-ry');
const inputPartMaskFeather = document.getElementById('lipsync-mask-feather');
const partMaskRxVal = document.getElementById('lipsync-mask-rx-val');
const partMaskRyVal = document.getElementById('lipsync-mask-ry-val');
const partMaskFeatherVal = document.getElementById('lipsync-mask-feather-val');
const btnPartNudgeLeft = document.getElementById('btn-part-nudge-left');
const btnPartNudgeUp = document.getElementById('btn-part-nudge-up');
const btnPartNudgeDown = document.getElementById('btn-part-nudge-down');
const btnPartNudgeRight = document.getElementById('btn-part-nudge-right');
const btnPartNudgeReset = document.getElementById('btn-part-nudge-reset');
const partOffsetLabel = document.getElementById('lipsync-part-offset-label');
const btnSaveLipsyncPart = document.getElementById('btn-save-lipsync-part');
const btnPreviewTargetEmotion = document.getElementById('btn-preview-target-emotion');
const btnPreviewTargetEmotionHint = document.getElementById('btn-preview-target-emotion-hint');
const emotionPartsChipList = document.getElementById('emotion-parts-chip-list');

const partCutoutState = {
  baseImg: null,
  overlayMouthImg: null,
  overlayEyeImg: null,
  sourceImg: null,
  sourceObjectUrl: null,
  target: 'mouth_open.png',
  ellipses: [{ cx: 0.5, cy: 0.61, rx: 0.11, ry: 0.085 }],
  activeEllipseIdx: 0,
  featherPx: 6,
  offsetX: 0,
  offsetY: 0,
  baseScalePct: 100,
  blinkTimer: null,
  blinkShowBaseOnly: false,
  overlayCheckTimer: null,
  overlayCheckPhase: 0,
  dragging: false,
  sourceToken: 0,
  savedEditSignature: null,
  installedEmotionParts: [],
};

function getPartTargetMode(target) {
  const t = String(target || '');
  if (/^emotion_[a-z]+_base\.png$/.test(t)) return 'base';
  if (/^emotion_[a-z]+_brow\.png$/.test(t)) return 'brow';
  if (t === 'eye_half.png' || t === 'eye_close.png' || /^emotion_[a-z]+_eye\.png$/.test(t)) return 'eye';
  return 'mouth';
}

function isEyePartTarget(target) {
  const m = getPartTargetMode(target);
  return m === 'eye' || m === 'brow';
}

function extractEmotionCategoryFromFilename(target) {
  const m = String(target || '').match(/^emotion_(happy|gentle|surprised|sad|serious)_/);
  return m ? m[1] : null;
}

function shouldSuppressEyeOverlayForTarget(target) {
  if (getPartTargetMode(target) !== 'base') return false;
  const cat = extractEmotionCategoryFromFilename(target);
  if (!cat) return false;
  const prof =
    typeof window !== 'undefined' &&
    window.MascotEmotionTags &&
    window.MascotEmotionTags.EMOTION_PROFILES &&
    window.MascotEmotionTags.EMOTION_PROFILES[cat];
  if (prof && typeof prof.eyeBlinkPolicy === 'string') {
    return prof.eyeBlinkPolicy === 'suppress_blink';
  }
  return cat === 'happy';
}

function computePartEditSignature() {
  const roundedEllipses = Array.isArray(partCutoutState.ellipses)
    ? partCutoutState.ellipses.map((el) => [
        Math.round((Number(el.cx) || 0) * 10000),
        Math.round((Number(el.cy) || 0) * 10000),
        Math.round((Number(el.rx) || 0) * 10000),
        Math.round((Number(el.ry) || 0) * 10000),
      ])
    : [];
  return JSON.stringify({
    target: partCutoutState.target,
    sourceToken: partCutoutState.sourceToken,
    offsetX: partCutoutState.offsetX,
    offsetY: partCutoutState.offsetY,
    baseScalePct: Math.round((Number(partCutoutState.baseScalePct) || 100) * 10),
    featherPx: partCutoutState.featherPx,
    ellipses: roundedEllipses,
  });
}

function canPreviewTargetEmotion() {
  const target = partCutoutState.target;
  const emoCat = extractEmotionCategoryFromFilename(target);
  if (!emoCat) return false;
  const isInstalled = Array.isArray(partCutoutState.installedEmotionParts)
    && partCutoutState.installedEmotionParts.includes(target);
  if (!isInstalled) return false;
  if (partCutoutState.sourceImg) {
    return partCutoutState.savedEditSignature === computePartEditSignature();
  }
  return true;
}

function formatEmotionPartLabel(fileName) {
  const catNames = {
    happy: '嬉しい',
    gentle: '穏やか',
    surprised: '驚き',
    sad: '悲しい',
    serious: '真剣',
  };
  const partNames = {
    base: 'ベース絵',
    brow: '眉',
    eye: '目',
    mouth_close: '閉じ口',
    mouth: '発話口',
    blush: '頬赤み',
  };
  const m = String(fileName || '').match(/^emotion_(happy|gentle|surprised|sad|serious)_(base|brow|eye|mouth_close|mouth|blush)\.png$/);
  if (m) {
    return `${catNames[m[1]] || m[1]}・${partNames[m[2]] || m[2]}`;
  }
  if (fileName === 'emotion_blush.png') return '共通・頬赤み';
  return fileName;
}

function renderInstalledEmotionPartChips(files) {
  const list = Array.isArray(files) ? files.filter((f) => typeof f === 'string' && f.startsWith('emotion_')) : [];
  partCutoutState.installedEmotionParts = list;
  if (!emotionPartsChipList) return;
  if (list.length === 0) {
    emotionPartsChipList.innerHTML =
      '<span class="form-hint">感情パーツは未配置です（まずは <code>emotion_happy_base.png</code> と <code>emotion_sad_base.png</code> の 2 感情から試すのがおすすめです）。</span>';
    syncPartControlsFromState();
    return;
  }
  emotionPartsChipList.innerHTML = list
    .map((fname) => {
      const cat = extractEmotionCategoryFromFilename(fname);
      const label = formatEmotionPartLabel(fname);
      const previewBtn = cat
        ? `<button type="button" class="emotion-part-chip-btn" data-chip-preview="${cat}" title="${label}をマスコットで実機確認">🎭</button>`
        : '';
      return `<span class="emotion-part-chip" data-emotion-file="${fname}"><span>${label} (<code>${fname}</code>)</span>${previewBtn}<button type="button" class="emotion-part-chip-btn is-delete" data-chip-delete="${fname}" title="${fname}を削除">🗑️</button></span>`;
    })
    .join('');

  emotionPartsChipList.querySelectorAll('[data-chip-preview]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const cat = btn.getAttribute('data-chip-preview');
      if (!cat) return;
      const intensity = Math.max(0, Math.min(100, parseInt(inputTtsEmotionIntensity?.value ?? '100', 10)));
      const marksEnabled = toggleTtsEmotionMarks ? toggleTtsEmotionMarks.checked : true;
      try {
        await invoke('preview_emotion_expression', {
          category: cat,
          durationMs: 2600,
          marksEnabled,
          intensity,
          lipsyncDemo: true,
        });
      } catch (err) {
        console.warn('[Settings] chip preview_emotion_expression failed:', err);
      }
    });
  });

  emotionPartsChipList.querySelectorAll('[data-chip-delete]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const fname = btn.getAttribute('data-chip-delete');
      if (!fname) return;
      if (!window.confirm(`感情パーツ「${fname}」を削除してよろしいですか？（削除すると通常顔へ自動で戻ります）`)) {
        return;
      }
      try {
        const status = await invoke('delete_emotion_lipsync_image', { fileName: fname });
        if (fname === partCutoutState.target) {
          partCutoutState.savedEditSignature = null;
        }
        renderLipsyncStatus(status);
        await loadPartCutoutBaseImage();
        showStatus(`感情パーツ「${fname}」を削除しました。`, 'success', 4000);
      } catch (err) {
        console.error('delete_emotion_lipsync_image failed:', err);
        showStatus(`削除に失敗しました: ${err}`, 'error', 5000);
      }
    });
  });
  syncPartControlsFromState();
}

function getPartPromptText(target) {
  const t = String(target || '');
  const mode = /^emotion_[a-z]+_base\.png$/.test(t)
    ? 'base'
    : /^emotion_[a-z]+_brow\.png$/.test(t)
      ? 'brow'
      : t === 'eye_half.png' || t === 'eye_close.png' || /^emotion_[a-z]+_eye\.png$/.test(t)
        ? 'eye'
        : 'mouth';

  if (mode === 'base') {
    const baseDescMap = {
      'emotion_happy_base.png':
        '表情を「嬉しい笑顔」に変えてください。両目は優しく弧を描く笑顔の閉じ目にし、口は必ず閉じたまま口角を自然に上げた微笑み口にしてください。笑顔に合わせて頬にほんのりふっくら感が出る程度の微妙な輪郭変化を加えてください。',
      'emotion_sad_base.png':
        '表情を「悲しい・困った表情」に変えてください。両眉は眉頭を少し上げて眉尻を下げた優しい困り眉、両目はやや伏し目（開いた目）にし、口は必ず閉じたまま口角をわずかに下げてください。表情に合わせて頬や顎の力をわずかに抜いた微妙な輪郭変化を加えてください。',
      'emotion_surprised_base.png':
        '表情を「驚いた表情」に変えてください。両目は大きく見開き、両眉は高く上げてください。口は必ず閉じたまま（開いた丸口や歯が見える口には絶対にしない）にして、驚きに合わせて頬・顎がわずかに引き締まる微妙な輪郭変化を加えてください。',
      'emotion_serious_base.png':
        '表情を「真剣で引き締まった表情」に変えてください。両眉は眉間をわずかに寄せてきりっと引き締め、両目はやや鋭い半目（開いた目）にし、口は必ず閉じたまままっすぐ引き締めてください。顎をわずかに引き締める微妙な輪郭変化を加えてください。',
      'emotion_gentle_base.png':
        '表情を「優しく穏やかな表情」に変えてください。両眉は柔らかく下げ、両目は温かみのある穏やかな開いた目にし、口は必ず閉じたまま優しく微笑ませてください。頬のラインにほんのり柔らかな丸みが出る微妙な輪郭変化を加えてください。',
    };
    const body = baseDescMap[target] || baseDescMap['emotion_happy_base.png'];
    const anchorNote =
      'あとから既存の目パーツ・口パーツ（まばたき・口パク）をこの画像の上に重ねるため、両目の中心座標・鼻先・口の中心位置（アンカー3点）はピクセル単位で元の画像と完全に一致させてください。口は無音時の基準になるため、歯や口の中が見えない「閉じた口」を厳守してください。';
    const keepNote =
      '画像サイズ・アスペクト比・画角は元のまま変えず、拡大縮小・回転・トリミング・再フレーミングはしないでください。頭の傾き・髪の外形・前髪・眼鏡などの小物・服装・背景・肌色・ライティング・画風タッチはすべて元の画像のまま維持し、表情に伴う目・眉・閉じた口角および頬〜顎の局所的な輪郭変化のみを加えてください。';
    const baseOutputNote = '文字・枠線・エフェクト・記号・比較画像・グリッドは追加せず、編集後の画像を1枚だけ出力してください。';
    return `添付したキャラクター画像を編集して、${body}\n${anchorNote}\n${keepNote}\n${baseOutputNote}`;
  }

  const editDescMap = {
    'mouth_small.png': '口だけを「小さく開けた形（い）」に変えてください。口の中心位置と横幅は元のまま、唇の間をわずかに開ける程度（歯や口の中がほとんど見えないごく小さな縦の開き）にし、口角や元の表情を保ってください。あごのラインは動かさないでください。',
    'mouth_mid.png': '口だけを「中くらいに開けた形（え・お）」に変えてください。口の中心位置と横幅は元のまま、自然な会話中の中程度の縦の開き（小さな開きと大きな開きの中間で、上の歯が少し見える程度の楕円形）にしてください。あごのラインは下げないでください。',
    'mouth_open.png': '口だけを「大きく開けた形（あ）」に変えてください。口の中心位置と横幅は元のまま、はっきり発声している大きめの縦の開き（中くらいに開けた形より明らかに大きく、口の中が自然に見える形）にしてください。あごのラインや頬の輪郭は下げず、元の口位置を中心に開いてください。',
    'eye_half.png': '両目だけを「自然な半開き（まばたきの途中）」に変えてください。元の表情を保ったまま、上まぶただけを約半分下げてください。ジト目や不機嫌・眠そうな表情にせず、黒目の位置・視線・下まぶた・眉の位置と角度は変えないでください。',
    'eye_close.png': '両目だけを「自然なまばたきの閉じ目」に変えてください。上まぶたが自然な弧を描いて優しく閉じた形にし、「＞＜」のように強くつむる目や大笑いする目にはしないでください。眉の位置と角度・頬のラインは変えないでください。',
    'emotion_happy_brow.png': '両眉だけを「嬉しそうに柔らかく弧を描いた笑顔の眉」に変えてください。目・口・輪郭は一切変えないでください。',
    'emotion_sad_brow.png': '両眉だけを「眉頭を上げ、眉尻を下げた優しい困り眉（ハの字）」に変えてください。目・口・輪郭は一切変えないでください。',
    'emotion_surprised_brow.png': '両眉だけを「驚いて高く上がった眉」に変えてください。目・口・輪郭は一切変えないでください。',
    'emotion_serious_brow.png': '両眉だけを「眉間をわずかに寄せ、きりっと引き締めた真剣な眉」に変えてください。目・口・輪郭は一切変えないでください。',
    'emotion_happy_eye.png': '両目だけを「嬉しそうに優しく弧を描く笑顔の閉じ目」に変えてください。眉の位置と角度・口・頬のラインは変えないでください。',
    'emotion_sad_eye.png': '両目だけを「少し伏し目がちで寂しげな目（開いた目）」に変えてください。眉の位置と角度・口・頬のラインは変えないでください。',
    'emotion_surprised_eye.png': '両目だけを「驚いて大きく見開いた目」に変えてください。眉の位置と角度・口・頬のラインは変えないでください。',
    'emotion_serious_eye.png': '両目だけを「きりっと集中したやや鋭い半目」に変えてください。眉の位置と角度・口・頬のラインは変えないでください。',
    'emotion_happy_mouth_close.png': '口だけを「閉じたまま口角を自然に上げた微笑みの口」に変えてください。歯や口の中が見えない閉じた口にし、口の中心位置とあごのラインは動かさないでください。',
    'emotion_sad_mouth_close.png': '口だけを「閉じたまま口角をわずかに下げた寂しげな口」に変えてください。歯や口の中が見えない閉じた口にし、口の中心位置とあごのラインは動かさないでください。',
    'emotion_serious_mouth_close.png': '口だけを「閉じたまままっすぐ引き締めた真剣な口」に変えてください。歯や口の中が見えない閉じた口にし、口の中心位置とあごのラインは動かさないでください。',
  };
  const body = editDescMap[target] || editDescMap['mouth_open.png'];
  const partRegion = mode === 'brow' ? '眉' : mode === 'eye' ? '目元' : '口元';
  const cutoutNote = `あとから${partRegion}だけを透過パーツとして切り出して元画像に重ねるため、変更範囲の外側はピクセル単位で元画像と完全一致させてください。`;
  const keepNote =
    mode === 'brow'
      ? '画像サイズ・アスペクト比・画角は元のまま変えず、拡大縮小・回転・トリミング・再フレーミングはしないでください。眉以外は一切変更しないでください：顔の位置と大きさ、頭の角度、両目（形・視線・開き）、口・鼻・頬・輪郭線、前髪・髪型、眼鏡フレームなどの小物、服装、背景、肌色、ライティング、影、画風タッチはすべて元の画像のままにしてください。'
      : mode === 'eye'
        ? '画像サイズ・アスペクト比・画角は元のまま変えず、拡大縮小・回転・トリミング・再フレーミングはしないでください。目元以外は一切変更しないでください：顔の位置と大きさ、頭の角度、眉の位置と角度、口・鼻・頬・輪郭線、前髪・髪型、眼鏡フレームなどの小物、服装、背景、肌色、ライティング、影、画風タッチはすべて元の画像のままにしてください。'
        : '画像サイズ・アスペクト比・画角は元のまま変えず、拡大縮小・回転・トリミング・再フレーミングはしないでください。口元以外は一切変更しないでください：顔の位置と大きさ、頭の角度、目・眉・鼻・あごや輪郭線、前髪・髪型、眼鏡などの小物、服装、背景、肌色、ライティング、影、画風タッチはすべて元の画像のままにしてください。';
  const outputNote = '文字・枠線・エフェクト・比較画像・グリッドは追加せず、編集後の画像を1枚だけ出力してください。';
  return `添付したキャラクター画像を編集して、${body}\n${cutoutNote}\n${keepNote}\n${outputNote}`;
}

function loadImageElement(src) {
  return new Promise((resolve) => {
    if (!src || typeof Image === 'undefined') {
      resolve(null);
      return;
    }
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = src;
  });
}

function getFittedSquareRect(img) {
  const iw = img.naturalWidth || img.width || 512;
  const ih = img.naturalHeight || img.height || 512;
  const edge = Math.min(iw, ih);
  const sx = Math.floor((iw - edge) / 2);
  const sy = Math.floor((ih - edge) / 2);
  return { sx, sy, edge };
}

function estimateTranslationOffset(target, baseImg, srcImg, outSize) {
  if (!baseImg || !srcImg || typeof document === 'undefined') {
    return { offsetX: 0, offsetY: 0 };
  }
  try {
    const sampleSize = 160;
    const c1 = document.createElement('canvas');
    const c2 = document.createElement('canvas');
    c1.width = sampleSize;
    c1.height = sampleSize;
    c2.width = sampleSize;
    c2.height = sampleSize;
    const ctx1 = c1.getContext('2d');
    const ctx2 = c2.getContext('2d');
    if (!ctx1 || !ctx2) return { offsetX: 0, offsetY: 0 };

    // 両画像を close.png 基準の正方形座標へサイズ正規化
    const r1 = getFittedSquareRect(baseImg);
    const r2 = getFittedSquareRect(srcImg);
    ctx1.drawImage(baseImg, r1.sx, r1.sy, r1.edge, r1.edge, 0, 0, sampleSize, sampleSize);
    ctx2.drawImage(srcImg, r2.sx, r2.sy, r2.edge, r2.edge, 0, 0, sampleSize, sampleSize);

    const d1 = ctx1.getImageData(0, 0, sampleSize, sampleSize).data;
    const d2 = ctx2.getImageData(0, 0, sampleSize, sampleSize).data;

    // 編集部位に影響されない安定領域で SAD 探索（ベース絵は目・鼻・口アンカー帯を重視）
    const mode = getPartTargetMode(target);
    const xStart = Math.floor(sampleSize * (mode === 'base' ? 0.25 : mode === 'eye' || mode === 'brow' ? 0.22 : 0.20));
    const xEnd = Math.floor(sampleSize * (mode === 'base' ? 0.75 : mode === 'eye' || mode === 'brow' ? 0.78 : 0.80));
    const yStart = Math.floor(sampleSize * (mode === 'base' ? 0.32 : mode === 'brow' ? 0.48 : mode === 'eye' ? 0.56 : 0.14));
    const yEnd = Math.floor(sampleSize * (mode === 'base' ? 0.72 : mode === 'brow' ? 0.84 : mode === 'eye' ? 0.86 : 0.50));

    const evalSad = (dx, dy) => {
      let sum = 0;
      let count = 0;
      for (let y = yStart; y < yEnd; y += 2) {
        const sy = y - dy;
        if (sy < 0 || sy >= sampleSize) continue;
        for (let x = xStart; x < xEnd; x += 2) {
          const sx = x - dx;
          if (sx < 0 || sx >= sampleSize) continue;
          const i1 = (y * sampleSize + x) * 4;
          const i2 = (sy * sampleSize + sx) * 4;
          sum +=
            Math.abs(d1[i1] - d2[i2]) +
            Math.abs(d1[i1 + 1] - d2[i2 + 1]) +
            Math.abs(d1[i1 + 2] - d2[i2 + 2]);
          count++;
        }
      }
      return count > 0 ? sum / count : Number.POSITIVE_INFINITY;
    };

    let bestDx = 0;
    let bestDy = 0;
    let bestScore = evalSad(0, 0);

    // 粗探索（±22px @160 = ±70px @512 相当）
    for (let dy = -22; dy <= 22; dy += 2) {
      for (let dx = -22; dx <= 22; dx += 2) {
        const score = evalSad(dx, dy);
        if (score < bestScore) {
          bestScore = score;
          bestDx = dx;
          bestDy = dy;
        }
      }
    }

    // 密探索
    const coarseDx = bestDx;
    const coarseDy = bestDy;
    for (let dy = coarseDy - 2; dy <= coarseDy + 2; dy++) {
      for (let dx = coarseDx - 2; dx <= coarseDx + 2; dx++) {
        const score = evalSad(dx, dy);
        if (score < bestScore) {
          bestScore = score;
          bestDx = dx;
          bestDy = dy;
        }
      }
    }

    const scale = outSize / sampleSize;
    return {
      offsetX: Math.round(bestDx * scale),
      offsetY: Math.round(bestDy * scale),
    };
  } catch (_) {
    return { offsetX: 0, offsetY: 0 };
  }
}

function estimateDefaultEllipsesForTarget(target, baseImg, srcImg, offsetX = 0, offsetY = 0, outSize = 512) {
  const mode = getPartTargetMode(target);
  if (mode === 'base') return [];
  const fallback =
    mode === 'brow'
      ? [
          { cx: 0.41, cy: 0.34, rx: 0.08, ry: 0.036 },
          { cx: 0.59, cy: 0.34, rx: 0.08, ry: 0.036 },
        ]
      : mode === 'eye'
        ? [
            { cx: 0.41, cy: 0.43, rx: 0.065, ry: 0.042 },
            { cx: 0.59, cy: 0.43, rx: 0.065, ry: 0.042 },
          ]
        : [{ cx: 0.5, cy: 0.61, rx: 0.11, ry: 0.085 }];

  if (!baseImg || !srcImg || typeof document === 'undefined') {
    return fallback;
  }

  try {
    const sampleSize = 160;
    const c1 = document.createElement('canvas');
    const c2 = document.createElement('canvas');
    c1.width = sampleSize;
    c1.height = sampleSize;
    c2.width = sampleSize;
    c2.height = sampleSize;
    const ctx1 = c1.getContext('2d');
    const ctx2 = c2.getContext('2d');
    if (!ctx1 || !ctx2) return fallback;

    const r1 = getFittedSquareRect(baseImg);
    const r2 = getFittedSquareRect(srcImg);
    const sampleShiftX = (offsetX * sampleSize) / Math.max(1, outSize);
    const sampleShiftY = (offsetY * sampleSize) / Math.max(1, outSize);
    ctx1.drawImage(baseImg, r1.sx, r1.sy, r1.edge, r1.edge, 0, 0, sampleSize, sampleSize);
    ctx2.drawImage(srcImg, r2.sx, r2.sy, r2.edge, r2.edge, sampleShiftX, sampleShiftY, sampleSize, sampleSize);

    const d1 = ctx1.getImageData(0, 0, sampleSize, sampleSize).data;
    const d2 = ctx2.getImageData(0, 0, sampleSize, sampleSize).data;

    const scanCentroid = (xMinF, xMaxF, yMinF, yMaxF) => {
      const x0 = Math.floor(sampleSize * xMinF);
      const x1 = Math.floor(sampleSize * xMaxF);
      const y0 = Math.floor(sampleSize * yMinF);
      const y1 = Math.floor(sampleSize * yMaxF);
      let sumW = 0;
      let sumX = 0;
      let sumY = 0;
      let minX = x1;
      let maxX = x0;
      let minY = y1;
      let maxY = y0;
      for (let y = y0; y < y1; y++) {
        for (let x = x0; x < x1; x++) {
          const idx = (y * sampleSize + x) * 4;
          const diff =
            Math.abs(d1[idx] - d2[idx]) +
            Math.abs(d1[idx + 1] - d2[idx + 1]) +
            Math.abs(d1[idx + 2] - d2[idx + 2]);
          if (diff > 72) {
            const w = diff - 72;
            sumW += w;
            sumX += x * w;
            sumY += y * w;
            if (x < minX) minX = x;
            if (x > maxX) maxX = x;
            if (y < minY) minY = y;
            if (y > maxY) maxY = y;
          }
        }
      }
      if (sumW < 2000) return null;
      return {
        cx: sumX / sumW / sampleSize,
        cy: sumY / sumW / sampleSize,
        spanX: Math.max(0.04, (maxX - minX) / sampleSize),
        spanY: Math.max(0.03, (maxY - minY) / sampleSize),
      };
    };

    if (mode === 'eye' || mode === 'brow') {
      const yMin = mode === 'brow' ? 0.16 : 0.24;
      const yMax = mode === 'brow' ? 0.44 : 0.58;
      const left = scanCentroid(0.22, 0.49, yMin, yMax);
      const right = scanCentroid(0.51, 0.78, yMin, yMax);
      return [
        left
          ? {
              cx: left.cx,
              cy: left.cy,
              rx: Math.min(0.115, Math.max(0.05, left.spanX * 0.58)),
              ry: Math.min(0.075, Math.max(0.03, left.spanY * 0.58)),
            }
          : fallback[0],
        right
          ? {
              cx: right.cx,
              cy: right.cy,
              rx: Math.min(0.115, Math.max(0.05, right.spanX * 0.58)),
              ry: Math.min(0.075, Math.max(0.03, right.spanY * 0.58)),
            }
          : fallback[1],
      ];
    }

    const mouth = scanCentroid(0.32, 0.68, 0.48, 0.80);
    if (!mouth) return fallback;
    return [
      {
        cx: mouth.cx,
        cy: mouth.cy,
        rx: Math.min(0.20, Math.max(0.08, mouth.spanX * 0.78)),
        ry: Math.min(0.16, Math.max(0.06, mouth.spanY * 0.82)),
      },
    ];
  } catch (_) {
    return fallback;
  }
}

function buildNormalizedBaseCanvas(outSize, srcImg, baseImg, offsetX, offsetY, scalePct = 100) {
  const outCanvas = document.createElement('canvas');
  outCanvas.width = outSize;
  outCanvas.height = outSize;
  const outCtx = outCanvas.getContext('2d');
  if (!outCtx || !srcImg) return outCanvas;

  // 微縮小・位置補正で外周に隙間が出ないよう、下地に close.png を敷いてから正規化描画する
  if (baseImg) {
    const rb = getFittedSquareRect(baseImg);
    outCtx.drawImage(baseImg, rb.sx, rb.sy, rb.edge, rb.edge, 0, 0, outSize, outSize);
  }
  const r = getFittedSquareRect(srcImg);
  const scale = Math.max(0.9, Math.min(1.1, (Number(scalePct) || 100) / 100));
  const dw = outSize * scale;
  const dh = outSize * scale;
  const dx = (outSize - dw) / 2 + offsetX;
  const dy = (outSize - dh) / 2 + offsetY;
  outCtx.drawImage(srcImg, r.sx, r.sy, r.edge, r.edge, dx, dy, dw, dh);
  return outCanvas;
}

function buildCutoutPartCanvas(outSize, srcImg, ellipses, featherPx, offsetX, offsetY) {
  const outCanvas = document.createElement('canvas');
  outCanvas.width = outSize;
  outCanvas.height = outSize;
  const outCtx = outCanvas.getContext('2d');
  if (!outCtx || !srcImg) return outCanvas;

  // 1. 切り出し対象画像（1px補正付き）を描画
  const r = getFittedSquareRect(srcImg);
  outCtx.drawImage(srcImg, r.sx, r.sy, r.edge, r.edge, offsetX, offsetY, outSize, outSize);

  // 2. 複数楕円（目は2楕円、口は1楕円）のフェザー合成マスクを作成
  const maskCanvas = document.createElement('canvas');
  maskCanvas.width = outSize;
  maskCanvas.height = outSize;
  const maskCtx = maskCanvas.getContext('2d');
  if (!maskCtx) return outCanvas;

  const scaleFactor = outSize / 280;
  const scaledFeather = Math.max(0, featherPx * scaleFactor);

  maskCtx.clearRect(0, 0, outSize, outSize);
  maskCtx.globalCompositeOperation = 'source-over';
  for (const el of ellipses) {
    const cx = el.cx * outSize;
    const cy = el.cy * outSize;
    const rx = Math.max(4, el.rx * outSize);
    const ry = Math.max(4, el.ry * outSize);
    const maxR = Math.max(rx, ry);
    const innerRatio = Math.max(0.05, Math.min(0.99, 1 - scaledFeather / maxR));

    maskCtx.save();
    maskCtx.translate(cx, cy);
    maskCtx.scale(rx, ry);
    const grad = maskCtx.createRadialGradient(0, 0, innerRatio, 0, 0, 1);
    grad.addColorStop(0, 'rgba(255,255,255,1)');
    grad.addColorStop(1, 'rgba(255,255,255,0)');
    maskCtx.fillStyle = grad;
    maskCtx.beginPath();
    maskCtx.arc(0, 0, 1, 0, Math.PI * 2);
    maskCtx.fill();
    maskCtx.restore();
  }

  outCtx.globalCompositeOperation = 'destination-in';
  outCtx.drawImage(maskCanvas, 0, 0);
  outCtx.globalCompositeOperation = 'source-over';
  return outCanvas;
}

function syncPartControlsFromState() {
  const mode = getPartTargetMode(partCutoutState.target);
  const isBase = mode === 'base';
  const isDual = mode === 'eye' || mode === 'brow';
  const emoCat = extractEmotionCategoryFromFilename(partCutoutState.target);

  if (partEyeSelectorRow) {
    partEyeSelectorRow.style.display = isDual ? 'flex' : 'none';
  }
  if (partDualSelectorLabel) {
    partDualSelectorLabel.textContent = mode === 'brow' ? '調整中の眉：' : '調整中の目：';
  }
  if (partDualLeftLabel) {
    partDualLeftLabel.textContent = mode === 'brow' ? '向かって左の眉' : '向かって左の目';
  }
  if (partDualRightLabel) {
    partDualRightLabel.textContent = mode === 'brow' ? '向かって右の眉' : '向かって右の目';
  }
  if (partEllipseSlidersBox) {
    partEllipseSlidersBox.style.display = isBase ? 'none' : '';
  }
  if (partBaseScaleBox) {
    partBaseScaleBox.style.display = isBase ? '' : 'none';
  }
  if (partGuideToggleWrap) {
    partGuideToggleWrap.style.display = isBase ? 'none' : '';
  }
  const suppressEyeOverlay = shouldSuppressEyeOverlayForTarget(partCutoutState.target);
  if (btnPartOverlayCheck) {
    btnPartOverlayCheck.style.display = isBase ? '' : 'none';
    const hasOverlayAsset = suppressEyeOverlay
      ? Boolean(partCutoutState.overlayMouthImg)
      : Boolean(partCutoutState.overlayMouthImg || partCutoutState.overlayEyeImg);
    btnPartOverlayCheck.disabled = !(isBase && partCutoutState.sourceImg && hasOverlayAsset);
    if (!partCutoutState.overlayCheckTimer) {
      btnPartOverlayCheck.textContent = suppressEyeOverlay ? '👁️ 口パク重ね確認' : '👁️ 目・口重ね確認';
    }
    btnPartOverlayCheck.title = hasOverlayAsset
      ? (suppressEyeOverlay
          ? '笑顔閉じ目ベースのため既存の口パーツのみ重ねて位置ズレを保存前確認'
          : '既存の目・口パーツを重ねて位置ズレを保存前確認')
      : (suppressEyeOverlay
          ? '先に基本の口パーツを作成すると口パク重ね確認が使えます'
          : '先に基本の目・口パーツを作成すると重ね確認が使えます');
  }
  if (partPreviewHint) {
    if (isBase && suppressEyeOverlay) {
      partPreviewHint.textContent = '感情ベース絵モード（笑顔閉じ目）：実機では通常の閉じ目まばたきを抑止します。「👁️ 口パク重ね確認」で口パーツと 1px ズレがないか確認できます。';
    } else if (isBase) {
      partPreviewHint.textContent = '感情ベース絵モード：輪郭ごと正規化保存します。「👁️ 目・口重ね確認」で既存パーツと 1px ズレがないか確認できます。';
    } else if (mode === 'brow') {
      partPreviewHint.textContent = '眉モード：自動推定位置がずれている場合は、楕円枠をドラッグして両眉に合わせてください（クリックで左右切替）。';
    } else {
      partPreviewHint.textContent = 'プレビュー上の楕円をドラッグして位置調整できます（目の場合はクリックで左右切替）。';
    }
  }
  if (inputPartBaseScale) inputPartBaseScale.value = String(partCutoutState.baseScalePct);
  if (partBaseScaleVal) partBaseScaleVal.textContent = `${Number(partCutoutState.baseScalePct).toFixed(1)}%`;

  const active = partCutoutState.ellipses[partCutoutState.activeEllipseIdx] || partCutoutState.ellipses[0];
  if (active) {
    const rxPct = Math.round(active.rx * 100 * 2) / 2;
    const ryPct = Math.round(active.ry * 100 * 2) / 2;
    if (inputPartMaskRx) inputPartMaskRx.value = String(rxPct);
    if (inputPartMaskRy) inputPartMaskRy.value = String(ryPct);
    if (partMaskRxVal) partMaskRxVal.textContent = `${rxPct}%`;
    if (partMaskRyVal) partMaskRyVal.textContent = `${ryPct}%`;
  }
  if (inputPartMaskFeather) inputPartMaskFeather.value = String(partCutoutState.featherPx);
  if (partMaskFeatherVal) partMaskFeatherVal.textContent = `${partCutoutState.featherPx}px`;
  if (partOffsetLabel) partOffsetLabel.textContent = `${partCutoutState.offsetX}, ${partCutoutState.offsetY}px`;
  partActiveEllipseRadios.forEach((r) => {
    r.checked = Number(r.value) === partCutoutState.activeEllipseIdx;
  });
  const hasSrc = Boolean(partCutoutState.sourceImg);
  if (btnSaveLipsyncPart) {
    btnSaveLipsyncPart.disabled = !hasSrc;
    btnSaveLipsyncPart.textContent = isBase ? '💾 感情ベース絵を保存' : '✂️ パーツを切り出して保存';
  }
  if (btnPartBlinkPreview) btnPartBlinkPreview.disabled = !(hasSrc && partCutoutState.baseImg);
  if (btnPreviewTargetEmotion) {
    btnPreviewTargetEmotion.style.display = emoCat ? '' : 'none';
    const canPreview = Boolean(emoCat && canPreviewTargetEmotion());
    btnPreviewTargetEmotion.disabled = !canPreview;
    const disabledReason = hasSrc
      ? '未保存の変更があります。先に保存してから実機確認してください。'
      : '先に「保存」してから実機確認できます。';
    btnPreviewTargetEmotion.title = canPreview
      ? '保存済みの感情パーツをマスコットで口パク付き実機確認します'
      : disabledReason;
    if (btnPreviewTargetEmotionHint) {
      if (emoCat && !canPreview) {
        btnPreviewTargetEmotionHint.textContent = disabledReason;
        btnPreviewTargetEmotionHint.style.display = '';
      } else {
        btnPreviewTargetEmotionHint.textContent = '';
        btnPreviewTargetEmotionHint.style.display = 'none';
      }
    }
  }
}

function renderPartCutoutPreview() {
  if (!partCanvas) return;
  const ctx = partCanvas.getContext('2d');
  if (!ctx) return;
  const w = partCanvas.width || 280;
  const h = partCanvas.height || 280;
  ctx.clearRect(0, 0, w, h);

  const mode = getPartTargetMode(partCutoutState.target);
  const isBase = mode === 'base';
  const hasAnyImg = Boolean(partCutoutState.baseImg || partCutoutState.sourceImg);
  if (partCanvasEmpty) {
    partCanvasEmpty.style.display = partCutoutState.sourceImg ? 'none' : 'block';
    if (!partCutoutState.sourceImg) {
      partCanvasEmpty.textContent = isBase
        ? '「パーツを切り出す画像を選択する」から感情ベース絵を読み込んでください'
        : '「パーツを切り出す画像を選択する」から画像を読み込んでください';
    }
  }
  if (!hasAnyImg) return;

  if (partCutoutState.baseImg) {
    const r = getFittedSquareRect(partCutoutState.baseImg);
    ctx.drawImage(partCutoutState.baseImg, r.sx, r.sy, r.edge, r.edge, 0, 0, w, h);
  }

  if (partCutoutState.sourceImg && !partCutoutState.blinkShowBaseOnly) {
    const scaleToPreview = w / getPartExportSize();
    if (isBase) {
      const normLayer = buildNormalizedBaseCanvas(
        w,
        partCutoutState.sourceImg,
        partCutoutState.baseImg,
        partCutoutState.offsetX * scaleToPreview,
        partCutoutState.offsetY * scaleToPreview,
        partCutoutState.baseScalePct
      );
      ctx.drawImage(normLayer, 0, 0);

      // 目・口重ね確認プレビュー（happy 等の笑顔閉じ目ベース時は口パーツのみ 0/1 交互、それ以外は 0:ベース / 1:口 / 2:口＋閉じ目）
      if (partCutoutState.overlayCheckTimer) {
        const suppressEyeOverlay = shouldSuppressEyeOverlayForTarget(partCutoutState.target);
        const phase = suppressEyeOverlay
          ? partCutoutState.overlayCheckPhase % 2
          : partCutoutState.overlayCheckPhase % 3;
        if (phase >= 1 && partCutoutState.overlayMouthImg) {
          const rm = getFittedSquareRect(partCutoutState.overlayMouthImg);
          ctx.drawImage(partCutoutState.overlayMouthImg, rm.sx, rm.sy, rm.edge, rm.edge, 0, 0, w, h);
        }
        if (!suppressEyeOverlay && phase === 2 && partCutoutState.overlayEyeImg) {
          const re = getFittedSquareRect(partCutoutState.overlayEyeImg);
          ctx.drawImage(partCutoutState.overlayEyeImg, re.sx, re.sy, re.edge, re.edge, 0, 0, w, h);
        }
      }
    } else {
      const partLayer = buildCutoutPartCanvas(
        w,
        partCutoutState.sourceImg,
        partCutoutState.ellipses,
        partCutoutState.featherPx * (w / 280),
        partCutoutState.offsetX * scaleToPreview,
        partCutoutState.offsetY * scaleToPreview
      );
      ctx.drawImage(partLayer, 0, 0);
    }
  }

  if (!isBase && partCutoutState.sourceImg && (!togglePartGuide || togglePartGuide.checked)) {
    partCutoutState.ellipses.forEach((el, idx) => {
      const isSelected = idx === partCutoutState.activeEllipseIdx;
      ctx.save();
      ctx.beginPath();
      ctx.ellipse(el.cx * w, el.cy * h, Math.max(4, el.rx * w), Math.max(4, el.ry * h), 0, 0, Math.PI * 2);
      ctx.lineWidth = isSelected ? 2 : 1.5;
      ctx.setLineDash(isSelected ? [] : [4, 3]);
      ctx.strokeStyle = isSelected ? '#38bdf8' : 'rgba(248, 250, 252, 0.78)';
      ctx.stroke();
      ctx.restore();
    });
  }
}

function getPartExportSize() {
  if (partCutoutState.baseImg) {
    const r = getFittedSquareRect(partCutoutState.baseImg);
    return Math.min(512, Math.max(64, r.edge));
  }
  if (partCutoutState.sourceImg) {
    const r = getFittedSquareRect(partCutoutState.sourceImg);
    return Math.min(512, Math.max(64, r.edge));
  }
  return 512;
}

function stopPartOverlayCheckPreview() {
  if (partCutoutState.overlayCheckTimer) {
    clearInterval(partCutoutState.overlayCheckTimer);
    partCutoutState.overlayCheckTimer = null;
  }
  partCutoutState.overlayCheckPhase = 0;
  if (btnPartOverlayCheck) {
    btnPartOverlayCheck.textContent = shouldSuppressEyeOverlayForTarget(partCutoutState.target)
      ? '👁️ 口パク重ね確認'
      : '👁️ 目・口重ね確認';
  }
}

function stopPartBlinkPreview() {
  if (partCutoutState.blinkTimer) {
    clearInterval(partCutoutState.blinkTimer);
    partCutoutState.blinkTimer = null;
  }
  partCutoutState.blinkShowBaseOnly = false;
  if (btnPartBlinkPreview) {
    btnPartBlinkPreview.textContent = '👁️ 点滅比較';
  }
}

async function loadPartCutoutBaseImage() {
  try {
    const pack = await invoke('get_lipsync_pack');
    if (pack && typeof pack.close === 'string' && pack.close.startsWith('data:image/png')) {
      partCutoutState.baseImg = await loadImageElement(pack.close);
    } else {
      partCutoutState.baseImg = null;
    }
    const mouthSrc = pack?.mouth_open || pack?.mouth_mid || pack?.mouth_small || null;
    const eyeSrc = pack?.eye_close || pack?.eye_half || null;
    partCutoutState.overlayMouthImg =
      typeof mouthSrc === 'string' && mouthSrc.startsWith('data:image/png')
        ? await loadImageElement(mouthSrc)
        : null;
    partCutoutState.overlayEyeImg =
      typeof eyeSrc === 'string' && eyeSrc.startsWith('data:image/png')
        ? await loadImageElement(eyeSrc)
        : null;
  } catch (_) {
    partCutoutState.baseImg = null;
    partCutoutState.overlayMouthImg = null;
    partCutoutState.overlayEyeImg = null;
  }
  syncPartControlsFromState();
  renderPartCutoutPreview();
}

function resetEllipsesForCurrentTarget(autoAlign = false) {
  const outSize = getPartExportSize();
  if (autoAlign && partCutoutState.baseImg && partCutoutState.sourceImg) {
    const { offsetX, offsetY } = estimateTranslationOffset(
      partCutoutState.target,
      partCutoutState.baseImg,
      partCutoutState.sourceImg,
      outSize
    );
    partCutoutState.offsetX = offsetX;
    partCutoutState.offsetY = offsetY;
  }
  partCutoutState.ellipses = estimateDefaultEllipsesForTarget(
    partCutoutState.target,
    partCutoutState.baseImg,
    partCutoutState.sourceImg,
    partCutoutState.offsetX,
    partCutoutState.offsetY,
    outSize
  );
  partCutoutState.activeEllipseIdx = 0;
  syncPartControlsFromState();
  renderPartCutoutPreview();
}

if (partTargetSelect) {
  partTargetSelect.addEventListener('change', () => {
    stopPartOverlayCheckPreview();
    partCutoutState.target = partTargetSelect.value;
    partCutoutState.baseScalePct = 100;
    resetEllipsesForCurrentTarget(Boolean(partCutoutState.sourceImg));
  });
}

if (inputPartBaseScale) {
  inputPartBaseScale.addEventListener('input', () => {
    partCutoutState.baseScalePct = Math.max(96, Math.min(104, parseFloat(inputPartBaseScale.value) || 100));
    syncPartControlsFromState();
    renderPartCutoutPreview();
  });
}

if (btnPartScaleReset) {
  btnPartScaleReset.addEventListener('click', () => {
    partCutoutState.baseScalePct = 100;
    syncPartControlsFromState();
    renderPartCutoutPreview();
  });
}

if (btnPartOverlayCheck) {
  btnPartOverlayCheck.addEventListener('click', () => {
    if (partCutoutState.overlayCheckTimer) {
      stopPartOverlayCheckPreview();
      renderPartCutoutPreview();
      return;
    }
    stopPartBlinkPreview();
    partCutoutState.overlayCheckPhase = 1;
    btnPartOverlayCheck.textContent = '⏹️ 重ね確認停止';
    renderPartCutoutPreview();
    partCutoutState.overlayCheckTimer = setInterval(() => {
      const mod = shouldSuppressEyeOverlayForTarget(partCutoutState.target) ? 2 : 3;
      partCutoutState.overlayCheckPhase = (partCutoutState.overlayCheckPhase + 1) % mod;
      renderPartCutoutPreview();
    }, 650);
  });
}

if (btnPreviewTargetEmotion) {
  btnPreviewTargetEmotion.addEventListener('click', async () => {
    const targetName = partTargetSelect ? partTargetSelect.value : partCutoutState.target;
    const cat = extractEmotionCategoryFromFilename(targetName);
    if (!cat) return;
    const intensity = Math.max(0, Math.min(100, parseInt(inputTtsEmotionIntensity?.value ?? '100', 10)));
    const marksEnabled = toggleTtsEmotionMarks ? toggleTtsEmotionMarks.checked : true;
    try {
      await invoke('preview_emotion_expression', {
        category: cat,
        durationMs: 2600,
        marksEnabled,
        intensity,
        lipsyncDemo: true,
      });
    } catch (err) {
      console.warn('[Settings] target emotion preview failed:', err);
    }
  });
}

if (btnCopyPartPrompt) {
  btnCopyPartPrompt.addEventListener('click', async () => {
    try {
      const target = partTargetSelect ? partTargetSelect.value : partCutoutState.target;
      await copyTextToClipboard(getPartPromptText(target));
      showStatus(`${target} 用の生成プロンプトをコピーしました！`, 'success', 4000);
    } catch (err) {
      console.error('Clipboard copy failed:', err);
      showStatus('プロンプトのコピーに失敗しました', 'error');
    }
  });
}

if (btnLoadPartSource && partFileInput) {
  btnLoadPartSource.addEventListener('click', () => {
    partFileInput.value = '';
    partFileInput.click();
  });

  partFileInput.addEventListener('change', async (e) => {
    const file = e.target.files && e.target.files[0];
    if (!file) return;
    stopPartBlinkPreview();
    stopPartOverlayCheckPreview();
    partCutoutState.baseScalePct = 100;
    if (partCutoutState.sourceObjectUrl) {
      try {
        URL.revokeObjectURL(partCutoutState.sourceObjectUrl);
      } catch (_) {}
      partCutoutState.sourceObjectUrl = null;
    }
    const objUrl = URL.createObjectURL(file);
    const img = await loadImageElement(objUrl);
    if (!img) {
      try {
        URL.revokeObjectURL(objUrl);
      } catch (_) {}
      showStatus('差分画像の読み込みに失敗しました', 'error');
      return;
    }
    partCutoutState.sourceObjectUrl = objUrl;
    partCutoutState.sourceImg = img;
    partCutoutState.sourceToken += 1;
    partCutoutState.savedEditSignature = null;
    partCutoutState.offsetX = 0;
    partCutoutState.offsetY = 0;
    resetEllipsesForCurrentTarget(true);
    const alignNote =
      partCutoutState.offsetX !== 0 || partCutoutState.offsetY !== 0
        ? `（自動位置合わせ: ${partCutoutState.offsetX}, ${partCutoutState.offsetY}px）`
        : '';
    showStatus(`差分画像を読み込みました${alignNote}。楕円の位置や大きさを確認して保存してください。`, 'success', 4500);
  });
}

partActiveEllipseRadios.forEach((r) => {
  r.addEventListener('change', () => {
    if (r.checked) {
      partCutoutState.activeEllipseIdx = Math.min(partCutoutState.ellipses.length - 1, Number(r.value) || 0);
      syncPartControlsFromState();
      renderPartCutoutPreview();
    }
  });
});

if (inputPartMaskRx) {
  inputPartMaskRx.addEventListener('input', () => {
    const el = partCutoutState.ellipses[partCutoutState.activeEllipseIdx];
    if (!el) return;
    el.rx = (parseFloat(inputPartMaskRx.value) || 10) / 100;
    syncPartControlsFromState();
    renderPartCutoutPreview();
  });
}

if (inputPartMaskRy) {
  inputPartMaskRy.addEventListener('input', () => {
    const el = partCutoutState.ellipses[partCutoutState.activeEllipseIdx];
    if (!el) return;
    el.ry = (parseFloat(inputPartMaskRy.value) || 8) / 100;
    syncPartControlsFromState();
    renderPartCutoutPreview();
  });
}

if (inputPartMaskFeather) {
  inputPartMaskFeather.addEventListener('input', () => {
    partCutoutState.featherPx = parseInt(inputPartMaskFeather.value, 10) || 0;
    syncPartControlsFromState();
    renderPartCutoutPreview();
  });
}

const bindPartNudge = (btn, dx, dy, reset = false) => {
  if (!btn) return;
  btn.addEventListener('click', () => {
    if (reset) {
      partCutoutState.offsetX = 0;
      partCutoutState.offsetY = 0;
    } else {
      partCutoutState.offsetX += dx;
      partCutoutState.offsetY += dy;
    }
    syncPartControlsFromState();
    renderPartCutoutPreview();
  });
};
bindPartNudge(btnPartNudgeLeft, -1, 0);
bindPartNudge(btnPartNudgeRight, 1, 0);
bindPartNudge(btnPartNudgeUp, 0, -1);
bindPartNudge(btnPartNudgeDown, 0, 1);
bindPartNudge(btnPartNudgeReset, 0, 0, true);

if (togglePartGuide) {
  togglePartGuide.addEventListener('change', () => {
    renderPartCutoutPreview();
  });
}

if (btnPartBlinkPreview) {
  btnPartBlinkPreview.addEventListener('click', () => {
    if (partCutoutState.blinkTimer) {
      stopPartBlinkPreview();
      renderPartCutoutPreview();
      return;
    }
    stopPartOverlayCheckPreview();
    partCutoutState.blinkShowBaseOnly = false;
    btnPartBlinkPreview.textContent = '⏹️ 比較停止';
    partCutoutState.blinkTimer = setInterval(() => {
      partCutoutState.blinkShowBaseOnly = !partCutoutState.blinkShowBaseOnly;
      renderPartCutoutPreview();
    }, 450);
  });
}

if (partCanvas) {
  const getNormPoint = (evt) => {
    const rect = partCanvas.getBoundingClientRect();
    const nx = Math.max(0.02, Math.min(0.98, (evt.clientX - rect.left) / Math.max(1, rect.width)));
    const ny = Math.max(0.02, Math.min(0.98, (evt.clientY - rect.top) / Math.max(1, rect.height)));
    return { nx, ny };
  };

  partCanvas.addEventListener('pointerdown', (evt) => {
    if (!partCutoutState.sourceImg || partCutoutState.ellipses.length === 0) return;
    const { nx, ny } = getNormPoint(evt);
    let bestIdx = 0;
    let bestDist = Infinity;
    partCutoutState.ellipses.forEach((el, idx) => {
      const dist = Math.hypot(el.cx - nx, el.cy - ny);
      if (dist < bestDist) {
        bestDist = dist;
        bestIdx = idx;
      }
    });
    partCutoutState.activeEllipseIdx = bestIdx;
    partCutoutState.dragging = true;
    if (typeof partCanvas.setPointerCapture === 'function') {
      try {
        partCanvas.setPointerCapture(evt.pointerId);
      } catch (_) {}
    }
    partCutoutState.ellipses[bestIdx].cx = nx;
    partCutoutState.ellipses[bestIdx].cy = ny;
    syncPartControlsFromState();
    renderPartCutoutPreview();
  });

  partCanvas.addEventListener('pointermove', (evt) => {
    if (!partCutoutState.dragging) return;
    const active = partCutoutState.ellipses[partCutoutState.activeEllipseIdx];
    if (!active) return;
    const { nx, ny } = getNormPoint(evt);
    active.cx = nx;
    active.cy = ny;
    renderPartCutoutPreview();
  });

  const endDrag = () => {
    if (partCutoutState.dragging) {
      partCutoutState.dragging = false;
      syncPartControlsFromState();
    }
  };
  partCanvas.addEventListener('pointerup', endDrag);
  partCanvas.addEventListener('pointercancel', endDrag);
}

if (btnSaveLipsyncPart) {
  btnSaveLipsyncPart.addEventListener('click', async () => {
    if (!partCutoutState.sourceImg) {
      showStatus('先にパーツを切り出す画像を選択してください', 'error');
      return;
    }
    const targetName = partTargetSelect ? partTargetSelect.value : partCutoutState.target;
    const mode = getPartTargetMode(targetName);
    if (targetName.startsWith('emotion_') && partCutoutState.installedEmotionParts.includes(targetName)) {
      if (!window.confirm(`既存の感情パーツ「${targetName}」を上書きしてもよろしいですか？`)) {
        return;
      }
    }
    btnSaveLipsyncPart.disabled = true;
    const origText = btnSaveLipsyncPart.textContent;
    btnSaveLipsyncPart.textContent = mode === 'base' ? '保存中...' : '切り出し中...';
    try {
      const outSize = getPartExportSize();
      const outCanvas =
        mode === 'base'
          ? buildNormalizedBaseCanvas(
              outSize,
              partCutoutState.sourceImg,
              partCutoutState.baseImg,
              partCutoutState.offsetX,
              partCutoutState.offsetY,
              partCutoutState.baseScalePct
            )
          : buildCutoutPartCanvas(
              outSize,
              partCutoutState.sourceImg,
              partCutoutState.ellipses,
              partCutoutState.featherPx,
              partCutoutState.offsetX,
              partCutoutState.offsetY
            );
      const dataUrl = outCanvas.toDataURL('image/png');
      const status = await invoke('save_lipsync_image', {
        fileName: targetName,
        dataUrl,
      });
      partCutoutState.savedEditSignature = computePartEditSignature();
      renderLipsyncStatus(status);
      await loadPartCutoutBaseImage();
      showStatus(
        mode === 'base'
          ? `感情ベース絵 avatars/lipsync/${targetName} を保存しました！`
          : `avatars/lipsync/${targetName} を切り出して保存しました！`,
        'success',
        5000
      );
    } catch (err) {
      console.error('Failed to save lipsync cutout part:', err);
      showStatus(`パーツ保存エラー: ${err?.message || err}`, 'error', 5000);
    } finally {
      btnSaveLipsyncPart.textContent = origText;
      syncPartControlsFromState();
    }
  });
}

// デフォルト設定にリセット
btnResetDefaults.addEventListener('click', () => {
  if (!confirm('タイマー設定とセリフ設定を初期状態にリセットしますか？')) return;

  if (inputIdleThreshold) inputIdleThreshold.value = 180;
  if (inputActionInterval) inputActionInterval.value = 180;
  if (inputDefaultDuration) inputDefaultDuration.value = 30;
  if (inputBubbleDuration) inputBubbleDuration.value = 30;
  if (inputTouchDuration) inputTouchDuration.value = 8;
  if (toggleSoundEnabled) toggleSoundEnabled.checked = true;
  if (toggleUpdateNotifyEnabled) toggleUpdateNotifyEnabled.checked = true;
  if (inputSoundVolume) inputSoundVolume.value = 30;
  if (soundVolumeDisplay) soundVolumeDisplay.textContent = '30%';
  if (toggleTtsEnabled) toggleTtsEnabled.checked = false;
  if (inputTtsEndpointUrl) inputTtsEndpointUrl.value = 'http://127.0.0.1:8080/tts';
  if (inputTtsVoice) inputTtsVoice.value = '';
  if (inputTtsCaption) inputTtsCaption.value = '';
  if (inputTtsSpeaker) inputTtsSpeaker.value = '';
  if (inputTtsTimeout) inputTtsTimeout.value = 30;
  if (inputTtsVolume) inputTtsVolume.value = 80;
  if (toggleTtsCoordination) toggleTtsCoordination.checked = true;
  if (toggleMonologueCooldown) toggleMonologueCooldown.checked = true;
  if (ttsVolumeDisplay) ttsVolumeDisplay.textContent = '80%';
  if (inputTtsEmotionIntensity) inputTtsEmotionIntensity.value = 100;
  if (ttsEmotionIntensityDisplay) ttsEmotionIntensityDisplay.textContent = '100%';
  if (toggleTtsEmotionMarks) toggleTtsEmotionMarks.checked = true;
  if (toggleSttEnabled) toggleSttEnabled.checked = false;
  if (toggleSttAutoSend) toggleSttAutoSend.checked = false;
  if (toggleSttSilenceAutoStop) toggleSttSilenceAutoStop.checked = false;
  if (selectSttRecordingMode) selectSttRecordingMode.value = 'toggle';
  stopSttPttKeyCapture();
  setSttPttKeyValue('ControlRight');
  if (inputSttEndpointUrl) inputSttEndpointUrl.value = 'http://127.0.0.1:8081';
  if (inputSttTimeout) inputSttTimeout.value = 30;

  if (liveQuotesEnabled) liveQuotesEnabled.checked = false;
  const mainTargetRadio = document.querySelector('input[name="live-quotes-target-mode"][value="main"]');
  if (mainTargetRadio) mainTargetRadio.checked = true;
  updateLiveQuotesCustomUrlVisibility();
  if (liveQuotesCustomUrl) liveQuotesCustomUrl.value = '';
  if (liveQuotesBatchCount) liveQuotesBatchCount.value = 4;
  if (liveQuotesMinInterval) liveQuotesMinInterval.value = 60;
  if (liveQuotesDailyLimit) liveQuotesDailyLimit.value = 6;
  if (liveQuotesQuietStart) liveQuotesQuietStart.value = '22:00';
  if (liveQuotesQuietEnd) liveQuotesQuietEnd.value = '07:00';

  const stdRadio = document.querySelector('input[name="mascot-scale"][value="standard"]');
  if (stdRadio) {
    stdRadio.checked = true;
    invoke('set_mascot_scale', { scale: 'standard' }).catch(() => {});
  }

  currentQuotes = {
    touch_reactions: [
      "はーい！呼んだ？",
      "なになに〜？",
      "ここにいるよ！",
      "がんばろうね！",
      "何か聞きたいことある？",
      "えへへ、よろしくね！"
    ],
    default_idle_quotes: [
      "いつでも呼んでね！",
      "今日もいい天気だね〜",
      "お茶でも飲んで一息つこう！",
      "何か手伝えることがあったら言ってね！"
    ],
    time_specific_quotes: {
      morning: [
        "おはよう！今日も一日がんばろうね！",
        "朝の空気、気持ちいいね！深呼吸してみて！",
        "朝ごはんは食べた？しっかりエネルギー補給しよう！"
      ],
      afternoon: [
        "こんにちは！お昼からもファイトだよ！",
        "少し休憩してお茶でも飲まない？",
        "集中しててすごい！でもたまには肩の力を抜いてね。"
      ],
      evening: [
        "今日も一日お疲れさま！よくがんばったね！",
        "そろそろ夕暮れ時だね〜。今日の予定はひと段落ついた？",
        "暗くなってきたね。目を休めながら進めよう！"
      ],
      night: [
        "夜更かししすぎないようにね！",
        "もう遅い時間だから、無理せず休んでね。",
        "今日もたくさん進んだね！おやすみなさい…zzz"
      ]
    },
    videos: {
      "eating.mp4": {
        enabled: true,
        min_idle_sec: 0,
        max_idle_sec: null,
        time_ranges: ["00:00-23:59"],
        duration_sec: 20,
        weight: 2,
        quote_probability: 1.0,
        quotes: [
          "もぐもぐ…たい焼き、甘くておいしい〜！",
          "ちょっとおやつタイムにするね♪",
          "頭を使ったあとは甘いものに限るね！"
        ]
      },
      "makeup.mp4": {
        enabled: true,
        min_idle_sec: 0,
        max_idle_sec: null,
        time_ranges: ["00:00-23:59"],
        duration_sec: 20,
        weight: 1,
        quote_probability: 1.0,
        quotes: [
          "ちょっと身だしなみチェック中…♪",
          "よし、今日もバッチリかな！",
          "パタパタ…どう？似合うかな？"
        ]
      },
      "sleeping.mp4": {
        enabled: true,
        min_idle_sec: 0,
        max_idle_sec: null,
        time_ranges: ["00:00-23:59"],
        duration_sec: 40,
        weight: 1,
        quote_probability: 1.0,
        quotes: [
          "すやぁ…ちょっとだけうたた寝…",
          "ふぁ〜…少し眠くなってきちゃった…zzZ",
          "むにゃむにゃ…いつでも起こしてね…"
        ]
      },
      "smartphone.mp4": {
        enabled: true,
        min_idle_sec: 0,
        max_idle_sec: null,
        time_ranges: ["00:00-23:59"],
        duration_sec: 20,
        weight: 3,
        quote_probability: 1.0,
        quotes: [
          "スマホでちょっとトレンドチェック中〜",
          "ふむふむ、面白いニュース見つけたよ！",
          "何か新しい連絡きてないかな〜"
        ]
      },
      "waking.mp4": {
        enabled: true,
        min_idle_sec: 0,
        max_idle_sec: null,
        time_ranges: ["00:00-23:59"],
        duration_sec: 30,
        weight: 3,
        quote_probability: 1.0,
        quotes: [
          "ふぁ〜、背伸び！リフレッシュ完了！",
          "ずっと座ってたから、ちょっとストレッチ♪",
          "いつでも動けるように準備万端だよ！"
        ]
      },
      "working.mp4": {
        enabled: true,
        min_idle_sec: 0,
        max_idle_sec: null,
        time_ranges: ["00:00-23:59"],
        duration_sec: 30,
        weight: 4,
        quote_probability: 1.0,
        quotes: [
          "カタカタ…次のタスクの予習をしておくね！",
          "今のうちにちょっとメモを整理中…",
          "いつでもサポートできるように準備中だよ！"
        ]
      }
    }
  };

  renderAllQuotes();
  showStatus('初期設定の値をフォームに読み込みました。「保存して適用」を押すと反映されます。');
});

// 保存処理
btnSave.addEventListener('click', async () => {
  try {
    currentSetting.idle_threshold_sec = parseInt(inputIdleThreshold.value, 10) || 180;
    currentSetting.action_interval_sec = parseInt(inputActionInterval.value, 10) || 180;
    currentSetting.default_duration_sec = parseInt(inputDefaultDuration.value, 10) || 30;
    currentSetting.bubble_display_duration_sec = parseInt(inputBubbleDuration.value, 10) || 30;
    currentSetting.touch_reaction_duration_sec = parseInt(inputTouchDuration.value, 10) || 8;
    currentSetting.sound_enabled = toggleSoundEnabled ? toggleSoundEnabled.checked : true;
    currentSetting.sound_volume = inputSoundVolume ? parseInt(inputSoundVolume.value, 10) : 30;
    const rawTtsSpeaker = inputTtsSpeaker ? inputTtsSpeaker.value.trim() : '';
    const parsedTtsSpeaker = rawTtsSpeaker !== '' && Number.isInteger(Number(rawTtsSpeaker))
      ? Number(rawTtsSpeaker)
      : null;
    currentSetting.monologue_cooldown_enabled = toggleMonologueCooldown ? toggleMonologueCooldown.checked : true;
    const selectedTtsEngine = getSelectedTtsEngine();
    const nextTts = {
      enabled: toggleTtsEnabled ? toggleTtsEnabled.checked : false,
      endpoint_url: (inputTtsEndpointUrl?.value || '').trim() || 'http://127.0.0.1:8080/tts',
      volume: Math.max(0, Math.min(100, parseInt(inputTtsVolume?.value ?? '80', 10))),
      emotion_expression_intensity: Math.max(
        0,
        Math.min(100, parseInt(inputTtsEmotionIntensity?.value ?? '100', 10))
      ),
      emotion_marks_enabled: toggleTtsEmotionMarks ? toggleTtsEmotionMarks.checked : true,
      timeout_sec: Math.max(2, Math.min(60, parseInt(inputTtsTimeout?.value, 10) || 30)),
      voice: inputTtsVoice ? inputTtsVoice.value.trim() : '',
      caption: inputTtsCaption ? inputTtsCaption.value.trim() : '',
      speaker: parsedTtsSpeaker,
      coordination_enabled: toggleTtsCoordination ? toggleTtsCoordination.checked : true
    };
    if (selectedTtsEngine === 'speech_cpp' || ttsEngineWasExplicit) {
      nextTts.engine = selectedTtsEngine;
      nextTts.speech_model = selectSpeechModel?.value || 'irodori-tts-v5-mf:q8_0';
      nextTts.speech_device = selectSpeechDevice?.value || 'auto';
    }
    currentSetting.tts = nextTts;
    currentSetting.stt = {
      enabled: toggleSttEnabled ? toggleSttEnabled.checked : false,
      endpoint_url: (inputSttEndpointUrl?.value || '').trim() || 'http://127.0.0.1:8081',
      timeout_sec: Math.max(5, Math.min(120, parseInt(inputSttTimeout?.value, 10) || 30)),
      auto_send: toggleSttAutoSend ? toggleSttAutoSend.checked : false,
      recording_mode: selectSttRecordingMode?.value === 'ptt' ? 'ptt' : 'toggle',
      silence_auto_stop: toggleSttSilenceAutoStop ? toggleSttSilenceAutoStop.checked : false,
      ptt_key: currentSttPttKey || 'ControlRight'
    };

    const checkedTargetMode = document.querySelector('input[name="live-quotes-target-mode"]:checked');
    currentSetting.live_quotes = {
      enabled: liveQuotesEnabled ? liveQuotesEnabled.checked : false,
      target_mode: checkedTargetMode ? checkedTargetMode.value : 'main',
      custom_chat_url: liveQuotesCustomUrl ? liveQuotesCustomUrl.value.trim() : '',
      batch_count: Math.max(1, Math.min(10, parseInt(liveQuotesBatchCount?.value, 10) || 4)),
      min_interval_min: Math.max(10, parseInt(liveQuotesMinInterval?.value, 10) || 60),
      daily_limit: Math.max(1, parseInt(liveQuotesDailyLimit?.value, 10) || 6),
      quiet_hours_start: (liveQuotesQuietStart?.value || '22:00').trim() || '22:00',
      quiet_hours_end: (liveQuotesQuietEnd?.value || '07:00').trim() || '07:00'
    };

    await invoke('save_plugin_configs', {
      setting: currentSetting,
      quotes: currentQuotes
    });

    if (selectedTtsEngine === 'speech_cpp') {
      invoke('reconfigure_speech_host', {
        model: nextTts.speech_model,
        device: nextTts.speech_device,
      }).catch(() => {});
    }

    const checkedScale = document.querySelector('input[name="mascot-scale"]:checked');
    if (checkedScale) {
      await invoke('set_mascot_scale', { scale: checkedScale.value });
    }

    if (toggleUpdateNotifyEnabled) {
      await invoke('set_update_notify_enabled', { enabled: toggleUpdateNotifyEnabled.checked });
    }

    if (
      activeProviderInfo.capabilities &&
      activeProviderInfo.capabilities.syncs_avatar_name_from_session === false &&
      inputAvatarNameManual
    ) {
      const nextAvatarName = inputAvatarNameManual.value.trim();
      await invoke('set_avatar_name', { name: nextAvatarName });
    }

    if (
      activeProviderInfo.capabilities &&
      activeProviderInfo.capabilities.supports_custom_session_url === true &&
      inputDefaultSessionUrl
    ) {
      const rawDefaultUrl = inputDefaultSessionUrl.value.trim();
      await invoke('set_default_session_url', { url: rawDefaultUrl });
    }

    if (toggleMcpEnabled && inputMcpPort) {
      const mcpPort = parseInt(inputMcpPort.value, 10);
      if (!Number.isInteger(mcpPort) || mcpPort < 1024 || mcpPort > 65535) {
        showStatus('MCP ポート番号は 1024〜65535 の範囲で指定してください', 'error');
        return;
      }
      const mcpStatus = await invoke('update_mcp_config', {
        enabled: toggleMcpEnabled.checked,
        port: mcpPort,
        stageBridgeEnabled: toggleStageBridgeEnabled ? toggleStageBridgeEnabled.checked : false
      });
      renderMcpStatus(mcpStatus);
      if (mcpStatus && mcpStatus.last_error) {
        showStatus(`MCP サーバー起動エラー: ${mcpStatus.last_error}`, 'error');
        return;
      }
    }

    showStatus('設定を保存してマスコットへ適用しました！', 'success');
  } catch (err) {
    console.error('Failed to save configs:', err);
    showStatus(`保存エラー: ${err}`, 'error');
  }
});

// キャンセル / 閉じる
btnCancel.addEventListener('click', async () => {
  stopSttPttKeyCapture();
  if (isSttTestRecording && sttTestRecorder) {
    isSttTestRecording = false;
    try { await sttTestRecorder.cancel(); } catch (_) {}
  }
  try {
    await invoke('close_settings_window');
  } catch (err) {
    console.warn(err);
    window.close();
  }
});

// ==========================================
// MCP サーバー連携UIロジック (Issue #86)
// ==========================================
function buildMcpConfigSnippet(port, token) {
  const defaultPort = activeProviderInfo.default_mcp_port || 18765;
  const serverKey = `${activeProviderInfo.key || 'muse'}-mascot`;
  const safePort = Number.isInteger(Number(port)) && Number(port) >= 1024 && Number(port) <= 65535
    ? Number(port)
    : defaultPort;
  const safeToken = (token && String(token).trim()) ? String(token).trim() : '<保存すると自動生成されます>';
  return JSON.stringify({
    mcpServers: {
      [serverKey]: {
        serverUrl: `http://127.0.0.1:${safePort}/mcp`,
        headers: {
          Authorization: `Bearer ${safeToken}`
        }
      }
    }
  }, null, 2);
}

function updateMcpSnippetPreview() {
  const defaultPort = activeProviderInfo.default_mcp_port || 18765;
  const portVal = inputMcpPort ? parseInt(inputMcpPort.value, 10) : defaultPort;
  const tokenVal = inputMcpToken ? inputMcpToken.value : '';
  const safePort = Number.isInteger(portVal) && portVal >= 1024 && portVal <= 65535 ? portVal : defaultPort;
  if (mcpEndpointDisplayEl) {
    mcpEndpointDisplayEl.textContent = `http://127.0.0.1:${safePort}/mcp`;
  }
  if (mcpConfigSnippetEl) {
    mcpConfigSnippetEl.value = buildMcpConfigSnippet(safePort, tokenVal);
  }
}

if (btnFillCurrentSessionUrl) {
  btnFillCurrentSessionUrl.addEventListener('click', async () => {
    try {
      btnFillCurrentSessionUrl.disabled = true;
      btnFillCurrentSessionUrl.textContent = '取得中...';
      const status = await invoke('get_session_status');
      const curUrl = status && typeof status.url === 'string' ? status.url.trim() : '';
      if (curUrl && curUrl.startsWith('https://gemini.google.com/')) {
        if (inputDefaultSessionUrl) inputDefaultSessionUrl.value = curUrl;
        showStatus('現在開いている Gemini ページ URL を反映しました', 'success');
      } else {
        showStatus('有効な Gemini URL（https://gemini.google.com/...）を取得できませんでした', 'error');
      }
    } catch (err) {
      showStatus(`URL 取得エラー: ${err}`, 'error');
    } finally {
      btnFillCurrentSessionUrl.disabled = false;
      btnFillCurrentSessionUrl.textContent = '📍 今開いているページを登録';
    }
  });
}

function renderMcpStatus(status) {
  if (!status) return;
  if (toggleMcpEnabled) {
    toggleMcpEnabled.checked = !!status.enabled;
  }
  if (toggleStageBridgeEnabled) {
    toggleStageBridgeEnabled.checked = !!status.stage_bridge_enabled;
  }
  if (inputMcpPort && status.port) {
    inputMcpPort.value = String(status.port);
  }
  if (inputMcpToken) {
    inputMcpToken.value = status.auth_token || '';
  }
  if (mcpStatusBadgeEl) {
    mcpStatusBadgeEl.classList.remove('is-running', 'is-stopped', 'is-error');
    if (status.last_error) {
      mcpStatusBadgeEl.classList.add('is-error');
      mcpStatusBadgeEl.textContent = 'エラー';
    } else if (status.running) {
      mcpStatusBadgeEl.classList.add('is-running');
      mcpStatusBadgeEl.textContent = '稼働中';
    } else {
      mcpStatusBadgeEl.classList.add('is-stopped');
      mcpStatusBadgeEl.textContent = '停止中';
    }
  }
  if (mcpErrorDisplayEl) {
    if (status.last_error) {
      mcpErrorDisplayEl.textContent = status.last_error;
      mcpErrorDisplayEl.style.display = 'block';
    } else {
      mcpErrorDisplayEl.textContent = '';
      mcpErrorDisplayEl.style.display = 'none';
    }
  }
  updateMcpSnippetPreview();
}

async function refreshMcpStatus() {
  if (!toggleMcpEnabled) return;
  try {
    const status = await invoke('get_mcp_status');
    renderMcpStatus(status);
  } catch (err) {
    console.warn('get_mcp_status failed:', err);
    updateMcpSnippetPreview();
  }
}

if (inputMcpPort) {
  inputMcpPort.addEventListener('input', updateMcpSnippetPreview);
}

if (btnRegenerateMcpToken) {
  btnRegenerateMcpToken.addEventListener('click', async () => {
    try {
      const status = await invoke('regenerate_mcp_token');
      renderMcpStatus(status);
      showStatus('MCP 認証トークンを再生成しました（mcp_config.json の更新を忘れずに）', 'success');
    } catch (err) {
      showStatus(`トークン再生成エラー: ${err}`, 'error');
    }
  });
}

if (btnCopyMcpSnippet) {
  btnCopyMcpSnippet.addEventListener('click', async () => {
    try {
      const text = mcpConfigSnippetEl ? mcpConfigSnippetEl.value : buildMcpConfigSnippet(inputMcpPort?.value, inputMcpToken?.value);
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
      } else if (mcpConfigSnippetEl) {
        mcpConfigSnippetEl.select();
        document.execCommand('copy');
      }
      showStatus('mcp_config.json スニペットをコピーしました！', 'success');
    } catch (err) {
      showStatus(`コピーに失敗しました: ${err}`, 'error');
    }
  });
}

if (btnExportStageManifest) {
  btnExportStageManifest.addEventListener('click', async () => {
    try {
      btnExportStageManifest.disabled = true;
      const savedPath = await invoke('export_stage_manifest');
      showStatus(`stage_manifest.json を書き出しました: ${savedPath}`, 'success');
    } catch (err) {
      showStatus(`stage_manifest.json 書き出しエラー: ${err}`, 'error');
    } finally {
      btnExportStageManifest.disabled = false;
    }
  });
}

if (btnRevokeStageDropApprovals) {
  btnRevokeStageDropApprovals.addEventListener('click', async () => {
    const confirmed = window.confirm(
      'ドラッグ＆ドロップ参加で承認済みの AI on Stage 記録と、発行済みの短命トークンをすべて取り消しますか？\n\n' +
      '次回 AI on Stage へドロップする際は、もう一度初回承認ダイアログが表示されます。'
    );
    if (!confirmed) return;
    try {
      btnRevokeStageDropApprovals.disabled = true;
      await invoke('revoke_stage_drop_approvals_cmd');
      showStatus('承認済み AI on Stage と短命トークンをすべて取り消しました。', 'success');
    } catch (err) {
      showStatus(`承認取り消しエラー: ${err}`, 'error');
    } finally {
      btnRevokeStageDropApprovals.disabled = false;
    }
  });
}

// ==========================================
// Issue #163: AI on Stage ホスティング版（外部会場登録・手動接続）
// ==========================================
let latestStagePushStatus = { running: false, phase: 'idle', venue_id: null, venue_name: null, connection_gen: 0 };
let latestStageVenues = [];
let latestAppliedConnectionGen = 0;
let stageVenueOpSeq = 0;
let stageVenueLastEditedHost = '';

function extractStageUrlHostSafe(rawUrl) {
  try {
    return new URL(String(rawUrl || '').trim()).hostname.toLowerCase();
  } catch (_) {
    return '';
  }
}

function formatStagePushPhaseBadge(st) {
  if (!st) return '未接続';
  switch (st.phase) {
    case 'joining': return '申請中…';
    case 'awaiting_approval': return '承認待ち';
    case 'observer': return '見学承認（ロビー）';
    case 'participating': return '発言可能（参加中）';
    case 'rejected': return '拒否';
    case 'revoked': return '承認取消 / 退出';
    case 'closed': return '閉場';
    case 'auth_error': return '認証エラー';
    case 'error': return '停止（エラー）';
    default: return '未接続';
  }
}

function renderStagePushStatus(st) {
  const next = st || { running: false, phase: 'idle', venue_id: null, venue_name: null, connection_gen: 0 };
  const nextGen = Number(next.connection_gen || 0);
  // 古い世代のスナップショットが新しいイベント状態を巻き戻さないよう破棄する
  if (nextGen > 0 && nextGen < latestAppliedConnectionGen) {
    return;
  }
  if (nextGen > latestAppliedConnectionGen) {
    latestAppliedConnectionGen = nextGen;
  }
  latestStagePushStatus = next;
  if (stagePushStatusBadge) {
    const label = formatStagePushPhaseBadge(latestStagePushStatus);
    stagePushStatusBadge.textContent = latestStagePushStatus.venue_name && latestStagePushStatus.phase !== 'idle'
      ? `${latestStagePushStatus.venue_name}: ${label}`
      : label;
  }
  if (stagePushStatusDetail && latestStagePushStatus.last_message) {
    stagePushStatusDetail.textContent = latestStagePushStatus.last_message;
  }
  if (btnStagePushLeave) {
    btnStagePushLeave.disabled = !latestStagePushStatus.running;
  }
  if (btnStagePushReapply) {
    const canReapply = !latestStagePushStatus.running
      && Boolean(latestStagePushStatus.venue_id)
      && ['rejected', 'revoked', 'closed', 'auth_error', 'error'].includes(latestStagePushStatus.phase);
    btnStagePushReapply.style.display = canReapply ? '' : 'none';
  }
  renderStageVenuesList(latestStageVenues);
}

function renderStageVenuesList(venues) {
  latestStageVenues = Array.isArray(venues) ? venues : [];
  if (!stageVenuesListEl) return;
  stageVenuesListEl.innerHTML = '';
  if (latestStageVenues.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'form-hint';
    empty.textContent = '登録済みの外部会場はまだありません。下の「➕ 外部会場を登録」から招待文を貼り付けるか手入力で追加してください。';
    stageVenuesListEl.appendChild(empty);
    return;
  }
  for (const v of latestStageVenues) {
    const row = document.createElement('div');
    row.style.cssText = 'display:flex; align-items:center; justify-content:space-between; gap:8px; padding:8px 10px; border-radius:8px; background:rgba(15,23,42,0.55); border:1px solid rgba(148,163,184,0.2);';

    const info = document.createElement('div');
    info.style.cssText = 'min-width:0; flex:1;';
    const title = document.createElement('div');
    title.style.cssText = 'font-weight:600; font-size:12.5px; color:#f8fafc;';
    const isConnectedHere = latestStagePushStatus.running && latestStagePushStatus.venue_id === v.id;
    title.textContent = isConnectedHere ? `● ${v.name}（接続中）` : v.name;

    const meta = document.createElement('div');
    meta.style.cssText = 'font-size:11px; color:#94a3b8; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;';
    meta.textContent = `${v.url}  |  トークン: ${v.token_masked}`;
    info.appendChild(title);
    info.appendChild(meta);

    const actions = document.createElement('div');
    actions.style.cssText = 'display:flex; gap:6px; flex-shrink:0;';

    const btnConnect = document.createElement('button');
    btnConnect.type = 'button';
    btnConnect.className = isConnectedHere ? 'btn btn-secondary btn-sm' : 'btn btn-primary btn-sm';
    btnConnect.textContent = isConnectedHere ? '接続中' : (latestStagePushStatus.running ? '🔀 切替' : '🚀 参加');
    btnConnect.disabled = isConnectedHere;
    btnConnect.addEventListener('click', () => handleConnectStageVenue(v));

    const btnEdit = document.createElement('button');
    btnEdit.type = 'button';
    btnEdit.className = 'btn btn-secondary btn-sm';
    btnEdit.textContent = '✏️ 編集';
    btnEdit.addEventListener('click', () => {
      if (stageVenueEditId) stageVenueEditId.value = v.id;
      if (stageVenueNameInput) stageVenueNameInput.value = v.name;
      if (stageVenueUrlInput) stageVenueUrlInput.value = v.url;
      if (stageVenueTokenInput) stageVenueTokenInput.value = '';
      stageVenueLastEditedHost = extractStageUrlHostSafe(v.url);
      if (stageVenueFormDetails) stageVenueFormDetails.open = true;
      showStatus(`「${v.name}」を編集中です（トークン更新時は新しいトークンを入力してください）。`, 'info');
    });

    const btnDel = document.createElement('button');
    btnDel.type = 'button';
    btnDel.className = 'btn btn-secondary btn-sm';
    btnDel.textContent = '🗑️';
    btnDel.title = 'この会場を削除';
    btnDel.addEventListener('click', async () => {
      if (!window.confirm(`外部会場「${v.name}」を登録から削除しますか？`)) return;
      try {
        await invoke('delete_stage_venue', { venueId: v.id });
        await refreshStageVenuesAndStatus();
        showStatus(`会場「${v.name}」を削除しました。`, 'success');
      } catch (err) {
        showStatus(`会場削除エラー: ${err}`, 'error');
      }
    });

    actions.appendChild(btnConnect);
    actions.appendChild(btnEdit);
    actions.appendChild(btnDel);
    row.appendChild(info);
    row.appendChild(actions);
    stageVenuesListEl.appendChild(row);
  }
}

async function handleConnectStageVenue(venue) {
  if (latestStagePushStatus.running && latestStagePushStatus.venue_id !== venue.id) {
    const prevName = latestStagePushStatus.venue_name || '現在の会場';
    const ok = window.confirm(
      `現在接続中の「${prevName}」から退出して、「${venue.name}」へ切り替えますか？\n\n` +
      'キャンセルすると現在の会場への接続を維持します。'
    );
    if (!ok) return;
  }
  const myOpSeq = ++stageVenueOpSeq;
  try {
    const joinMessage = stageVenueJoinMessage ? stageVenueJoinMessage.value.trim() : '';
    const hideSingleMascot = Boolean(stageVenueHideMascot && stageVenueHideMascot.checked);
    const msg = await invoke('connect_remote_stage_venue', {
      venueId: venue.id,
      displayName: null,
      joinMessage: joinMessage || null,
      hideSingleMascot,
    });
    if (myOpSeq === stageVenueOpSeq) {
      showStatus(msg || `「${venue.name}」へ参加申請しました。`, 'success');
    }
    await refreshStageVenuesAndStatus();
  } catch (err) {
    if (myOpSeq === stageVenueOpSeq) {
      showStatus(`会場接続エラー: ${err}`, 'error');
    }
    await refreshStageVenuesAndStatus();
  }
}

async function refreshStageVenuesAndStatus() {
  if (!stageVenuesListEl) return;
  try {
    const [venues, st] = await Promise.all([
      invoke('list_stage_venues').catch(() => []),
      invoke('get_stage_push_status').catch(() => null),
    ]);
    renderStageVenuesList(venues);
    if (st) renderStagePushStatus(st);
  } catch (_) {}
}

if (btnStageParseInvite) {
  btnStageParseInvite.addEventListener('click', async () => {
    const raw = stageVenueInvitePaste ? stageVenueInvitePaste.value.trim() : '';
    if (!raw) {
      showStatus('招待文を貼り付けてから抽出ボタンを押してください。', 'error');
      return;
    }
    try {
      const parsed = await invoke('parse_stage_venue_invite_cmd', { rawText: raw });
      if (parsed && parsed.name && stageVenueNameInput) stageVenueNameInput.value = parsed.name;
      if (parsed && parsed.url && stageVenueUrlInput) {
        stageVenueUrlInput.value = parsed.url;
        stageVenueLastEditedHost = extractStageUrlHostSafe(parsed.url);
      }
      if (parsed && parsed.token && stageVenueTokenInput) {
        stageVenueTokenInput.value = parsed.token;
        // 抽出後は平文トークンが招待文欄に残らないよう即クリアする
        if (stageVenueInvitePaste) stageVenueInvitePaste.value = '';
      }
      const warnings = Array.isArray(parsed?.warnings) ? parsed.warnings : [];
      if (parsed && (parsed.url || parsed.token)) {
        const hostLabel = parsed.host ? `（ホスト: ${parsed.host}）` : '';
        if (warnings.length > 0) {
          showStatus(`⚠️ 抽出しました${hostLabel}。${warnings.join(' / ')}`, 'error');
        } else {
          showStatus(`招待文から抽出しました${hostLabel}。会場名・URL を確認して「💾 会場を保存」を押してください。`, 'success');
        }
      } else {
        showStatus('HTTPS URL またはトークンを抽出できませんでした。手入力で確認してください。', 'error');
      }
    } catch (err) {
      showStatus(`招待文の解析に失敗しました: ${err}`, 'error');
    }
  });
}

if (btnStageVenueSave) {
  btnStageVenueSave.addEventListener('click', async () => {
    const id = stageVenueEditId ? (stageVenueEditId.value.trim() || null) : null;
    const name = stageVenueNameInput ? stageVenueNameInput.value.trim() : '';
    const url = stageVenueUrlInput ? stageVenueUrlInput.value.trim() : '';
    const token = stageVenueTokenInput ? (stageVenueTokenInput.value.trim() || null) : null;
    try {
      btnStageVenueSave.disabled = true;
      const saved = await invoke('upsert_stage_venue', { id, name, url, token });
      if (stageVenueEditId) stageVenueEditId.value = '';
      if (stageVenueNameInput) stageVenueNameInput.value = '';
      if (stageVenueUrlInput) stageVenueUrlInput.value = '';
      if (stageVenueTokenInput) stageVenueTokenInput.value = '';
      if (stageVenueInvitePaste) stageVenueInvitePaste.value = '';
      await refreshStageVenuesAndStatus();
      showStatus(`外部会場「${saved.name}」を保存しました。`, 'success');
    } catch (err) {
      showStatus(`会場保存エラー: ${err}`, 'error');
    } finally {
      btnStageVenueSave.disabled = false;
    }
  });
}

if (btnStageVenueReset) {
  btnStageVenueReset.addEventListener('click', () => {
    if (stageVenueEditId) stageVenueEditId.value = '';
    if (stageVenueNameInput) stageVenueNameInput.value = '';
    if (stageVenueUrlInput) stageVenueUrlInput.value = '';
    if (stageVenueTokenInput) stageVenueTokenInput.value = '';
    if (stageVenueInvitePaste) stageVenueInvitePaste.value = '';
  });
}

if (stageVenueUrlInput) {
  stageVenueUrlInput.addEventListener('input', () => {
    const nextHost = extractStageUrlHostSafe(stageVenueUrlInput.value);
    if (
      stageVenueLastEditedHost
      && nextHost
      && nextHost !== stageVenueLastEditedHost
      && stageVenueTokenInput
      && stageVenueTokenInput.value
    ) {
      stageVenueTokenInput.value = '';
      showStatus('URL のホストが変更されたため、安全のため入力中のトークンをクリアしました。新しいトークンを入力してください。', 'info');
    }
  });
}

if (btnStagePushLeave) {
  btnStagePushLeave.addEventListener('click', async () => {
    const myOpSeq = ++stageVenueOpSeq;
    try {
      btnStagePushLeave.disabled = true;
      const confirmed = await invoke('stop_stage_push_participation');
      await refreshStageVenuesAndStatus();
      if (myOpSeq === stageVenueOpSeq) {
        if (confirmed === false) {
          showStatus(
            'クライアント側の待機を停止しました（サーバーへの退出応答は未達。会場側ではタイムアウトまで在席表示が残る場合があります）。',
            'error'
          );
        } else {
          showStatus('会場から退出しました。', 'success');
        }
      }
    } catch (err) {
      if (myOpSeq === stageVenueOpSeq) {
        showStatus(`退出エラー: ${err}`, 'error');
      }
    }
  });
}

if (btnStagePushReapply) {
  btnStagePushReapply.addEventListener('click', async () => {
    const vid = latestStagePushStatus.venue_id;
    const venue = latestStageVenues.find((v) => v.id === vid);
    if (!venue) {
      showStatus('再申請先の会場が見つかりません。会場一覧から選択してください。', 'error');
      return;
    }
    await handleConnectStageVenue(venue);
  });
}

if (typeof listen === 'function') {
  try {
    listen('stage:push_status', (event) => {
      if (event && event.payload) renderStagePushStatus(event.payload);
    });
  } catch (_) {}
}
refreshStageVenuesAndStatus();

async function refreshChallengeGateStatus() {
  if (!challengeGateStatusText) return;
  try {
    const st = await invoke('get_challenge_status');
    if (st && st.blocked) {
      challengeGateStatusText.textContent = `⚠️ 現在停止中（種別: ${st.kind || 'unknown'} / 理由: ${st.reason || '確認画面検知'}）。セッション画面で確認完了後、トレイの「確認完了・連携を再開」を優先してください。誤検知で復帰できない場合のみ右のボタンで強制解除できます。`;
    } else {
      challengeGateStatusText.textContent = '通常状態（停止中ではありません）。通常はトレイの「確認完了・連携を再開」をご利用ください。UI変更等による誤検知で解除できない場合のみ緊急復帰を使用してください。';
    }
  } catch (_) {}
}

if (btnForceResumeChallenge) {
  btnForceResumeChallenge.addEventListener('click', async () => {
    const confirmed = window.confirm(
      '⚠️ 確認画面検知（ChallengeGate）の停止状態を強制解除しますか？\n\n' +
      'CAPTCHA や本人確認画面が表示されたまま強制解除すると、アカウント保護上のリスクがあります。\n' +
      'セッション画面が正常に使えること（または誤検知であること）を確認したうえでのみ実行してください。'
    );
    if (!confirmed) return;
    try {
      const res = await invoke('force_resume_after_challenge');
      showStatus(res?.message || '確認画面停止を強制解除しました', 'success');
      await refreshChallengeGateStatus();
    } catch (err) {
      showStatus(`強制解除エラー: ${err}`, 'error');
    }
  });
}

// 初期ロード
document.addEventListener('DOMContentLoaded', () => {
  loadConfigs();
  loadAvatarDirInfo();
  loadLipsyncSourceVideos();
  refreshLipsyncStatus();
  loadPartCutoutBaseImage();
  refreshChallengeGateStatus();

  // クイック入力バーなど外部からの録音方式変更を即座に同期 (Issue #84)
  if (window.__TAURI__?.event?.listen) {
    window.__TAURI__.event.listen('speech-setup-progress', (event) => {
      const payload = event?.payload || {};
      if (speechSetupProgressWrap) speechSetupProgressWrap.style.display = 'flex';
      if (speechSetupProgressBar && typeof payload.percent === 'number') {
        speechSetupProgressBar.style.width = `${Math.max(0, Math.min(100, payload.percent))}%`;
      }
      if (speechSetupProgressText && payload.message) {
        speechSetupProgressText.textContent = payload.message;
      }
    });
    window.__TAURI__.event.listen('voice-design-setup-progress', (event) => {
      const payload = event?.payload || {};
      if (voiceDesignProgressWrap) voiceDesignProgressWrap.style.display = 'flex';
      if (voiceDesignProgressBar && typeof payload.percent === 'number') {
        voiceDesignProgressBar.style.width = `${Math.max(0, Math.min(100, payload.percent))}%`;
      }
      if (voiceDesignProgressText && payload.message) {
        voiceDesignProgressText.textContent = payload.message;
      }
    });
    window.__TAURI__.event.listen('settings-updated', async () => {
      try {
        const res = await invoke('get_plugin_configs');
        const sttCfg = res?.setting?.stt;
        if (sttCfg && typeof sttCfg === 'object') {
          currentSetting.stt = { ...(currentSetting.stt || {}), ...sttCfg };
          if (selectSttRecordingMode) {
            selectSttRecordingMode.value = sttCfg.recording_mode === 'ptt' ? 'ptt' : 'toggle';
          }
        }
      } catch (_) {}
    });
  }
});
