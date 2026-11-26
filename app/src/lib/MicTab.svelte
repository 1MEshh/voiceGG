<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type {
    Preset,
    AudioDevice,
    ChannelMeter,
    ChannelId,
    MicTestState,
  } from '../types';
  import EqGraph from './EqGraph.svelte';
  import SonarSlider from './SonarSlider.svelte';
  import CustomSelect, { type SelectOption } from './CustomSelect.svelte';
  import {
    Waves,
    Shield,
    Sliders,
    Volume2,
    Mic,
    Search,
    Headphones,
    BookmarkPlus,
    RotateCcw,
    Star,
    Circle,
    Square,
    Repeat,
  } from '@lucide/svelte';
  import { t } from './i18n';

  export let currentPreset: Preset;
  export let allPresets: Preset[] = [];
  export let builtinPresets: Preset[] = [];
  export let favoritePresetIds: string[] = [];
  export let devices: AudioDevice[] = [];
  export let preferredInputDevice: string | null = null;
  export let micMonitorEnabled: boolean = false;
  export let micMonitorVolume: number = 50;
  export let micTestState: MicTestState = 'idle';
  export let meter: ChannelMeter | undefined = undefined;
  export let onChangePreset: (p: Preset) => void;
  export let onSelectPreset: ((p: Preset) => void) | undefined = undefined;
  export let onResetPreset: ((channel: ChannelId, presetId: string) => void) | undefined = undefined;
  export let onToggleFavorite: ((channel: ChannelId, presetId: string) => void) | undefined = undefined;
  export let onOpenBrowser: () => void = () => {};
  export let onSetDevice: (type: 'sink' | 'source', deviceName: string) => void;
  export let onSetMicMonitor: (enabled: boolean, volume: number) => void;
  export let onStartMicTestRecord: () => void = () => {};
  export let onPlayMicTestLoop: () => void = () => {};
  export let onStopMicTest: () => void = () => {};
  export let onSaveCustomPreset: ((channel: ChannelId, preset: Preset) => void) | undefined = undefined;
  export let onDragStateChange: ((dragging: boolean) => void) | undefined = undefined;

  const MIC_ACCENT = '#FF5200';

  let isSavingCustom = false;
  let customPresetName = '';
  let customNameInputEl: HTMLInputElement | null = null;

  // 10-second Mic Test live recording countdown
  let recordCountdown = 10;
  let hasRecordedClip = false;
  let recordTimer: ReturnType<typeof setInterval> | null = null;
  let prevMicTestState: MicTestState = micTestState;

  $: if (micTestState !== prevMicTestState) {
    if (micTestState === 'recording') {
      recordCountdown = 10;
      hasRecordedClip = true;
      if (recordTimer) clearInterval(recordTimer);
      recordTimer = setInterval(() => {
        if (recordCountdown > 1) {
          recordCountdown -= 1;
        } else if (recordTimer) {
          clearInterval(recordTimer);
          recordTimer = null;
        }
      }, 1000);
    } else {
      if (recordTimer) {
        clearInterval(recordTimer);
        recordTimer = null;
      }
      if (micTestState === 'playing_loop') {
        hasRecordedClip = true;
      }
    }
    prevMicTestState = micTestState;
  }

  // Throttled sidetone volume IPC
  let monitorThrottleTimer: ReturnType<typeof setTimeout> | null = null;
  let lastMonitorEmitAt = 0;

  function scheduleMonitorVolume(vol: number, immediate = false) {
    const now = Date.now();
    if (immediate || now - lastMonitorEmitAt >= 40) {
      if (monitorThrottleTimer) {
        clearTimeout(monitorThrottleTimer);
        monitorThrottleTimer = null;
      }
      lastMonitorEmitAt = now;
      onSetMicMonitor(true, vol);
    } else if (!monitorThrottleTimer) {
      monitorThrottleTimer = setTimeout(() => {
        monitorThrottleTimer = null;
        lastMonitorEmitAt = Date.now();
        onSetMicMonitor(true, vol);
      }, 40 - (now - lastMonitorEmitAt));
    }
  }

  // Local working copy of the active preset for smooth 60fps tuning
  let localPreset: Preset = clonePreset(currentPreset);
  let lastIncomingPresetId = currentPreset?.id || '';
  let lastLocalEditAt = 0;
  let saveThrottleTimer: ReturnType<typeof setTimeout> | null = null;
  let lastSaveAt = 0;

  function clonePreset(p: Preset): Preset {
    const copy: Preset = JSON.parse(JSON.stringify(p));
    if (!copy.eq) {
      copy.eq = {
        enabled: true,
        bands: [],
        bass_db: 0,
        voice_db: 0,
        treble_db: 0,
        input_gain_db: 0,
      };
    }
    if (copy.eq.input_gain_db === undefined) {
      copy.eq.input_gain_db = 0;
    }
    if (!copy.noise_canceller) {
      copy.noise_canceller = {
        enabled: false,
        amount: 0,
        vad_threshold: 0.35,
        background_suppression: true,
        impact_suppression: true,
        ambient_reduction: false,
      };
    } else {
      if (copy.noise_canceller.background_suppression === undefined) {
        copy.noise_canceller.background_suppression = true;
      }
      if (copy.noise_canceller.impact_suppression === undefined) {
        copy.noise_canceller.impact_suppression = true;
      }
      if (copy.noise_canceller.ambient_reduction === undefined) {
        copy.noise_canceller.ambient_reduction = false;
      }
    }
    if (!copy.noise_gate) {
      copy.noise_gate = {
        enabled: true,
        threshold_db: -40,
        attack_ms: 10,
        hold_ms: 50,
        release_ms: 100,
        hysteresis_db: 6,
      };
    }
    if (!copy.compressor) {
      copy.compressor = {
        enabled: true,
        threshold_db: -18,
        ratio: 3,
        attack_ms: 10,
        release_ms: 100,
        makeup_gain_db: 2,
        knee_db: 3,
      };
    }
    return copy;
  }

  $: if (
    currentPreset &&
    (currentPreset.id !== lastIncomingPresetId || Date.now() - lastLocalEditAt > 700)
  ) {
    lastIncomingPresetId = currentPreset.id;
    localPreset = clonePreset(currentPreset);
  }

  function scheduleSavePreset(immediate = false) {
    lastLocalEditAt = Date.now();
    const now = Date.now();
    if (immediate || now - lastSaveAt >= 40) {
      if (saveThrottleTimer) {
        clearTimeout(saveThrottleTimer);
        saveThrottleTimer = null;
      }
      lastSaveAt = now;
      onChangePreset(clonePreset(localPreset));
    } else if (!saveThrottleTimer) {
      const remaining = 40 - (now - lastSaveAt);
      saveThrottleTimer = setTimeout(() => {
        saveThrottleTimer = null;
        lastSaveAt = Date.now();
        onChangePreset(clonePreset(localPreset));
      }, remaining);
    }
  }

  onDestroy(() => {
    if (saveThrottleTimer) clearTimeout(saveThrottleTimer);
    if (monitorThrottleTimer) clearTimeout(monitorThrottleTimer);
    if (recordTimer) clearInterval(recordTimer);
  });

  $: factoryPreset = builtinPresets.find((bp) => bp.id === localPreset.id);
  $: isModified = Boolean(
    factoryPreset &&
      (JSON.stringify(localPreset.eq) !== JSON.stringify(clonePreset(factoryPreset).eq) ||
        JSON.stringify(localPreset.noise_canceller) !==
          JSON.stringify(clonePreset(factoryPreset).noise_canceller) ||
        JSON.stringify(localPreset.compressor) !==
          JSON.stringify(clonePreset(factoryPreset).compressor) ||
        JSON.stringify(localPreset.noise_gate) !==
          JSON.stringify(clonePreset(factoryPreset).noise_gate))
  );

  $: isCurrentFavorite = favoritePresetIds.includes(localPreset.id);

  async function handleResetToFactory() {
    if (factoryPreset) {
      localPreset = clonePreset(factoryPreset);
      lastIncomingPresetId = factoryPreset.id;
    }
    if (onResetPreset) {
      onResetPreset('mic', localPreset.id);
    } else {
      try {
        await invoke('reset_preset', { channel: 'mic', presetId: localPreset.id });
      } catch {
        if (factoryPreset) onChangePreset(clonePreset(factoryPreset));
      }
    }
  }

  // Deep AI Noise Cancellation reactive bindings (ALWAYS unlocked — DeepFilterNet3 built-in!)
  $: noiseAmount = localPreset.noise_canceller?.amount ?? 0;
  $: noiseEnabled = Boolean(localPreset.noise_canceller?.enabled && noiseAmount > 0);
  $: inVoiceOnlyZone = noiseEnabled && noiseAmount >= 70;

  // Noise Gate bindings + real backend telemetry (meter.gate_open)
  $: gateEnabled = localPreset.noise_gate?.enabled ?? true;
  $: gateThreshold = localPreset.noise_gate?.threshold_db ?? -40;
  $: gateAttack = localPreset.noise_gate?.attack_ms ?? 10;
  $: gateHold = localPreset.noise_gate?.hold_ms ?? 50;
  $: gateRelease = localPreset.noise_gate?.release_ms ?? 100;
  $: gateHysteresis = localPreset.noise_gate?.hysteresis_db ?? 6;
  $: isGateOpen = (() => {
    if (!gateEnabled) return true;
    if (meter?.gate_open !== undefined) return meter.gate_open;
    return Boolean(meter && meter.peak_dbfs > gateThreshold);
  })();

  // Compressor bindings + real backend telemetry (meter.compressor_gr_db)
  $: compEnabled = localPreset.compressor?.enabled ?? true;
  $: compThreshold = localPreset.compressor?.threshold_db ?? -18;
  $: compRatio = localPreset.compressor?.ratio ?? 3;
  $: compAttack = localPreset.compressor?.attack_ms ?? 10;
  $: compRelease = localPreset.compressor?.release_ms ?? 100;
  $: compMakeup = localPreset.compressor?.makeup_gain_db ?? 2;
  $: compKnee = localPreset.compressor?.knee_db ?? 3;

  $: compGrDb = (() => {
    if (!compEnabled) return 0;
    if (meter?.compressor_gr_db !== undefined) {
      return Math.max(0, Math.abs(meter.compressor_gr_db));
    }
    if (meter && meter.peak_dbfs > compThreshold && compRatio > 1) {
      return Math.max(0, (meter.peak_dbfs - compThreshold) * (1 - 1 / compRatio));
    }
    return 0;
  })();

  $: deviceOptions = (() => {
    const list = (devices || []).filter((d) => d.device_type.toLowerCase() === 'source');
    const options: SelectOption[] = [
      { value: 'default', label: $t('mic.default_input') },
      ...list.map((d) => ({
        value: d.name,
        label: d.description || d.name,
      })),
    ];
    if (
      preferredInputDevice &&
      preferredInputDevice !== 'default' &&
      !list.some((d) => d.name === preferredInputDevice)
    ) {
      options.push({
        value: preferredInputDevice,
        label: `${preferredInputDevice} (${$t('mixer.device_disconnected')})`,
      });
    }
    return options;
  })();

  async function openSaveCustomModal() {
    customPresetName = `${localPreset.name} (${$t('presets.custom')})`;
    isSavingCustom = true;
    await tick();
    customNameInputEl?.focus();
    customNameInputEl?.select();
  }

  function handleConfirmSaveCustom() {
    const trimmed = customPresetName.trim();
    if (!trimmed) return;
    const newPreset: Preset = {
      ...clonePreset(localPreset),
      id: `custom_${Date.now()}`,
      name: trimmed,
      description: $t('mic.save_custom_desc'),
      category: 'custom',
      tags: ['mic', 'custom'],
    };
    onSaveCustomPreset?.('mic', newPreset);
    isSavingCustom = false;
  }

  function handleNoiseAmountChange(val: number, immediate = false) {
    if (!localPreset.noise_canceller) return;
    localPreset.noise_canceller.amount = val;
    localPreset.noise_canceller.enabled = val > 0;
    localPreset = { ...localPreset };
    scheduleSavePreset(immediate);
  }

  function handleNoiseToggle(enabled: boolean) {
    if (!localPreset.noise_canceller) return;
    localPreset.noise_canceller.enabled = enabled;
    if (enabled && localPreset.noise_canceller.amount === 0) {
      localPreset.noise_canceller.amount = 70;
    }
    localPreset = { ...localPreset };
    scheduleSavePreset(true);
  }

  function handleNoiseSubToggle(
    field: 'background_suppression' | 'impact_suppression' | 'ambient_reduction',
    val: boolean
  ) {
    if (!localPreset.noise_canceller) return;
    localPreset.noise_canceller[field] = val;
    localPreset = { ...localPreset };
    scheduleSavePreset(true);
  }

  function patchGate(patch: Partial<NonNullable<Preset['noise_gate']>>, immediate = false) {
    if (!localPreset.noise_gate) return;
    localPreset.noise_gate = { ...localPreset.noise_gate, ...patch };
    localPreset = { ...localPreset };
    scheduleSavePreset(immediate);
  }

  function patchCompressor(patch: Partial<NonNullable<Preset['compressor']>>, immediate = false) {
    if (!localPreset.compressor) return;
    localPreset.compressor = { ...localPreset.compressor, ...patch };
    localPreset = { ...localPreset };
    scheduleSavePreset(immediate);
  }

  function handleToneChange(type: 'bass' | 'voice' | 'treble', val: number) {
    if (type === 'bass') localPreset.eq.bass_db = val;
    if (type === 'voice') localPreset.eq.voice_db = val;
    if (type === 'treble') localPreset.eq.treble_db = val;
    localPreset = { ...localPreset };
    scheduleSavePreset(false);
  }

  function handleInputGainChange(val: number) {
    localPreset.eq.input_gain_db = val;
    localPreset = { ...localPreset };
    scheduleSavePreset(false);
  }

  // All 12 Studio Mic Presets + custom mic presets, sorted with favorites first
  $: micPresets = (() => {
    const filtered = allPresets.filter((p) => {
      if (p.category === 'mic') return true;
      if (p.category === 'custom') {
        if (p.tags?.includes('mic')) return true;
        if (
          p.description?.toLowerCase().includes('mic') ||
          p.description?.toLowerCase().includes('microphone')
        ) {
          return true;
        }
        if (p.noise_gate || p.compressor) return true;
        return false;
      }
      return false;
    });
    const favSet = new Set(favoritePresetIds);
    return filtered.sort((a, b) => {
      const aFav = favSet.has(a.id) ? 0 : 1;
      const bFav = favSet.has(b.id) ? 0 : 1;
      return aFav - bFav;
    });
  })();
</script>

<div class="channel-view mic-view">
  <!-- Uniform 34px Studio Header Toolbar -->
  <div class="preset-bar">
    <div class="preset-info">
      <div class="preset-icon-badge">
        <Mic size={18} color={MIC_ACCENT} aria-hidden="true" />
      </div>
      <div class="preset-titles">
        <div class="preset-title-row">
          <span class="preset-name">{localPreset.name}</span>
          <span class="preset-ch-tag">{$t('channels.mic')}</span>
          {#if onToggleFavorite}
            <button
              type="button"
              class="fav-star-btn"
              class:active={isCurrentFavorite}
              aria-pressed={isCurrentFavorite}
              aria-label={isCurrentFavorite
                ? $t('channel_tab.favorite_remove')
                : $t('channel_tab.favorite_add')}
              title={isCurrentFavorite
                ? $t('channel_tab.favorite_remove')
                : $t('channel_tab.favorite_add')}
              on:click={() => onToggleFavorite?.('mic', localPreset.id)}
            >
              <Star size={14} fill={isCurrentFavorite ? 'currentColor' : 'none'} aria-hidden="true" />
            </button>
          {/if}
        </div>
        <span class="preset-desc">{localPreset.description}</span>
      </div>
    </div>

    <div class="header-controls">
      <!-- Input Device Selector -->
      <div class="device-select-container">
        <CustomSelect
          size="sm"
          accentColor={MIC_ACCENT}
          ariaLabel={$t('mic.input_selector_aria')}
          value={preferredInputDevice || 'default'}
          options={deviceOptions}
          placeholder={$t('mic.default_input')}
          dropdownMinWidth="240px"
          onChange={(val) => onSetDevice('source', val)}
        />
      </div>

      <!-- One-Click Listen Live + Dark Custom Sidetone Volume Slider -->
      <div class="monitor-wrapper" class:active={micMonitorEnabled}>
        <button
          type="button"
          class="monitor-btn"
          class:active={micMonitorEnabled}
          aria-pressed={micMonitorEnabled}
          aria-label={micMonitorEnabled ? $t('mic.mute_loopback') : $t('mic.listen_realtime')}
          title={micMonitorEnabled ? $t('mic.mute_loopback') : $t('mic.listen_realtime')}
          on:click={() => onSetMicMonitor(!micMonitorEnabled, micMonitorVolume)}
        >
          <Headphones size={13} aria-hidden="true" />
          <span>{micMonitorEnabled ? $t('mic.live_monitoring_btn') : $t('mic.listen_live')}</span>
        </button>

        {#if micMonitorEnabled}
          <div class="monitor-vol-box">
            <div class="monitor-slider-wrap">
              <SonarSlider
                size="sm"
                ariaLabel={$t('mic.monitor_vol_aria')}
                value={micMonitorVolume}
                min={0}
                max={100}
                step={1}
                defaultValue={50}
                accentColor={MIC_ACCENT}
                onChange={(v) => scheduleMonitorVolume(v, false)}
                onCommit={(v) => scheduleMonitorVolume(v, true)}
                {onDragStateChange}
              />
            </div>
            <span class="monitor-vol-text numeric-ltr" dir="ltr">{micMonitorVolume}%</span>
          </div>
        {/if}
      </div>

      <!-- 10-Second Mic Test Recorder (Record 10s / Loop / Stop) -->
      <div class="mic-test-group" role="group" aria-label={$t('mic.mic_test_record')}>
        {#if micTestState === 'recording'}
          <button
            type="button"
            class="mic-test-btn recording"
            on:click={onStopMicTest}
            aria-label={$t('mic.mic_test_stop')}
            title={$t('mic.mic_test_stop')}
          >
            <span class="rec-dot" aria-hidden="true"></span>
            <span>{$t('mic.mic_test_recording')}</span>
            <span class="numeric-ltr" dir="ltr">{recordCountdown}s</span>
            <Square size={11} fill="currentColor" aria-hidden="true" />
          </button>
        {:else if micTestState === 'playing_loop'}
          <button
            type="button"
            class="mic-test-btn looping"
            on:click={onStopMicTest}
            aria-label={$t('mic.mic_test_stop')}
            title={$t('mic.mic_test_stop')}
          >
            <Repeat size={13} aria-hidden="true" />
            <span>{$t('mic.mic_test_loop')}</span>
            <Square size={11} fill="currentColor" aria-hidden="true" />
          </button>
        {:else}
          <button
            type="button"
            class="mic-test-btn"
            on:click={onStartMicTestRecord}
            aria-label={$t('mic.mic_test_record')}
            title={$t('mic.mic_test_hint')}
          >
            <Circle size={11} fill="#EF4444" color="#EF4444" aria-hidden="true" />
            <span>{$t('mic.mic_test_record')}</span>
          </button>
          {#if hasRecordedClip}
            <button
              type="button"
              class="mic-test-btn icon-only"
              on:click={onPlayMicTestLoop}
              aria-label={$t('mic.mic_test_loop')}
              title={$t('mic.mic_test_loop')}
            >
              <Repeat size={13} aria-hidden="true" />
            </button>
          {/if}
        {/if}
      </div>

      <div class="preset-actions-right">
        {#if isModified}
          <button
            type="button"
            class="reset-preset-btn"
            on:click={handleResetToFactory}
            title={$t('channel_tab.reset_preset_desc')}
          >
            <RotateCcw size={13} aria-hidden="true" />
            <span>{$t('channel_tab.reset_preset')}</span>
          </button>
        {/if}
        <button
          type="button"
          class="save-custom-btn"
          on:click={openSaveCustomModal}
          title={$t('mic.save_custom_desc')}
        >
          <BookmarkPlus size={13} aria-hidden="true" />
          <span>{$t('mic.save_custom')}</span>
        </button>
        <button
          type="button"
          class="browse-btn"
          aria-label={$t('mic.browse_presets_aria')}
          on:click={onOpenBrowser}
        >
          <Search size={13} aria-hidden="true" />
          <span>{$t('mic.browse_presets')}</span>
        </button>
      </div>
    </div>
  </div>

  <!-- All 12 Studio Mic Presets Quick-Select Strip (Favorites first) -->
  <div class="favorites-strip">
    <span class="fav-label">{$t('mic.favorites')}</span>
    <div class="fav-slots">
      {#each micPresets as favPreset, idx}
        {@const isFav = favoritePresetIds.includes(favPreset.id)}
        <button
          type="button"
          class="fav-pill"
          class:active={favPreset.id === localPreset.id}
          aria-label={$t('mic.select_favorite', { idx: idx + 1, name: favPreset.name })}
          on:click={() => {
            lastIncomingPresetId = favPreset.id;
            localPreset = clonePreset(favPreset);
            if (onSelectPreset) {
              onSelectPreset(favPreset);
            } else {
              onChangePreset(favPreset);
            }
          }}
        >
          {#if isFav}
            <Star size={10} fill="currentColor" class="pill-star" aria-hidden="true" />
          {:else}
            <span class="fav-idx numeric-ltr" dir="ltr">{idx + 1}</span>
          {/if}
          <span class="fav-title">{favPreset.name}</span>
        </button>
      {/each}
    </div>
  </div>

  <!-- Main Content -->
  <div class="cards-grid">
    <!-- 10-Band Parametric EQ & Voice Tone Card -->
    <div class="card eq-card">
      <div class="card-header">
        <div class="card-title">
          <Sliders size={15} color={MIC_ACCENT} aria-hidden="true" />
          <span>{$t('mic.eq_title')}</span>
        </div>
        <div class="card-actions">
          <span class="dsp-badge" class:active={localPreset.eq.enabled}>
            {localPreset.eq.enabled ? $t('common.active') : $t('common.bypass')}
          </span>
          <label class="toggle-switch">
            <input
              type="checkbox"
              aria-label={$t('mic.toggle_eq')}
              bind:checked={localPreset.eq.enabled}
              on:change={() => {
                localPreset = { ...localPreset };
                scheduleSavePreset(true);
              }}
            />
            <span class="toggle-slider"></span>
          </label>
        </div>
      </div>

      <EqGraph
        eqConfig={localPreset.eq}
        {meter}
        accentColor={MIC_ACCENT}
        {onDragStateChange}
        onChange={(eq) => {
          localPreset.eq = eq;
          localPreset = { ...localPreset };
          scheduleSavePreset(false);
        }}
      />

      <!-- Voice Tone & Preamp Gain -->
      <div class="voice-tone-section">
        <span class="voice-tone-title">{$t('mic.voice_tone')}</span>
        <div class="quick-tone-grid">
          <SonarSlider
            label={$t('mic.bass_depth')}
            ariaLabel={$t('mic.bass_depth_aria')}
            min={-12}
            max={12}
            step={0.5}
            unit="dB"
            centerDetent={true}
            defaultValue={0}
            accentColor={MIC_ACCENT}
            value={localPreset.eq.bass_db ?? 0}
            disabled={!localPreset.eq.enabled}
            onChange={(val) => handleToneChange('bass', val)}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.vocal_clarity')}
            ariaLabel={$t('mic.vocal_clarity_aria')}
            min={-12}
            max={12}
            step={0.5}
            unit="dB"
            centerDetent={true}
            defaultValue={0}
            accentColor={MIC_ACCENT}
            value={localPreset.eq.voice_db ?? 0}
            disabled={!localPreset.eq.enabled}
            onChange={(val) => handleToneChange('voice', val)}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.crisp_air')}
            ariaLabel={$t('mic.crisp_air_aria')}
            min={-12}
            max={12}
            step={0.5}
            unit="dB"
            centerDetent={true}
            defaultValue={0}
            accentColor={MIC_ACCENT}
            value={localPreset.eq.treble_db ?? 0}
            disabled={!localPreset.eq.enabled}
            onChange={(val) => handleToneChange('treble', val)}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.input_gain')}
            ariaLabel={$t('mic.input_gain')}
            min={-12}
            max={12}
            step={0.5}
            unit="dB"
            centerDetent={true}
            defaultValue={0}
            accentColor={MIC_ACCENT}
            value={localPreset.eq?.input_gain_db ?? 0}
            onChange={(val) => handleInputGainChange(val)}
            {onDragStateChange}
          />
        </div>
      </div>
    </div>

    <!-- Bottom 3-Column Studio DSP Grid -->
    <div class="dsp-grid">
      <!-- 1. Deep AI Noise Cancellation (Always Unlocked — DeepFilterNet3 Built-in) -->
      <div class="card dsp-card">
        <div class="card-header">
          <div class="card-title">
            <Waves size={15} color={MIC_ACCENT} aria-hidden="true" />
            <span>{$t('mic.ai_voice_isolation')}</span>
          </div>
          <div class="card-actions">
            <span class="dsp-badge numeric-ltr" dir="ltr" class:active={noiseEnabled}>
              {#if noiseEnabled && meter?.ai_lsnr_db !== undefined}
                LSNR {meter.ai_lsnr_db >= 0 ? '+' : ''}{meter.ai_lsnr_db.toFixed(1)} dB
              {:else if noiseEnabled}
                {noiseAmount}%
              {:else}
                {$t('mic.bypass')}
              {/if}
            </span>
            <label class="toggle-switch">
              <input
                type="checkbox"
                aria-label={$t('mic.ai_voice_isolation')}
                checked={localPreset.noise_canceller?.enabled ?? false}
                on:change={(e) => handleNoiseToggle(e.currentTarget.checked)}
              />
              <span class="toggle-slider"></span>
            </label>
          </div>
        </div>

        <p class="dsp-desc">{$t('mic.noise_remover_desc')}</p>

        <div class="dsp-presets-row">
          {#each [
            { val: 0, key: 'mic.ai_off' },
            { val: 40, key: 'mic.ai_light' },
            { val: 70, key: 'mic.ai_studio' },
            { val: 90, key: 'mic.ai_voice_only' },
          ] as opt}
            <button
              type="button"
              class="dsp-pill"
              class:active={noiseAmount === opt.val}
              on:click={() => handleNoiseAmountChange(opt.val, true)}
            >
              {$t(opt.key)}
            </button>
          {/each}
        </div>

        <div class="dsp-slider-wrapper">
          <SonarSlider
            label={$t('mic.amount')}
            ariaLabel={$t('mic.amount_aria')}
            min={0}
            max={100}
            step={1}
            defaultValue={0}
            unit="%"
            accentColor={MIC_ACCENT}
            zoneStart={70}
            zoneEnd={100}
            zoneColor="rgba(255, 82, 0, 0.28)"
            value={noiseAmount}
            onChange={(val) => handleNoiseAmountChange(val, false)}
            onCommit={(val) => handleNoiseAmountChange(val, true)}
            {onDragStateChange}
          />
          <div class="zone-legend" class:in-zone={inVoiceOnlyZone}>
            <span class="zone-marker-swatch" aria-hidden="true"></span>
            <span>{$t('mic.voice_only_zone')}</span>
          </div>
        </div>

        <!-- 3 Compact AI Noise Sub-Toggles -->
        <div class="ai-sub-toggles" class:disabled={!noiseEnabled}>
          <button
            type="button"
            class="sub-toggle-row"
            class:active={localPreset.noise_canceller?.background_suppression ?? true}
            aria-pressed={localPreset.noise_canceller?.background_suppression ?? true}
            disabled={!noiseEnabled}
            on:click={() =>
              handleNoiseSubToggle(
                'background_suppression',
                !(localPreset.noise_canceller?.background_suppression ?? true)
              )}
          >
            <div class="sub-toggle-text">
              <span class="sub-toggle-name">{$t('mic.bg_suppression')}</span>
              <span class="sub-toggle-hint">{$t('mic.bg_suppression_desc')}</span>
            </div>
            <span class="sub-led" aria-hidden="true"></span>
          </button>

          <button
            type="button"
            class="sub-toggle-row"
            class:active={localPreset.noise_canceller?.impact_suppression ?? true}
            aria-pressed={localPreset.noise_canceller?.impact_suppression ?? true}
            disabled={!noiseEnabled}
            on:click={() =>
              handleNoiseSubToggle(
                'impact_suppression',
                !(localPreset.noise_canceller?.impact_suppression ?? true)
              )}
          >
            <div class="sub-toggle-text">
              <span class="sub-toggle-name">{$t('mic.impact_suppression')}</span>
              <span class="sub-toggle-hint">{$t('mic.impact_suppression_desc')}</span>
            </div>
            <span class="sub-led" aria-hidden="true"></span>
          </button>

          <button
            type="button"
            class="sub-toggle-row"
            class:active={localPreset.noise_canceller?.ambient_reduction ?? false}
            aria-pressed={localPreset.noise_canceller?.ambient_reduction ?? false}
            disabled={!noiseEnabled}
            on:click={() =>
              handleNoiseSubToggle(
                'ambient_reduction',
                !(localPreset.noise_canceller?.ambient_reduction ?? false)
              )}
          >
            <div class="sub-toggle-text">
              <span class="sub-toggle-name">{$t('mic.ambient_reduction')}</span>
              <span class="sub-toggle-hint">{$t('mic.ambient_reduction_desc')}</span>
            </div>
            <span class="sub-led" aria-hidden="true"></span>
          </button>
        </div>
      </div>

      <!-- 2. Noise Gate (real meter.gate_open + hold_ms) -->
      <div class="card dsp-card">
        <div class="card-header">
          <div class="card-title">
            <Shield size={15} color={MIC_ACCENT} aria-hidden="true" />
            <span>{$t('mic.noise_gate')}</span>
          </div>
          <label class="toggle-switch">
            <input
              type="checkbox"
              aria-label={$t('mic.toggle_gate')}
              checked={gateEnabled}
              on:change={(e) => patchGate({ enabled: e.currentTarget.checked }, true)}
            />
            <span class="toggle-slider"></span>
          </label>
        </div>
        <p class="dsp-desc">{$t('mic.noise_gate_desc')}</p>

        <div class="dsp-meter-row">
          {#if gateEnabled && isGateOpen}
            <span class="gate-status-pill open">{$t('mic.gate_open')}</span>
          {:else if gateEnabled}
            <span class="gate-status-pill closed">{$t('mic.gate_closed')}</span>
          {:else}
            <span class="gate-status-pill closed">{$t('mic.bypass')}</span>
          {/if}
        </div>

        <div class="dsp-controls-list">
          <SonarSlider
            label={$t('mic.threshold')}
            ariaLabel={$t('mic.gate_threshold_aria')}
            min={-60}
            max={-10}
            step={1}
            defaultValue={-40}
            unit="dBFS"
            accentColor={MIC_ACCENT}
            value={gateThreshold}
            disabled={!gateEnabled}
            onChange={(val) => patchGate({ threshold_db: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.attack')}
            ariaLabel={$t('mic.gate_attack_aria')}
            min={1}
            max={100}
            step={1}
            defaultValue={10}
            unit="ms"
            accentColor={MIC_ACCENT}
            value={gateAttack}
            disabled={!gateEnabled}
            onChange={(val) => patchGate({ attack_ms: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.hold')}
            ariaLabel={$t('mic.gate_hold')}
            min={0}
            max={500}
            step={5}
            defaultValue={50}
            unit="ms"
            accentColor={MIC_ACCENT}
            value={gateHold}
            disabled={!gateEnabled}
            onChange={(val) => patchGate({ hold_ms: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.release')}
            ariaLabel={$t('mic.gate_release_aria')}
            min={10}
            max={1000}
            step={5}
            defaultValue={100}
            unit="ms"
            accentColor={MIC_ACCENT}
            value={gateRelease}
            disabled={!gateEnabled}
            onChange={(val) => patchGate({ release_ms: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.hysteresis')}
            ariaLabel={$t('mic.gate_hysteresis_aria')}
            min={0}
            max={12}
            step={0.5}
            defaultValue={6}
            unit="dB"
            accentColor={MIC_ACCENT}
            value={gateHysteresis}
            disabled={!gateEnabled}
            onChange={(val) => patchGate({ hysteresis_db: val })}
            {onDragStateChange}
          />
        </div>
      </div>

      <!-- 3. Compressor (real meter.compressor_gr_db + attack_ms & release_ms) -->
      <div class="card dsp-card">
        <div class="card-header">
          <div class="card-title">
            <Volume2 size={15} color={MIC_ACCENT} aria-hidden="true" />
            <span>{$t('mic.compressor')}</span>
          </div>
          <label class="toggle-switch">
            <input
              type="checkbox"
              aria-label={$t('mic.toggle_compressor')}
              checked={compEnabled}
              on:change={(e) => patchCompressor({ enabled: e.currentTarget.checked }, true)}
            />
            <span class="toggle-slider"></span>
          </label>
        </div>
        <p class="dsp-desc">{$t('mic.compressor_desc')}</p>

        <div class="dsp-meter-row">
          <span class="compressor-gr-pill numeric-ltr" dir="ltr" class:active={compGrDb > 0.05}>
            {compGrDb > 0.05
              ? $t('mic.gain_reduction_val', { reduction: compGrDb.toFixed(1) })
              : $t('mic.gain_reduction_zero')}
          </span>
        </div>

        <div class="dsp-controls-list">
          <SonarSlider
            label={$t('mic.threshold')}
            ariaLabel={$t('mic.comp_threshold_aria')}
            min={-40}
            max={0}
            step={1}
            defaultValue={-18}
            unit="dBFS"
            accentColor={MIC_ACCENT}
            value={compThreshold}
            disabled={!compEnabled}
            onChange={(val) => patchCompressor({ threshold_db: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.ratio')}
            ariaLabel={$t('mic.comp_ratio_aria')}
            min={1}
            max={20}
            step={0.5}
            defaultValue={3}
            unit=":1"
            accentColor={MIC_ACCENT}
            value={compRatio}
            disabled={!compEnabled}
            onChange={(val) => patchCompressor({ ratio: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.comp_attack')}
            ariaLabel={$t('mic.comp_attack')}
            min={1}
            max={100}
            step={1}
            defaultValue={10}
            unit="ms"
            accentColor={MIC_ACCENT}
            value={compAttack}
            disabled={!compEnabled}
            onChange={(val) => patchCompressor({ attack_ms: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.comp_release')}
            ariaLabel={$t('mic.comp_release')}
            min={10}
            max={1000}
            step={5}
            defaultValue={100}
            unit="ms"
            accentColor={MIC_ACCENT}
            value={compRelease}
            disabled={!compEnabled}
            onChange={(val) => patchCompressor({ release_ms: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.makeup_gain')}
            ariaLabel={$t('mic.comp_makeup_aria')}
            min={0}
            max={24}
            step={0.5}
            defaultValue={2}
            unit="dB"
            accentColor={MIC_ACCENT}
            value={compMakeup}
            disabled={!compEnabled}
            onChange={(val) => patchCompressor({ makeup_gain_db: val })}
            {onDragStateChange}
          />
          <SonarSlider
            label={$t('mic.soft_knee')}
            ariaLabel={$t('mic.comp_knee_aria')}
            min={0}
            max={12}
            step={0.5}
            defaultValue={3}
            unit="dB"
            accentColor={MIC_ACCENT}
            value={compKnee}
            disabled={!compEnabled}
            onChange={(val) => patchCompressor({ knee_db: val })}
            {onDragStateChange}
          />
        </div>
      </div>
    </div>
  </div>

  <!-- Save Custom Preset Modal (fully localized, zero blur) -->
  {#if isSavingCustom}
    <!-- svelte-ignore a11y-click-events-have-key-events -->
    <!-- svelte-ignore a11y-no-static-element-interactions -->
    <div class="custom-modal-backdrop" on:click={() => (isSavingCustom = false)}>
      <div
        class="custom-modal-box"
        role="dialog"
        tabindex="-1"
        aria-modal="true"
        aria-label={$t('mic.save_custom')}
        on:click|stopPropagation
        on:keydown|stopPropagation
      >
        <div class="modal-header">
          <BookmarkPlus size={18} color={MIC_ACCENT} aria-hidden="true" />
          <h3>{$t('mic.save_custom_title')}</h3>
        </div>
        <p class="modal-desc">{$t('mic.save_custom_desc')}</p>
        <input
          bind:this={customNameInputEl}
          type="text"
          class="custom-name-input"
          placeholder={$t('mic.preset_name_placeholder')}
          aria-label={$t('mic.preset_name_placeholder')}
          bind:value={customPresetName}
          on:keydown={(e) => {
            if (e.key === 'Enter') handleConfirmSaveCustom();
            if (e.key === 'Escape') isSavingCustom = false;
          }}
        />
        <div class="modal-btn-row">
          <button type="button" class="btn-cancel" on:click={() => (isSavingCustom = false)}>
            {$t('common.cancel')}
          </button>
          <button
            type="button"
            class="btn-confirm"
            disabled={!customPresetName.trim()}
            on:click={handleConfirmSaveCustom}
          >
            {$t('mic.save_preset_btn')}
          </button>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .channel-view {
    height: 100%;
    overflow-y: auto;
    padding: 18px 22px;
    background: var(--bg-app, #111317);
    display: flex;
    flex-direction: column;
    gap: 14px;
    user-select: none;
    font-family: var(--font-sans);
  }

  .preset-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    background: var(--bg-panel, #181B21);
    padding: 12px 16px;
    border-radius: var(--radius-md, 6px);
    border: 1px solid var(--border-subtle, #272B35);
    flex-wrap: wrap;
    gap: 12px;
  }

  .preset-info {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .preset-icon-badge {
    width: 36px;
    height: 36px;
    border-radius: var(--radius-sm, 4px);
    background: var(--bg-well, #20242D);
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border-subtle, #272B35);
    flex-shrink: 0;
  }

  .preset-titles {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .preset-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .preset-name {
    font-size: 14px;
    font-weight: 800;
    color: var(--text-primary, #F3F4F6);
  }

  .preset-ch-tag {
    font-size: 9.5px;
    font-weight: 800;
    font-family: var(--font-mono);
    padding: 1px 6px;
    border-radius: var(--radius-xs, 3px);
    border: 1px solid rgba(255, 82, 0, 0.4);
    color: var(--color-channel-mic, #FF5200);
    letter-spacing: 0.4px;
  }

  .fav-star-btn {
    width: 26px;
    height: 26px;
    border-radius: var(--radius-xs, 3px);
    background: transparent;
    border: 1px solid transparent;
    color: var(--text-muted, #7C8594);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: color var(--transition-fast), background-color var(--transition-fast);
  }

  .fav-star-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-well, #20242D);
  }

  .fav-star-btn.active {
    color: var(--color-accent-warning, #F59E0B);
  }

  .preset-desc {
    font-size: 11.5px;
    color: var(--text-secondary, #9CA3AF);
  }

  .header-controls {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .device-select-container {
    width: 196px;
  }

  /* Uniform 34px Listen Live & Sidetone Volume */
  .monitor-wrapper {
    display: flex;
    align-items: center;
    height: 34px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    transition: border-color var(--transition-fast), background-color var(--transition-fast);
  }

  .monitor-wrapper:hover {
    border-color: var(--border-strong, #363C4A);
  }

  .monitor-wrapper.active {
    background: var(--color-accent-brand-subtle);
    border-color: var(--color-channel-mic, #FF5200);
  }

  .monitor-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 100%;
    padding: 0 11px;
    background: transparent;
    border: none;
    color: var(--text-secondary, #9CA3AF);
    font-size: 11px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    white-space: nowrap;
    transition: color var(--transition-fast);
  }

  .monitor-btn:hover {
    color: var(--text-primary, #F3F4F6);
  }

  .monitor-btn.active {
    color: var(--color-channel-mic, #FF5200);
  }

  .monitor-vol-box {
    display: flex;
    align-items: center;
    gap: 7px;
    padding-inline-end: 9px;
    padding-inline-start: 8px;
    border-inline-start: 1px solid var(--border-strong, #363C4A);
  }

  .monitor-slider-wrap {
    width: 68px;
  }

  .monitor-vol-text {
    font-size: 10.5px;
    font-weight: 700;
    color: var(--color-channel-mic, #FF5200);
    min-width: 30px;
    text-align: end;
  }

  /* Uniform 34px Mic Test Recorder Controls */
  .mic-test-group {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .mic-test-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 34px;
    padding: 0 11px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    color: var(--text-primary, #F3F4F6);
    font-size: 11px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    white-space: nowrap;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast);
  }

  .mic-test-btn.icon-only {
    width: 34px;
    padding: 0;
    justify-content: center;
  }

  .mic-test-btn:hover {
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .mic-test-btn.recording {
    background: var(--color-accent-danger-subtle);
    border-color: var(--color-accent-danger, #EF4444);
    color: var(--color-accent-danger, #EF4444);
  }

  .mic-test-btn.looping {
    background: var(--color-accent-success-subtle);
    border-color: var(--color-accent-success, #00E599);
    color: var(--color-accent-success, #00E599);
  }

  .rec-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--color-accent-danger, #EF4444);
    animation: rec-blink 1s ease-in-out infinite;
  }

  @keyframes rec-blink {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.25; }
  }

  .preset-actions-right {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .browse-btn,
  .save-custom-btn,
  .reset-preset-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 34px;
    padding: 0 11px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    color: var(--text-primary, #F3F4F6);
    font-size: 11px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    white-space: nowrap;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .reset-preset-btn {
    border-color: rgba(255, 82, 0, 0.45);
    color: var(--color-channel-mic, #FF5200);
  }

  .browse-btn:hover,
  .save-custom-btn:hover {
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .reset-preset-btn:hover {
    background: var(--color-accent-brand-subtle);
    border-color: var(--color-channel-mic, #FF5200);
  }

  .favorites-strip {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .fav-label {
    font-size: 10px;
    font-weight: 800;
    color: var(--text-muted, #7C8594);
    letter-spacing: 0.5px;
    flex-shrink: 0;
    text-transform: uppercase;
  }

  .fav-slots {
    display: flex;
    align-items: center;
    gap: 6px;
    overflow-x: auto;
    padding-bottom: 2px;
  }

  .fav-pill {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    color: var(--text-secondary, #9CA3AF);
    font-size: 11px;
    font-weight: 600;
    font-family: var(--font-sans);
    cursor: pointer;
    white-space: nowrap;
    transition: color var(--transition-fast), background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .fav-pill:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-well, #20242D);
    border-color: var(--border-strong, #363C4A);
  }

  .fav-pill.active {
    background: var(--color-accent-brand-subtle);
    border-color: var(--color-channel-mic, #FF5200);
    color: var(--color-channel-mic, #FF5200);
    font-weight: 700;
  }

  .fav-idx {
    font-weight: 800;
    opacity: 0.7;
  }

  :global(.fav-pill .pill-star) {
    color: var(--color-accent-warning, #F59E0B);
    flex-shrink: 0;
  }

  .cards-grid {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .card {
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-md, 6px);
    padding: 16px 18px;
  }

  .card-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 10px;
  }

  .card-title {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 11px;
    font-weight: 800;
    color: var(--text-primary, #F3F4F6);
    letter-spacing: 0.5px;
    text-transform: uppercase;
  }

  .card-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .toggle-switch {
    position: relative;
    display: inline-block;
    width: 38px;
    height: 20px;
    flex-shrink: 0;
  }

  .toggle-switch input {
    opacity: 0;
    width: 0;
    height: 0;
  }

  .toggle-slider {
    position: absolute;
    cursor: pointer;
    inset: 0;
    background-color: var(--bg-well, #20242D);
    border: 1px solid var(--border-strong, #363C4A);
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
    border-radius: 20px;
  }

  .toggle-slider:before {
    position: absolute;
    content: '';
    height: 14px;
    width: 14px;
    left: 2px;
    bottom: 2px;
    background-color: var(--text-secondary, #9CA3AF);
    transition: transform var(--transition-fast), background-color var(--transition-fast);
    border-radius: 50%;
  }

  .toggle-switch input:checked + .toggle-slider {
    background-color: var(--color-accent-brand-subtle);
    border-color: var(--color-channel-mic, #FF5200);
  }

  .toggle-switch input:checked + .toggle-slider:before {
    transform: translateX(18px);
    background-color: var(--color-channel-mic, #FF5200);
  }

  .toggle-switch input:focus-visible + .toggle-slider {
    outline: 2px solid var(--focus-ring-color, #FF5200);
    outline-offset: 2px;
  }

  .voice-tone-section {
    margin-top: 14px;
    padding-top: 12px;
    border-top: 1px solid var(--border-subtle, #272B35);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .voice-tone-title {
    font-size: 10px;
    font-weight: 800;
    letter-spacing: 0.6px;
    color: var(--text-secondary, #9CA3AF);
    text-transform: uppercase;
  }

  .quick-tone-grid {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 16px;
  }

  .dsp-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 14px;
  }

  .dsp-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .dsp-card .card-header {
    margin-bottom: 0;
  }

  .dsp-desc {
    font-size: 11.5px;
    color: var(--text-secondary, #9CA3AF);
    line-height: 1.45;
    margin: 0;
  }

  .dsp-badge {
    font-size: 10px;
    font-weight: 800;
    font-family: var(--font-mono);
    padding: 2px 7px;
    border-radius: var(--radius-xs, 3px);
    background: var(--bg-well, #20242D);
    color: var(--text-secondary, #9CA3AF);
    border: 1px solid var(--border-subtle, #272B35);
    text-transform: uppercase;
  }

  .dsp-badge.active {
    background: var(--color-accent-brand-subtle);
    color: var(--color-channel-mic, #FF5200);
    border-color: var(--color-channel-mic, #FF5200);
  }

  .dsp-presets-row {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 5px;
  }

  .dsp-pill {
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    color: var(--text-secondary, #9CA3AF);
    font-size: 10px;
    font-weight: 700;
    font-family: var(--font-sans);
    padding: 6px 4px;
    cursor: pointer;
    text-align: center;
    transition: color var(--transition-fast), background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .dsp-pill:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .dsp-pill.active {
    background: var(--color-accent-brand-subtle);
    border-color: var(--color-channel-mic, #FF5200);
    color: var(--color-channel-mic, #FF5200);
  }

  .dsp-slider-wrapper {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .zone-legend {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 10px;
    font-weight: 600;
    color: var(--text-muted, #7C8594);
  }

  .zone-legend.in-zone {
    color: var(--color-channel-mic, #FF5200);
  }

  .zone-marker-swatch {
    width: 10px;
    height: 4px;
    border-radius: 1px;
    background: rgba(255, 82, 0, 0.55);
    flex-shrink: 0;
  }

  .ai-sub-toggles {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 2px;
  }

  .ai-sub-toggles.disabled {
    opacity: 0.45;
  }

  .sub-toggle-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    padding: 7px 10px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    cursor: pointer;
    text-align: start;
    font-family: var(--font-sans);
    transition: border-color var(--transition-fast), background-color var(--transition-fast);
  }

  .sub-toggle-row:hover:not(:disabled) {
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .sub-toggle-row.active {
    border-color: rgba(255, 82, 0, 0.45);
    background: rgba(255, 82, 0, 0.08);
  }

  .sub-toggle-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }

  .sub-toggle-name {
    font-size: 11px;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
  }

  .sub-toggle-hint {
    font-size: 10px;
    color: var(--text-secondary, #9CA3AF);
  }

  .sub-led {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--border-strong, #363C4A);
    flex-shrink: 0;
  }

  .sub-toggle-row.active .sub-led {
    background: var(--color-channel-mic, #FF5200);
  }

  .dsp-meter-row {
    display: flex;
    align-items: center;
  }

  .gate-status-pill {
    font-size: 10px;
    font-weight: 800;
    padding: 3px 8px;
    border-radius: var(--radius-xs, 3px);
    letter-spacing: 0.4px;
    transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
  }

  .gate-status-pill.open {
    background: var(--color-accent-success-subtle);
    color: var(--color-accent-success, #00E599);
    border: 1px solid var(--color-accent-success, #00E599);
  }

  .gate-status-pill.closed {
    background: var(--bg-well, #20242D);
    color: var(--text-secondary, #9CA3AF);
    border: 1px solid var(--border-subtle, #272B35);
  }

  .compressor-gr-pill {
    font-size: 10px;
    font-weight: 800;
    padding: 3px 8px;
    border-radius: var(--radius-xs, 3px);
    background: var(--bg-well, #20242D);
    color: var(--text-secondary, #9CA3AF);
    border: 1px solid var(--border-subtle, #272B35);
    transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
  }

  .compressor-gr-pill.active {
    background: var(--color-accent-info-subtle);
    color: var(--color-accent-info, #00B4D8);
    border-color: var(--color-accent-info, #00B4D8);
  }

  .dsp-controls-list {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  /* Save Custom Modal */
  .custom-modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(11, 13, 17, 0.82);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 1000;
  }

  .custom-modal-box {
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-strong, #363C4A);
    border-radius: var(--radius-md, 6px);
    box-shadow: var(--shadow-depth-lg);
    width: 390px;
    max-width: calc(100vw - 32px);
    padding: 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .modal-header {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .modal-header h3 {
    margin: 0;
    font-size: 15px;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
  }

  .modal-desc {
    font-size: 12px;
    color: var(--text-secondary, #9CA3AF);
    margin: 0;
    line-height: 1.45;
  }

  .custom-name-input {
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    padding: 8px 12px;
    color: var(--text-primary, #F3F4F6);
    font-size: 13px;
    font-family: var(--font-sans);
    outline: none;
  }

  .custom-name-input:focus {
    border-color: var(--color-channel-mic, #FF5200);
  }

  .modal-btn-row {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }

  .btn-cancel {
    padding: 7px 14px;
    border-radius: var(--radius-sm, 4px);
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    color: var(--text-secondary, #9CA3AF);
    font-size: 12px;
    font-weight: 600;
    font-family: var(--font-sans);
    cursor: pointer;
  }

  .btn-cancel:hover {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--border-strong, #363C4A);
  }

  .btn-confirm {
    padding: 7px 16px;
    border-radius: var(--radius-sm, 4px);
    background: var(--color-channel-mic, #FF5200);
    border: none;
    color: #FFFFFF;
    font-size: 12px;
    font-weight: 800;
    font-family: var(--font-sans);
    cursor: pointer;
  }

  .btn-confirm:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
</style>
