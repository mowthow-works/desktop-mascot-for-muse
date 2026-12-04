// stt_audio.js - 共通 16kHz モノラル PCM WAV エンコーダ＆マイク録音モジュール (Issue #84)
(function (globalScope) {
  const TARGET_SAMPLE_RATE = 16000;
  const DEFAULT_PTT_KEY = 'ControlRight';
  const DISALLOWED_PTT_KEYS = ['Escape', 'Enter', 'NumpadEnter', 'Backspace', 'Delete', 'Tab'];

  function isAllowedPttKeyCode(code) {
    if (typeof code !== 'string') return false;
    const trimmed = code.trim();
    if (!trimmed) return false;
    return !DISALLOWED_PTT_KEYS.includes(trimmed);
  }

  function formatPttKeyLabel(code) {
    const c = (typeof code === 'string' && code.trim()) ? code.trim() : DEFAULT_PTT_KEY;
    const map = {
      ControlRight: '右 Ctrl',
      ControlLeft: '左 Ctrl',
      AltRight: '右 Alt',
      AltLeft: '左 Alt',
      ShiftRight: '右 Shift',
      ShiftLeft: '左 Shift',
      MetaRight: '右 Win',
      MetaLeft: '左 Win',
      Space: 'Space'
    };
    return map[c] || c;
  }

  function downsampleFloat32To16k(samples, inputSampleRate) {
    if (!samples || samples.length === 0) {
      return new Float32Array(0);
    }
    const srcRate = Number(inputSampleRate) || TARGET_SAMPLE_RATE;
    if (srcRate === TARGET_SAMPLE_RATE) {
      return samples instanceof Float32Array ? samples : new Float32Array(samples);
    }
    if (srcRate < TARGET_SAMPLE_RATE) {
      // 16kHz 未満の場合は線形補間でアップサンプリング
      const ratio = srcRate / TARGET_SAMPLE_RATE;
      const outLen = Math.max(1, Math.round(samples.length / ratio));
      const out = new Float32Array(outLen);
      for (let i = 0; i < outLen; i++) {
        const pos = i * ratio;
        const idx = Math.floor(pos);
        const frac = pos - idx;
        const s0 = samples[idx] || 0;
        const s1 = samples[Math.min(idx + 1, samples.length - 1)] || s0;
        out[i] = s0 + (s1 - s0) * frac;
      }
      return out;
    }

    const ratio = srcRate / TARGET_SAMPLE_RATE;
    const newLength = Math.max(1, Math.round(samples.length / ratio));
    const result = new Float32Array(newLength);
    let offsetResult = 0;
    let offsetBuffer = 0;

    while (offsetResult < result.length) {
      const nextOffsetBuffer = Math.min(
        samples.length,
        Math.round((offsetResult + 1) * ratio)
      );
      let accum = 0;
      let count = 0;
      for (let i = offsetBuffer; i < nextOffsetBuffer; i++) {
        accum += samples[i];
        count++;
      }
      result[offsetResult] = count > 0 ? accum / count : 0;
      offsetResult++;
      offsetBuffer = nextOffsetBuffer;
    }
    return result;
  }

  function mergeFloat32Chunks(chunks) {
    let totalLen = 0;
    for (let i = 0; i < chunks.length; i++) {
      totalLen += chunks[i].length;
    }
    const merged = new Float32Array(totalLen);
    let offset = 0;
    for (let i = 0; i < chunks.length; i++) {
      merged.set(chunks[i], offset);
      offset += chunks[i].length;
    }
    return merged;
  }

  function encodePcm16kMonoToWavBytes(samples, inputSampleRate) {
    const downsampled = downsampleFloat32To16k(samples, inputSampleRate);
    const dataLength = downsampled.length * 2;
    const buffer = new ArrayBuffer(44 + dataLength);
    const view = new DataView(buffer);

    const writeAscii = (offset, str) => {
      for (let i = 0; i < str.length; i++) {
        view.setUint8(offset + i, str.charCodeAt(i));
      }
    };

    // RIFF header
    writeAscii(0, 'RIFF');
    view.setUint32(4, 36 + dataLength, true);
    writeAscii(8, 'WAVE');

    // fmt subchunk
    writeAscii(12, 'fmt ');
    view.setUint32(16, 16, true); // PCM chunk size
    view.setUint16(20, 1, true); // PCM format = 1
    view.setUint16(22, 1, true); // mono
    view.setUint32(24, TARGET_SAMPLE_RATE, true); // 16000 Hz
    view.setUint32(28, TARGET_SAMPLE_RATE * 2, true); // byte rate (sampleRate * ch * 2)
    view.setUint16(32, 2, true); // block align
    view.setUint16(34, 16, true); // bits per sample

    // data subchunk
    writeAscii(36, 'data');
    view.setUint32(40, dataLength, true);

    let offset = 44;
    for (let i = 0; i < downsampled.length; i++) {
      const clamped = Math.max(-1, Math.min(1, downsampled[i]));
      const int16 = clamped < 0 ? Math.round(clamped * 0x8000) : Math.round(clamped * 0x7fff);
      view.setInt16(offset, int16, true);
      offset += 2;
    }

    return new Uint8Array(buffer);
  }

  function uint8ArrayToBase64(bytes) {
    if (!bytes || bytes.length === 0) return '';
    const CHUNK = 0x8000;
    const parts = [];
    for (let i = 0; i < bytes.length; i += CHUNK) {
      const slice = bytes.subarray(i, i + CHUNK);
      parts.push(String.fromCharCode.apply(null, slice));
    }
    return btoa(parts.join(''));
  }

  function createDummyValidWavBase64(durationSec = 0.25) {
    const sampleCount = Math.max(1600, Math.round(TARGET_SAMPLE_RATE * durationSec));
    const samples = new Float32Array(sampleCount);
    const wavBytes = encodePcm16kMonoToWavBytes(samples, TARGET_SAMPLE_RATE);
    return {
      wavBase64: uint8ArrayToBase64(wavBytes),
      durationSec,
      byteLength: wavBytes.byteLength
    };
  }

  function computeRms(samples) {
    if (!samples || samples.length === 0) return 0;
    let sumSq = 0;
    for (let i = 0; i < samples.length; i++) {
      const s = samples[i];
      sumSq += s * s;
    }
    return Math.sqrt(sumSq / samples.length);
  }

  function createSilenceDetector(options = {}) {
    const speechThresholdRms = Number.isFinite(Number(options.speechThresholdRms))
      ? Number(options.speechThresholdRms)
      : 0.015;
    const silenceDurationMs = Number.isFinite(Number(options.silenceDurationMs))
      ? Number(options.silenceDurationMs)
      : 1800;

    let hasSpoken = false;
    let silenceAccumMs = 0;
    let triggered = false;

    return {
      feed(rms, frameDurationMs) {
        if (triggered) {
          return { shouldStop: false, hasSpoken, silenceAccumMs };
        }
        const level = Number(rms) || 0;
        const dt = Math.max(0, Number(frameDurationMs) || 0);
        if (level >= speechThresholdRms) {
          hasSpoken = true;
          silenceAccumMs = 0;
          return { shouldStop: false, hasSpoken, silenceAccumMs };
        }
        if (!hasSpoken) {
          // 録音開始直後の無音（話し始める前）では発動しない
          return { shouldStop: false, hasSpoken, silenceAccumMs };
        }
        silenceAccumMs += dt;
        if (silenceAccumMs >= silenceDurationMs) {
          triggered = true;
          return { shouldStop: true, hasSpoken, silenceAccumMs };
        }
        return { shouldStop: false, hasSpoken, silenceAccumMs };
      },
      getState() {
        return { hasSpoken, silenceAccumMs, triggered };
      }
    };
  }

  function createMicRecorder(options = {}) {
    const onTick = typeof options.onTick === 'function' ? options.onTick : null;
    const silenceAutoStop = options.silenceAutoStop === true;
    const silenceDurationMs = Number(options.silenceDurationMs) || 1800;
    const speechThresholdRms = Number(options.speechThresholdRms) || 0.015;
    const onAutoStop = typeof options.onAutoStop === 'function' ? options.onAutoStop : null;

    let stream = null;
    let audioCtx = null;
    let sourceNode = null;
    let processorNode = null;
    let muteGainNode = null;
    let tickTimer = null;
    let startedAt = 0;
    let active = false;
    let chunks = [];
    let inputSampleRate = TARGET_SAMPLE_RATE;
    let silenceDetector = null;
    let autoStopDispatched = false;

    const triggerAutoStop = () => {
      if (!active || autoStopDispatched) return;
      autoStopDispatched = true;
      if (onAutoStop) {
        onAutoStop();
      }
    };

    const cleanup = async () => {
      active = false;
      if (tickTimer) {
        clearInterval(tickTimer);
        tickTimer = null;
      }
      if (processorNode) {
        try { processorNode.disconnect(); } catch (_) {}
        processorNode.onaudioprocess = null;
        processorNode = null;
      }
      if (sourceNode) {
        try { sourceNode.disconnect(); } catch (_) {}
        sourceNode = null;
      }
      if (muteGainNode) {
        try { muteGainNode.disconnect(); } catch (_) {}
        muteGainNode = null;
      }
      if (stream) {
        try {
          stream.getTracks().forEach((t) => {
            try { t.stop(); } catch (_) {}
          });
        } catch (_) {}
        stream = null;
      }
      if (audioCtx) {
        try {
          if (audioCtx.state !== 'closed') {
            await audioCtx.close();
          }
        } catch (_) {}
        audioCtx = null;
      }
    };

    return {
      isRecording() {
        return active;
      },
      async start() {
        if (active) return;

        // テスト環境フック
        if (globalScope.__MOCK_STT_RECORDER__) {
          active = true;
          autoStopDispatched = false;
          startedAt = Date.now();
          silenceDetector = silenceAutoStop
            ? createSilenceDetector({ speechThresholdRms, silenceDurationMs })
            : null;
          const hookContext = {
            silenceAutoStop,
            silenceDurationMs,
            triggerAutoStop
          };
          globalScope.__LAST_STT_RECORDER_HOOK__ = hookContext;
          if (typeof globalScope.__MOCK_STT_RECORDER__.start === 'function') {
            await globalScope.__MOCK_STT_RECORDER__.start(hookContext);
          }
          if (onTick) {
            onTick(0);
            tickTimer = setInterval(() => {
              onTick(Math.floor((Date.now() - startedAt) / 1000));
            }, 250);
          }
          return;
        }

        if (!globalScope.navigator?.mediaDevices?.getUserMedia) {
          throw new Error('この環境ではマイク入力 API (getUserMedia) を利用できません');
        }

        const AudioCtx = globalScope.AudioContext || globalScope.webkitAudioContext;
        if (!AudioCtx) {
          throw new Error('AudioContext が利用できません');
        }

        chunks = [];
        autoStopDispatched = false;
        silenceDetector = silenceAutoStop
          ? createSilenceDetector({ speechThresholdRms, silenceDurationMs })
          : null;
        try {
          stream = await globalScope.navigator.mediaDevices.getUserMedia({
            audio: {
              channelCount: 1,
              echoCancellation: true,
              noiseSuppression: true,
              autoGainControl: true
            }
          });
          audioCtx = new AudioCtx();
          if (audioCtx.state === 'suspended' && typeof audioCtx.resume === 'function') {
            await audioCtx.resume();
          }
          inputSampleRate = audioCtx.sampleRate || 48000;
          sourceNode = audioCtx.createMediaStreamSource(stream);
          processorNode = audioCtx.createScriptProcessor(4096, 1, 1);
          muteGainNode = audioCtx.createGain();
          muteGainNode.gain.value = 0;

          processorNode.onaudioprocess = (ev) => {
            if (!active) return;
            const inputData = ev.inputBuffer.getChannelData(0);
            chunks.push(new Float32Array(inputData));
            if (silenceDetector && !autoStopDispatched) {
              const frameMs = (inputData.length / inputSampleRate) * 1000;
              const rms = computeRms(inputData);
              const evalRes = silenceDetector.feed(rms, frameMs);
              if (evalRes.shouldStop) {
                triggerAutoStop();
              }
            }
          };

          sourceNode.connect(processorNode);
          processorNode.connect(muteGainNode);
          muteGainNode.connect(audioCtx.destination);

          active = true;
          startedAt = Date.now();
          if (onTick) {
            onTick(0);
            tickTimer = setInterval(() => {
              onTick(Math.floor((Date.now() - startedAt) / 1000));
            }, 250);
          }
        } catch (err) {
          await cleanup();
          throw err;
        }
      },
      async stop() {
        if (!active) {
          throw new Error('録音は開始されていません');
        }
        const elapsedSec = Math.max(0.1, (Date.now() - startedAt) / 1000);
        if (globalScope.__MOCK_STT_RECORDER__) {
          active = false;
          if (tickTimer) {
            clearInterval(tickTimer);
            tickTimer = null;
          }
          if (typeof globalScope.__MOCK_STT_RECORDER__.stop === 'function') {
            return await globalScope.__MOCK_STT_RECORDER__.stop(elapsedSec);
          }
          return createDummyValidWavBase64(elapsedSec);
        }

        const capturedChunks = chunks.slice();
        const rate = inputSampleRate;
        chunks = [];
        await cleanup();

        const merged = mergeFloat32Chunks(capturedChunks);
        if (merged.length === 0) {
          throw new Error('マイクから音声データを取得できませんでした');
        }
        const wavBytes = encodePcm16kMonoToWavBytes(merged, rate);
        return {
          wavBase64: uint8ArrayToBase64(wavBytes),
          durationSec: merged.length / rate,
          byteLength: wavBytes.byteLength
        };
      },
      async cancel() {
        chunks = [];
        if (globalScope.__MOCK_STT_RECORDER__ && typeof globalScope.__MOCK_STT_RECORDER__.cancel === 'function') {
          try { await globalScope.__MOCK_STT_RECORDER__.cancel(); } catch (_) {}
        }
        await cleanup();
      }
    };
  }

  globalScope.MascotSttAudio = {
    TARGET_SAMPLE_RATE,
    DEFAULT_PTT_KEY,
    DISALLOWED_PTT_KEYS,
    isAllowedPttKeyCode,
    formatPttKeyLabel,
    downsampleFloat32To16k,
    encodePcm16kMonoToWavBytes,
    uint8ArrayToBase64,
    computeRms,
    createSilenceDetector,
    createDummyValidWavBase64,
    createMicRecorder
  };
})(typeof window !== 'undefined' ? window : globalThis);
