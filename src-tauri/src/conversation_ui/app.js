(function (globalScope) {
  'use strict';

  const REASON_LABELS = {
    stop_no_prefix: 'Prefixなしのため終了',
    stop_ambiguous_prefix: '曖昧なPrefixのため停止',
    stop_self_addressed: '自己宛てPrefixのため停止',
    stop_empty_body: '本文が空のため停止',
    max_rounds_reached: '往復上限で完了',
    user_stopped: '手動停止',
    user_stopped_during_send: '送信中に手動停止（送信済みの可能性あり）',
    send_uncertain: '送信結果不明で停止',
    reply_error: '返信取得エラーで停止',
    reply_timeout: '返信待ちタイムアウトで停止',
    challenge_blocked: '確認画面検知で停止',
    storage_write_failed: '会話ログ保存失敗で停止',
    host_shutdown: 'ホスト終了で停止',
  };

  function getCsrfToken(doc) {
    const meta = doc.querySelector('meta[name="conversation-csrf"]');
    return meta ? (meta.getAttribute('content') || '') : '';
  }

  function formatTime(isoStr) {
    if (!isoStr || typeof isoStr !== 'string') return '';
    const d = new Date(isoStr);
    if (Number.isNaN(d.getTime())) return isoStr;
    const pad = (n) => String(n).padStart(2, '0');
    return `${d.getFullYear()}/${pad(d.getMonth() + 1)}/${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  }

  function formatTargetBadge(target) {
    if (target === 'gemini') return { text: '→ Gemini', cls: 'gemini' };
    if (target === 'muse') return { text: '→ Muse', cls: 'muse' };
    if (target === 'human') return { text: '→ あなた', cls: 'human' };
    return { text: '宛先なし（終了）', cls: 'end' };
  }

  function formatReasonLabel(reason) {
    if (!reason) return '終了';
    return REASON_LABELS[reason] || String(reason);
  }

  function isErrorReason(reason) {
    return (
      reason === 'send_uncertain' ||
      reason === 'user_stopped_during_send' ||
      reason === 'reply_error' ||
      reason === 'reply_timeout' ||
      reason === 'challenge_blocked' ||
      reason === 'storage_write_failed'
    );
  }

  function isNearBottom(el) {
    if (!el) return true;
    const remaining = el.scrollHeight - el.scrollTop - el.clientHeight;
    return remaining <= 48;
  }

  function renderStage(doc, container, participants, displayNames, runtimeState) {
    if (!container) return;
    const list = Array.isArray(participants) && participants.length > 0 ? participants : ['muse', 'gemini'];
    container.textContent = '';
    container.classList.toggle('multi-4', list.length >= 3);

    const activeSpeaker = runtimeState && runtimeState.running ? runtimeState.active_speaker : null;
    const phase = runtimeState && runtimeState.running ? runtimeState.phase : 'idle';
    const isStopped = runtimeState && !runtimeState.running && runtimeState.last_stop_reason;

    for (const pid of list) {
      const slot = doc.createElement('div');
      const isActive = activeSpeaker === pid;
      slot.className = `mascot-slot role-${pid}`;
      if (isActive) slot.classList.add('is-active');
      if (isStopped && !isActive) slot.classList.add('is-stopped');
      slot.setAttribute('data-participant-id', pid);

      const av = doc.createElement('div');
      av.className = 'av-circle';
      const labelName = (displayNames && displayNames[pid]) || (pid === 'muse' ? 'ラッキー' : pid === 'gemini' ? 'Gemini' : pid);
      av.textContent = labelName.slice(0, 2);

      const nameEl = doc.createElement('div');
      nameEl.className = `m-name ${pid}`;
      nameEl.textContent = labelName;

      const pill = doc.createElement('div');
      pill.className = 'm-pill';
      if (isActive) {
        if (phase === 'sending') pill.textContent = '送信中…';
        else if (phase === 'waiting_reply') pill.textContent = '思考・返信待ち…';
        else pill.textContent = '発話中';
      } else if (runtimeState && runtimeState.running) {
        pill.textContent = '待機中';
      } else if (isStopped) {
        pill.textContent = '停止';
      } else {
        pill.textContent = '待機中';
      }

      slot.appendChild(av);
      slot.appendChild(nameEl);
      slot.appendChild(pill);
      container.appendChild(slot);
    }
  }

  function renderThreadDetail(doc, els, threadData, runtimeState) {
    if (!els || !els.resList) return;
    const scrollEl = els.boardScroll;
    const shouldStickBottom = isNearBottom(scrollEl);

    if (!threadData || !threadData.meta) {
      if (els.threadTitle) {
        els.threadTitle.textContent = 'スレッドを選択するか、左のフォームからお題を入力して開始してください';
      }
      if (els.threadMetaLine) els.threadMetaLine.textContent = '';
      els.resList.textContent = '';
      if (els.stopBanner) els.stopBanner.classList.add('hidden');
      if (els.footerThreadId) els.footerThreadId.textContent = '';
      return;
    }

    const meta = threadData.meta;
    const posts = Array.isArray(threadData.posts) ? threadData.posts : [];
    const maxRounds = meta.max_rounds || 5;

    if (els.threadTitle) {
      els.threadTitle.textContent = meta.title || meta.topic || meta.thread_id;
    }
    if (els.threadMetaLine) {
      const names = meta.display_names || {};
      const pLabels = (meta.participants || ['muse', 'gemini']).map((p) => names[p] || p).join(' ⇄ ');
      els.threadMetaLine.textContent = `参加: ${pLabels} ／ 上限: ${maxRounds}往復 ／ 開始: ${formatTime(meta.created_at)}`;
    }
    if (els.footerThreadId) {
      els.footerThreadId.textContent = `thread_id: ${meta.thread_id}`;
    }

    els.resList.textContent = '';
    const isRunningThis = Boolean(runtimeState && runtimeState.running && runtimeState.thread_id === meta.thread_id);

    posts.forEach((post, idx) => {
      const card = doc.createElement('article');
      card.className = 'res';
      if (isRunningThis && idx === posts.length - 1) {
        card.classList.add('is-active');
      }

      const head = doc.createElement('div');
      head.className = 'res-head';

      const noEl = doc.createElement('span');
      noEl.className = 'res-no';
      noEl.textContent = String(post.res_no || idx + 1);

      const nameEl = doc.createElement('span');
      nameEl.className = `res-name ${post.speaker || ''}`;
      nameEl.textContent = post.speaker_name || post.speaker || 'unknown';

      const targetInfo = formatTargetBadge(post.target);
      const targetEl = doc.createElement('span');
      targetEl.className = `res-target ${targetInfo.cls}`;
      targetEl.textContent = targetInfo.text;

      const timeEl = doc.createElement('span');
      timeEl.className = 'res-time';
      timeEl.textContent = `${formatTime(post.created_at)} ・ ${post.round || 1}/${maxRounds}往復`;

      const rawBtn = doc.createElement('button');
      rawBtn.type = 'button';
      rawBtn.className = 'res-raw-btn';
      rawBtn.textContent = '生テキスト';

      head.appendChild(noEl);
      head.appendChild(nameEl);
      head.appendChild(targetEl);
      head.appendChild(timeEl);
      head.appendChild(rawBtn);

      const bodyEl = doc.createElement('div');
      bodyEl.className = 'res-body';
      bodyEl.textContent = typeof post.body === 'string' ? post.body : '';

      const rawBox = doc.createElement('div');
      rawBox.className = 'res-raw-box hidden';
      const decisionLabel = post.prefix_decision ? `[判定: ${post.prefix_decision}]\n` : '';
      rawBox.textContent = `${decisionLabel}${typeof post.raw_text === 'string' ? post.raw_text : ''}`;

      rawBtn.addEventListener('click', () => {
        rawBox.classList.toggle('hidden');
      });

      card.appendChild(head);
      card.appendChild(bodyEl);
      card.appendChild(rawBox);
      els.resList.appendChild(card);
    });

    if (els.stopBanner && els.stopBannerText && els.stopBannerCode) {
      const stopped = threadData.stopped;
      if (stopped && stopped.reason) {
        els.stopBanner.classList.remove('hidden');
        els.stopBanner.classList.toggle('is-error', isErrorReason(stopped.reason));
        const detail = stopped.detail ? `（${stopped.detail}）` : '';
        els.stopBannerText.textContent = `⏹ 停止済み：${formatReasonLabel(stopped.reason)}${detail}`;
        els.stopBannerCode.textContent = stopped.reason;
      } else {
        els.stopBanner.classList.add('hidden');
      }
    }

    if (els.stageGrid) {
      const stageState = isRunningThis
        ? runtimeState
        : {
            running: false,
            active_speaker: null,
            phase: 'idle',
            last_stop_reason: threadData.stopped ? threadData.stopped.reason : null,
          };
      renderStage(doc, els.stageGrid, meta.participants, meta.display_names, stageState);
    }

    if (shouldStickBottom && scrollEl) {
      scrollEl.scrollTop = scrollEl.scrollHeight;
    }
  }

  function renderThreadList(doc, container, threads, selectedThreadId, onSelect) {
    if (!container) return;
    container.textContent = '';
    if (!Array.isArray(threads) || threads.length === 0) {
      const empty = doc.createElement('div');
      empty.className = 't-sub';
      empty.textContent = 'スレッドはまだありません';
      container.appendChild(empty);
      return;
    }

    for (const t of threads) {
      const btn = doc.createElement('button');
      btn.type = 'button';
      btn.className = 't-item';
      if (t.thread_id === selectedThreadId) btn.classList.add('active');

      const titleEl = doc.createElement('div');
      titleEl.className = 't-title';
      titleEl.textContent = t.title || t.topic || t.thread_id;

      const sub = doc.createElement('div');
      sub.className = 't-sub';

      const countEl = doc.createElement('span');
      countEl.textContent = `${t.completed_rounds || 0}/${t.max_rounds || 5}往復・${t.post_count || 0}レス`;

      const badge = doc.createElement('span');
      badge.className = 'badge';
      if (t.running) {
        badge.classList.add('live');
        badge.textContent = '進行中';
      } else if (t.stop_reason === 'max_rounds_reached') {
        badge.classList.add('done');
        badge.textContent = formatReasonLabel(t.stop_reason);
      } else if (isErrorReason(t.stop_reason)) {
        badge.classList.add('err');
        badge.textContent = formatReasonLabel(t.stop_reason);
      } else {
        badge.classList.add('ok');
        badge.textContent = formatReasonLabel(t.stop_reason);
      }

      sub.appendChild(countEl);
      sub.appendChild(badge);
      btn.appendChild(titleEl);
      btn.appendChild(sub);
      btn.addEventListener('click', () => {
        if (typeof onSelect === 'function') onSelect(t.thread_id);
      });
      container.appendChild(btn);
    }
  }

  function createApp(doc, fetchImpl, EventSourceImpl) {
    const els = {
      dotMuse: doc.getElementById('dot-muse'),
      dotGemini: doc.getElementById('dot-gemini'),
      connMuseText: doc.getElementById('conn-muse-text'),
      connGeminiText: doc.getElementById('conn-gemini-text'),
      startForm: doc.getElementById('start-form'),
      topicInput: doc.getElementById('topic-input'),
      firstSpeakerSelect: doc.getElementById('first-speaker-select'),
      maxRoundsInput: doc.getElementById('max-rounds-input'),
      btnStart: doc.getElementById('btn-start'),
      formError: doc.getElementById('form-error'),
      btnRefreshThreads: doc.getElementById('btn-refresh-threads'),
      threadList: doc.getElementById('thread-list'),
      statePill: doc.getElementById('state-pill'),
      roundPill: doc.getElementById('round-pill'),
      streamPill: doc.getElementById('stream-pill'),
      btnStop: doc.getElementById('btn-stop'),
      boardScroll: doc.getElementById('board-scroll'),
      threadTitle: doc.getElementById('thread-title'),
      threadMetaLine: doc.getElementById('thread-meta-line'),
      resList: doc.getElementById('res-list'),
      stopBanner: doc.getElementById('stop-banner'),
      stopBannerText: doc.getElementById('stop-banner-text'),
      stopBannerCode: doc.getElementById('stop-banner-code'),
      stageGrid: doc.getElementById('stage-grid'),
      footerThreadId: doc.getElementById('footer-thread-id'),
    };

    const csrfToken = getCsrfToken(doc);
    let selectedThreadId = null;
    let latestStatus = null;
    let latestThreads = [];
    let pollTimer = null;
    let eventSource = null;

    function showFormError(msg) {
      if (!els.formError) return;
      if (!msg) {
        els.formError.classList.add('hidden');
        els.formError.textContent = '';
      } else {
        els.formError.textContent = String(msg);
        els.formError.classList.remove('hidden');
      }
    }

    function applyStatus(status) {
      latestStatus = status;
      const muse = status && status.providers ? status.providers.muse : null;
      const gemini = status && status.providers ? status.providers.gemini : null;
      const names = {
        muse: (muse && muse.avatar_name) || 'ラッキー',
        gemini: (gemini && gemini.avatar_name) || 'Gemini',
      };

      if (els.dotMuse) {
        els.dotMuse.className = `dot ${muse && muse.ready ? 'ok' : 'ng'}`;
      }
      if (els.connMuseText) {
        els.connMuseText.textContent = muse
          ? `Muse（${names.muse}）: ${muse.ready ? '接続OK' : muse.reason || '未準備'}`
          : 'Muse: 状態不明';
      }
      if (els.dotGemini) {
        els.dotGemini.className = `dot ${gemini && gemini.ready ? 'ok' : 'ng'}`;
      }
      if (els.connGeminiText) {
        els.connGeminiText.textContent = gemini
          ? `Gemini（${names.gemini}）: ${gemini.ready ? '接続OK' : gemini.reason || '未準備'}`
          : 'Gemini: 状態不明';
      }

      if (els.firstSpeakerSelect && els.firstSpeakerSelect.options.length >= 2) {
        els.firstSpeakerSelect.options[0].textContent = `Muse（${names.muse}）`;
        els.firstSpeakerSelect.options[1].textContent = `Gemini（${names.gemini}）`;
      }

      const running = Boolean(status && status.running);
      const bothReady = Boolean(muse && muse.ready && gemini && gemini.ready);
      if (els.btnStart) {
        els.btnStart.disabled = running || !bothReady;
      }
      if (els.btnStop) {
        els.btnStop.disabled = !running;
      }

      if (els.statePill) {
        els.statePill.className = 'state-pill';
        if (running) {
          els.statePill.classList.add('running');
          const sp = status.active_speaker ? names[status.active_speaker] || status.active_speaker : '';
          const ph = status.phase === 'sending' ? '送信中' : status.phase === 'waiting_reply' ? '返信待ち' : '進行中';
          els.statePill.textContent = sp ? `${ph}: ${sp}` : '進行中';
        } else if (status && status.last_stop_reason) {
          els.statePill.classList.add(isErrorReason(status.last_stop_reason) ? 'error' : 'stopped');
          els.statePill.textContent = `停止済み（${formatReasonLabel(status.last_stop_reason)}）`;
        } else {
          els.statePill.textContent = bothReady ? '待機中（開始可能）' : '待機中（両マスコットの起動・MCP有効化が必要）';
        }
      }

      if (els.roundPill) {
        const cur = (status && status.current_round) || 0;
        const maxR = (status && status.max_rounds) || 5;
        els.roundPill.textContent = `往復 ${cur} / ${maxR}`;
      }

      if (!selectedThreadId && els.stageGrid) {
        renderStage(doc, els.stageGrid, ['muse', 'gemini'], names, status || {});
      }
    }

    async function refreshStatus() {
      const resp = await fetchImpl('/api/status', { cache: 'no-store' });
      if (!resp.ok) return;
      const data = await resp.json();
      applyStatus(data);
    }

    async function refreshThreadDetail(threadId) {
      if (!threadId) return;
      const resp = await fetchImpl(`/api/threads/${encodeURIComponent(threadId)}`, { cache: 'no-store' });
      if (!resp.ok) return;
      const data = await resp.json();
      renderThreadDetail(doc, els, data, latestStatus);
    }

    async function handleSelectThread(tid) {
      selectedThreadId = tid;
      renderThreadList(doc, els.threadList, latestThreads, selectedThreadId, handleSelectThread);
      await refreshThreadDetail(tid);
    }

    async function refreshThreads() {
      const resp = await fetchImpl('/api/threads', { cache: 'no-store' });
      if (!resp.ok) return;
      const data = await resp.json();
      latestThreads = Array.isArray(data.threads) ? data.threads : [];
      if (!selectedThreadId && latestThreads.length > 0) {
        selectedThreadId = latestThreads[0].thread_id;
      }
      renderThreadList(doc, els.threadList, latestThreads, selectedThreadId, handleSelectThread);
      if (selectedThreadId) {
        await refreshThreadDetail(selectedThreadId);
      }
    }

    async function refreshAll() {
      try {
        await refreshStatus();
        await refreshThreads();
      } catch (_) {}
    }

    if (els.startForm) {
      els.startForm.addEventListener('submit', async (ev) => {
        ev.preventDefault();
        showFormError('');
        const topic = (els.topicInput ? els.topicInput.value : '').trim();
        if (!topic) {
          showFormError('お題を入力してください。');
          return;
        }
        const firstSpeaker = els.firstSpeakerSelect ? els.firstSpeakerSelect.value : 'muse';
        const maxRounds = Math.max(1, Math.min(10, Number(els.maxRoundsInput ? els.maxRoundsInput.value : 5) || 5));

        try {
          const resp = await fetchImpl('/api/conversations/start', {
            method: 'POST',
            headers: {
              'Content-Type': 'application/json',
              'X-Conversation-Token': csrfToken,
            },
            body: JSON.stringify({
              topic,
              first_speaker: firstSpeaker,
              max_rounds: maxRounds,
            }),
          });
          const body = await resp.json().catch(() => ({}));
          if (!resp.ok) {
            showFormError(body.error || '開始に失敗しました。');
            return;
          }
          if (body.thread_id) {
            selectedThreadId = body.thread_id;
          }
          await refreshAll();
        } catch (err) {
          showFormError(`開始エラー: ${err && err.message ? err.message : err}`);
        }
      });
    }

    if (els.btnStop) {
      els.btnStop.addEventListener('click', async () => {
        els.btnStop.disabled = true;
        try {
          await fetchImpl('/api/conversations/stop', {
            method: 'POST',
            headers: {
              'Content-Type': 'application/json',
              'X-Conversation-Token': csrfToken,
            },
            body: JSON.stringify({}),
          });
          await refreshAll();
        } catch (_) {}
      });
    }

    if (els.btnRefreshThreads) {
      els.btnRefreshThreads.addEventListener('click', () => {
        refreshAll();
      });
    }

    function startEventStream() {
      if (typeof EventSourceImpl !== 'function') {
        if (els.streamPill) els.streamPill.textContent = '自動更新: ポーリング';
        pollTimer = setInterval(refreshAll, 2500);
        return;
      }
      const es = new EventSourceImpl('/api/events');
      eventSource = es;
      es.onopen = () => {
        if (els.streamPill) els.streamPill.textContent = '自動更新: SSE 接続中';
        if (pollTimer) {
          clearInterval(pollTimer);
          pollTimer = null;
        }
      };
      es.onmessage = (ev) => {
        try {
          const payload = JSON.parse(ev.data || '{}');
          if (payload.thread_id && (!selectedThreadId || payload.type === 'thread_started')) {
            selectedThreadId = payload.thread_id;
          }
        } catch (_) {}
        refreshAll();
      };
      es.onerror = () => {
        if (els.streamPill) els.streamPill.textContent = '自動更新: 再接続中（フォールバック）';
        if (!pollTimer) {
          pollTimer = setInterval(refreshAll, 2500);
        }
      };
    }

    function destroy() {
      if (pollTimer) {
        clearInterval(pollTimer);
        pollTimer = null;
      }
      if (eventSource && typeof eventSource.close === 'function') {
        eventSource.close();
        eventSource = null;
      }
    }

    refreshAll();
    startEventStream();
    return { refreshAll, refreshStatus, refreshThreads, refreshThreadDetail, destroy };
  }

  const exported = {
    REASON_LABELS,
    formatTime,
    formatTargetBadge,
    formatReasonLabel,
    renderStage,
    renderThreadDetail,
    renderThreadList,
    createApp,
  };

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = exported;
  } else {
    globalScope.__CONVERSATION_BOARD_UI__ = exported;
    if (globalScope.document) {
      globalScope.document.addEventListener('DOMContentLoaded', () => {
        createApp(globalScope.document, globalScope.fetch.bind(globalScope), globalScope.EventSource);
      });
    }
  }
})(typeof window !== 'undefined' ? window : globalThis);
