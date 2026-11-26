<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import type { ChannelId, SystemStatus, Preset, ChannelMeter } from '../types';
  import TopNav from '../lib/TopNav.svelte';
  import MixerTab from '../lib/MixerTab.svelte';
  import ChannelTab from '../lib/ChannelTab.svelte';
  import MicTab from '../lib/MicTab.svelte';
  import PresetBrowserModal from '../lib/PresetBrowserModal.svelte';
  import SettingsModal from '../lib/SettingsModal.svelte';
  import { X } from '@lucide/svelte';
  import { t, setLanguage } from '../lib/i18n';

  type TabId = 'mixer' | ChannelId;

  interface ToastItem {
    id: number;
    message: string;
    variant: 'info' | 'success' | 'error';
  }

  let activeTab: TabId = 'mixer';
  let isPresetBrowserOpen = false;
  let isSettingsOpen = false;
  let streamerMode = false;
  let browserTargetChannel: ChannelId = 'game';
  let languageInitialized = false;

  let isQuitting = false;
  let statusTimer: ReturnType<typeof setInterval> | null = null;
  let meterTimer: ReturnType<typeof setInterval> | null = null;
  let meterInFlight = false;
  let statusLoaded = false;
  let unlistenStatusChanged: UnlistenFn | null = null;

  // Clean drag-lock + interaction timestamp so background polls NEVER clobber active drags
  let lastUserActionAt = 0;
  let activeDragCount = 0;

  function markUserInteraction() {
    lastUserActionAt = Date.now();
  }

  function handleDragStateChange(dragging: boolean) {
    if (dragging) {
      activeDragCount += 1;
      markUserInteraction();
    } else {
      activeDragCount = Math.max(0, activeDragCount - 1);
      markUserInteraction();
    }
  }

  // Sleek Dark Toast Notification Stack
  let toasts: ToastItem[] = [];
  let toastSeq = 0;

  function showToast(message: string, variant: 'info' | 'success' | 'error' = 'info') {
    const id = ++toastSeq;
    toasts = [...toasts.slice(-3), { id, message, variant }];
    setTimeout(() => {
      toasts = toasts.filter((item) => item.id !== id);
    }, 3600);
  }

  function dismissToast(id: number) {
    toasts = toasts.filter((item) => item.id !== id);
  }

  // Initial fallback status
  let status: SystemStatus = {
    config: {
      language: 'en',
      active_presets: {
        master: 'game_flat',
        game: 'game_cs2',
        chat: 'chat_clear_voice',
        media: 'media_music_bass',
        aux: 'game_flat',
        mic: 'mic_broadcast',
      },
      volumes: {
        master: 100,
        game: 100,
        chat: 100,
        media: 100,
        aux: 100,
        mic: 100,
      },
      muted: {
        master: false,
        game: false,
        chat: false,
        media: false,
        aux: false,
        mic: false,
      },
      chatmix: 0,
      routing_rules: [],
      app_volumes: {},
      app_muted: {},
      auto_game_detection: true,
      close_to_tray: true,
      favorite_presets: {},
      custom_presets: {},
    },
    devices: [],
    streams: [],
    active_game: null,
    capabilities: {
      rnnoise: true,
      gate: true,
      compressor: true,
      biquad_eq: true,
    },
    mic_monitor_enabled: false,
    mic_monitor_volume: 50,
    mic_test_state: 'idle',
  };

  let meters: Record<ChannelId, ChannelMeter> = {
    master: { peak_dbfs: -100, rms_dbfs: -100 },
    game: { peak_dbfs: -100, rms_dbfs: -100 },
    chat: { peak_dbfs: -100, rms_dbfs: -100 },
    media: { peak_dbfs: -100, rms_dbfs: -100 },
    aux: { peak_dbfs: -100, rms_dbfs: -100 },
    mic: { peak_dbfs: -100, rms_dbfs: -100 },
  };

  let builtinPresets: Preset[] = [];

  $: allPresets = (() => {
    const customMap = status?.config?.custom_presets || {};
    const merged = builtinPresets.map((bp) => (customMap[bp.id] ? customMap[bp.id] : bp));
    const builtinIds = new Set(builtinPresets.map((bp) => bp.id));
    const extraCustom = Object.values(customMap).filter((cp) => !builtinIds.has(cp.id));
    return [...merged, ...extraCustom];
  })();

  function isPollingPaused(): boolean {
    return (
      isQuitting ||
      activeDragCount > 0 ||
      (typeof document !== 'undefined' && document.hidden)
    );
  }

  async function fetchStatus(force = false) {
    if (isQuitting) return;
    if (!force && (isPollingPaused() || Date.now() - lastUserActionAt < 1200)) {
      return;
    }
    try {
      const res = await invoke<SystemStatus>('get_status');
      if (isQuitting) return;
      if (!force && (activeDragCount > 0 || Date.now() - lastUserActionAt < 1200)) {
        return;
      }
      status = {
        ...res,
        mic_test_state: res.mic_test_state ?? 'idle',
      };
      statusLoaded = true;
      streamerMode = Boolean(res.config.streamer_mode);
      if (!languageInitialized && res.config.language) {
        setLanguage(res.config.language === 'ar' ? 'ar' : 'en');
        languageInitialized = true;
      }
    } catch (e) {
      console.warn('Could not fetch status from daemon:', e);
      statusLoaded = true;
    }
  }

  async function fetchMeters() {
    if (meterInFlight || isQuitting || (typeof document !== 'undefined' && document.hidden)) {
      return;
    }
    meterInFlight = true;
    try {
      const res = await invoke<Record<ChannelId, ChannelMeter>>('get_meters');
      if (res && !isQuitting) {
        meters = res;
      }
    } catch {
      // Ignore transient background meter polling errors
    } finally {
      meterInFlight = false;
    }
  }

  async function fetchPresets() {
    try {
      const presets = await invoke<Preset[]>('get_builtin_presets');
      builtinPresets = presets;
    } catch (e) {
      console.warn('Could not fetch presets:', e);
    }
  }

  function handleIpcError(err: unknown) {
    const detail = typeof err === 'string' ? err : err instanceof Error ? err.message : '';
    showToast(
      detail ? `${$t('toast.error_prefix')}: ${detail}` : $t('toast.error_prefix'),
      'error'
    );
  }

  async function handleSetVolume(channel: ChannelId, volume: number) {
    markUserInteraction();
    const prev = status.config.volumes[channel];
    status.config.volumes[channel] = volume;
    status = { ...status };
    try {
      await invoke('set_volume', { channel, volume });
    } catch (e) {
      status.config.volumes[channel] = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetMute(channel: ChannelId, muted: boolean) {
    markUserInteraction();
    const prev = status.config.muted[channel];
    status.config.muted[channel] = muted;
    status = { ...status };
    try {
      await invoke('set_mute', { channel, muted });
    } catch (e) {
      status.config.muted[channel] = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetChatMix(value: number) {
    markUserInteraction();
    const prev = status.config.chatmix;
    status.config.chatmix = value;
    status = { ...status };
    try {
      await invoke('set_chatmix', { value });
    } catch (e) {
      status.config.chatmix = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleRouteApp(binaryName: string, targetChannel: ChannelId) {
    markUserInteraction();
    const prevStreams = status.streams;
    const lowerTarget = binaryName.toLowerCase();
    status.streams = (status.streams || []).map((s) => {
      if (
        s.binary_name.toLowerCase() === lowerTarget ||
        s.app_name.toLowerCase() === lowerTarget ||
        (lowerTarget === 'discord' && /webrtc\s*voiceengine/i.test(s.app_name))
      ) {
        return { ...s, current_channel: targetChannel };
      }
      return s;
    });
    status = { ...status };
    try {
      await invoke('route_app', { binaryName, targetChannel });
    } catch (e) {
      status.streams = prevStreams;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetAppVolume(binaryName: string, volume: number) {
    markUserInteraction();
    const appVolumes = status.config.app_volumes ?? (status.config.app_volumes = {});
    const prev = appVolumes[binaryName];
    appVolumes[binaryName] = volume;
    status = { ...status };
    try {
      await invoke('set_app_volume', { binaryName, volume });
    } catch (e) {
      if (prev === undefined) delete appVolumes[binaryName];
      else appVolumes[binaryName] = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetAppMute(binaryName: string, muted: boolean) {
    markUserInteraction();
    const appMuted = status.config.app_muted ?? (status.config.app_muted = {});
    const prev = appMuted[binaryName];
    appMuted[binaryName] = muted;
    status = { ...status };
    try {
      await invoke('set_app_mute', { binaryName, muted });
    } catch (e) {
      if (prev === undefined) delete appMuted[binaryName];
      else appMuted[binaryName] = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleToggleStreamer() {
    markUserInteraction();
    const prev = streamerMode;
    streamerMode = !streamerMode;
    status.config.streamer_mode = streamerMode;
    status = { ...status };
    try {
      await invoke('set_streamer_mode', { enabled: streamerMode });
    } catch (e) {
      streamerMode = prev;
      status.config.streamer_mode = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetPersonalMix(channel: ChannelId, enabled: boolean) {
    markUserInteraction();
    const personalMix = status.config.personal_mix ?? (status.config.personal_mix = {});
    const prev = personalMix[channel];
    personalMix[channel] = enabled;
    status = { ...status };
    try {
      await invoke('set_personal_mix', { channel, enabled });
    } catch (e) {
      personalMix[channel] = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetStreamMix(channel: ChannelId, enabled: boolean) {
    markUserInteraction();
    const streamMix = status.config.stream_mix ?? (status.config.stream_mix = {});
    const prev = streamMix[channel];
    streamMix[channel] = enabled;
    status = { ...status };
    try {
      await invoke('set_stream_mix', { channel, enabled });
    } catch (e) {
      streamMix[channel] = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleApplyPreset(preset: Preset) {
    markUserInteraction();
    const ch = activeTab === 'mixer' ? browserTargetChannel : activeTab;
    const prevId = status.config.active_presets[ch];
    status.config.active_presets[ch] = preset.id;
    status = { ...status };
    isPresetBrowserOpen = false;
    try {
      await invoke('set_preset', { channel: ch, presetId: preset.id });
    } catch (e) {
      status.config.active_presets[ch] = prevId;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSavePreset(channel: ChannelId, preset: Preset) {
    markUserInteraction();
    const customPresets = status.config.custom_presets ?? (status.config.custom_presets = {});
    const prevCustom = customPresets[preset.id];
    const prevActive = status.config.active_presets[channel];
    customPresets[preset.id] = JSON.parse(JSON.stringify(preset));
    status.config.active_presets[channel] = preset.id;
    status = { ...status };
    try {
      await invoke('save_preset', { channel, preset });
    } catch (e) {
      if (prevCustom === undefined) delete customPresets[preset.id];
      else customPresets[preset.id] = prevCustom;
      status.config.active_presets[channel] = prevActive;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleToggleFavorite(channel: ChannelId, presetId: string) {
    markUserInteraction();
    const favMap = status.config.favorite_presets ?? (status.config.favorite_presets = {});
    const prevList = [...(favMap[channel] || [])];
    const nextList = prevList.includes(presetId)
      ? prevList.filter((id) => id !== presetId)
      : [...prevList, presetId];
    favMap[channel] = nextList;
    status = { ...status };
    try {
      await invoke('toggle_favorite_preset', { channel, presetId });
    } catch (e) {
      favMap[channel] = prevList;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSelectPreset(channel: ChannelId, presetId: string) {
    markUserInteraction();
    const prevId = status.config.active_presets[channel];
    status.config.active_presets[channel] = presetId;
    status = { ...status };
    try {
      await invoke('set_preset', { channel, presetId });
    } catch (e) {
      status.config.active_presets[channel] = prevId;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleResetPreset(channel: ChannelId, presetId: string) {
    markUserInteraction();
    if (status.config.custom_presets && status.config.custom_presets[presetId]) {
      delete status.config.custom_presets[presetId];
      status = { ...status };
    }
    try {
      await invoke('reset_preset', { channel, presetId });
      showToast($t('toast.preset_reset'), 'info');
    } catch {
      const original = builtinPresets.find((bp) => bp.id === presetId);
      if (original) {
        try {
          await invoke('save_preset', { channel, preset: original });
          showToast($t('toast.preset_reset'), 'info');
        } catch (err) {
          handleIpcError(err);
        }
      }
    }
    await fetchStatus(true);
  }

  async function handleDeleteCustomPreset(presetId: string) {
    markUserInteraction();
    const prevCustom = status.config.custom_presets?.[presetId];
    if (status.config.custom_presets && status.config.custom_presets[presetId]) {
      delete status.config.custom_presets[presetId];
      status = { ...status };
    }
    try {
      await invoke('delete_custom_preset', { presetId });
      showToast($t('toast.preset_deleted'), 'info');
      await fetchStatus(true);
    } catch (e) {
      if (prevCustom && status.config.custom_presets) {
        status.config.custom_presets[presetId] = prevCustom;
        status = { ...status };
      }
      handleIpcError(e);
    }
  }

  async function handleSaveCustomPreset(channel: ChannelId, preset: Preset) {
    markUserInteraction();
    const customPresets = status.config.custom_presets ?? (status.config.custom_presets = {});
    const prevActive = status.config.active_presets[channel];
    customPresets[preset.id] = JSON.parse(JSON.stringify(preset));
    status.config.active_presets[channel] = preset.id;
    status = { ...status };
    try {
      await invoke('save_custom_preset', { channel, preset });
      showToast($t('toast.preset_saved'), 'success');
    } catch (e) {
      delete customPresets[preset.id];
      status.config.active_presets[channel] = prevActive;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetMicMonitor(enabled: boolean, volume: number) {
    markUserInteraction();
    const prevEnabled = status.mic_monitor_enabled;
    const prevVol = status.mic_monitor_volume;
    status.mic_monitor_enabled = enabled;
    status.mic_monitor_volume = volume;
    status = { ...status };
    try {
      await invoke('set_mic_monitor', { enabled, volume });
    } catch (e) {
      status.mic_monitor_enabled = prevEnabled;
      status.mic_monitor_volume = prevVol;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleStartMicTestRecord() {
    markUserInteraction();
    const prev = status.mic_test_state ?? 'idle';
    status.mic_test_state = 'recording';
    status = { ...status };
    try {
      await invoke('start_mic_test_record');
      showToast($t('toast.mic_test_started'), 'info');
    } catch (e) {
      status.mic_test_state = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handlePlayMicTestLoop() {
    markUserInteraction();
    const prev = status.mic_test_state ?? 'idle';
    status.mic_test_state = 'playing_loop';
    status = { ...status };
    try {
      await invoke('play_mic_test_loop');
      showToast($t('toast.mic_test_looping'), 'info');
    } catch (e) {
      status.mic_test_state = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleStopMicTest() {
    markUserInteraction();
    const prev = status.mic_test_state ?? 'idle';
    status.mic_test_state = 'idle';
    status = { ...status };
    try {
      await invoke('stop_mic_test');
      showToast($t('toast.mic_test_stopped'), 'info');
    } catch (e) {
      status.mic_test_state = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleToggleAutoDetect(enabled: boolean) {
    markUserInteraction();
    const prev = status.config.auto_game_detection;
    status.config.auto_game_detection = enabled;
    status = { ...status };
    try {
      await invoke('set_auto_game_detection', { enabled });
    } catch (e) {
      status.config.auto_game_detection = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetCloseToTray(enabled: boolean) {
    markUserInteraction();
    const prev = status.config.close_to_tray ?? true;
    status.config.close_to_tray = enabled;
    status = { ...status };
    try {
      await invoke('set_close_to_tray', { enabled });
    } catch (e) {
      status.config.close_to_tray = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetQuantum(quantum: number) {
    markUserInteraction();
    const prev = status.config.buffer_quantum;
    status.config.buffer_quantum = quantum;
    status = { ...status };
    try {
      await invoke('set_quantum', { quantum });
    } catch (e) {
      status.config.buffer_quantum = prev;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handleSetDevice(type: 'sink' | 'source', deviceName: string) {
    markUserInteraction();
    const prevOut = status.config.preferred_output_device;
    const prevIn = status.config.preferred_input_device;
    if (type === 'sink') {
      status.config.preferred_output_device = deviceName === 'default' ? null : deviceName;
    } else {
      status.config.preferred_input_device = deviceName === 'default' ? null : deviceName;
    }
    status = { ...status };
    try {
      await invoke('set_audio_device', { deviceType: type, deviceName });
      showToast($t('toast.device_switched'), 'success');
      await fetchStatus(true);
    } catch (e) {
      status.config.preferred_output_device = prevOut;
      status.config.preferred_input_device = prevIn;
      status = { ...status };
      handleIpcError(e);
    }
  }

  async function handlePanicReset() {
    markUserInteraction();
    try {
      await invoke('panic_reset');
      await fetchStatus(true);
      showToast($t('toast.panic_done'), 'success');
    } catch (e) {
      handleIpcError(e);
    }
  }

  function clearPollingTimers() {
    if (statusTimer) {
      clearInterval(statusTimer);
      statusTimer = null;
    }
    if (meterTimer) {
      clearInterval(meterTimer);
      meterTimer = null;
    }
  }

  async function handleQuitApp() {
    isQuitting = true;
    clearPollingTimers();
    try {
      await invoke('quit_app');
    } catch (e) {
      isQuitting = false;
      handleIpcError(e);
    }
  }

  function openPresetBrowser(channel: ChannelId) {
    browserTargetChannel = channel;
    isPresetBrowserOpen = true;
  }

  function handleGlobalKeyDown(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey) {
      const tabMap: Record<string, TabId> = {
        '1': 'mixer',
        '2': 'game',
        '3': 'chat',
        '4': 'media',
        '5': 'aux',
        '6': 'mic',
      };
      if (e.key in tabMap) {
        e.preventDefault();
        activeTab = tabMap[e.key];
        return;
      }
      if (e.key.toLowerCase() === 'k') {
        e.preventDefault();
        if (isPresetBrowserOpen) {
          isPresetBrowserOpen = false;
        } else {
          isSettingsOpen = false;
          openPresetBrowser(activeTab === 'mixer' ? 'game' : activeTab);
        }
        return;
      }
      if (e.key === ',') {
        e.preventDefault();
        isPresetBrowserOpen = false;
        isSettingsOpen = !isSettingsOpen;
        return;
      }
    }
  }

  function handleVisibilityChange() {
    if (typeof document !== 'undefined' && !document.hidden && !isQuitting) {
      fetchStatus(true);
      fetchMeters();
    }
  }

  onMount(() => {
    fetchPresets();
    fetchStatus(true);
    statusTimer = setInterval(() => fetchStatus(false), 1500);
    meterTimer = setInterval(fetchMeters, 60);

    document.addEventListener('visibilitychange', handleVisibilityChange);

    listen('voicegg://status-changed', () => {
      fetchStatus(true);
    })
      .then((unlisten) => {
        unlistenStatusChanged = unlisten;
      })
      .catch(() => {
        // Non-Tauri browser preview fallback
      });

    return () => {
      clearPollingTimers();
      document.removeEventListener('visibilitychange', handleVisibilityChange);
      unlistenStatusChanged?.();
      unlistenStatusChanged = null;
    };
  });

  onDestroy(() => {
    clearPollingTimers();
    unlistenStatusChanged?.();
    unlistenStatusChanged = null;
  });

  $: currentChannelId = (activeTab === 'mixer' ? 'game' : activeTab) as ChannelId;
  $: currentPresetId = status.config.active_presets[currentChannelId] || 'game_flat';
  $: currentPresetObj =
    allPresets.find((p) => p.id === currentPresetId) ||
    allPresets.find((p) => p.category === currentChannelId) ||
    allPresets[0];
  $: currentFavorites = status.config.favorite_presets?.[currentChannelId] || [];
  $: browserFavorites = status.config.favorite_presets?.[browserTargetChannel] || [];
</script>

<svelte:window on:keydown={handleGlobalKeyDown} />

<div class="voicegg-app">
  <TopNav
    {activeTab}
    activeGame={status.active_game}
    {streamerMode}
    onSelectTab={(tab) => (activeTab = tab)}
    onOpenSettings={() => (isSettingsOpen = true)}
    onToggleStreamer={handleToggleStreamer}
  />

  {#if !statusLoaded}
    <div class="cold-start-loading" role="status" aria-live="polite">
      <div class="sonar-spinner" aria-hidden="true"></div>
      <span class="loading-label">{$t('common.loading_engine')}</span>
    </div>
  {:else}
    <main class="main-viewport">
      {#if activeTab === 'mixer'}
        <MixerTab
          {status}
          {allPresets}
          {streamerMode}
          micMonitorEnabled={status.mic_monitor_enabled}
          micMonitorVolume={status.mic_monitor_volume}
          {meters}
          onSetVolume={handleSetVolume}
          onSetMute={handleSetMute}
          onSetChatMix={handleSetChatMix}
          onRouteApp={handleRouteApp}
          onOpenPresetBrowser={openPresetBrowser}
          onSetDevice={handleSetDevice}
          onSetMicMonitor={handleSetMicMonitor}
          onSetAppVolume={handleSetAppVolume}
          onSetAppMute={handleSetAppMute}
          onSetPersonalMix={handleSetPersonalMix}
          onSetStreamMix={handleSetStreamMix}
          onDragStateChange={handleDragStateChange}
        />
      {:else if activeTab === 'mic'}
        {#if currentPresetObj}
          <MicTab
            currentPreset={currentPresetObj}
            {allPresets}
            {builtinPresets}
            favoritePresetIds={currentFavorites}
            devices={status.devices}
            preferredInputDevice={status.config.preferred_input_device ?? null}
            micMonitorEnabled={status.mic_monitor_enabled}
            micMonitorVolume={status.mic_monitor_volume}
            micTestState={status.mic_test_state ?? 'idle'}
            meter={meters['mic']}
            onChangePreset={(p) => handleSavePreset('mic', p)}
            onSelectPreset={(p) => handleSelectPreset('mic', p.id)}
            onResetPreset={handleResetPreset}
            onToggleFavorite={handleToggleFavorite}
            onOpenBrowser={() => openPresetBrowser('mic')}
            onSetDevice={handleSetDevice}
            onSetMicMonitor={handleSetMicMonitor}
            onStartMicTestRecord={handleStartMicTestRecord}
            onPlayMicTestLoop={handlePlayMicTestLoop}
            onStopMicTest={handleStopMicTest}
            onSaveCustomPreset={handleSaveCustomPreset}
            onDragStateChange={handleDragStateChange}
          />
        {/if}
      {:else}
        {#if currentPresetObj}
          <ChannelTab
            channel={activeTab as ChannelId}
            currentPreset={currentPresetObj}
            {allPresets}
            {builtinPresets}
            favoritePresetIds={currentFavorites}
            meter={meters[activeTab as ChannelId]}
            onApplyPreset={(p) => handleSavePreset(activeTab as ChannelId, p)}
            onSelectPreset={(p) => handleSelectPreset(activeTab as ChannelId, p.id)}
            onResetPreset={handleResetPreset}
            onToggleFavorite={handleToggleFavorite}
            onOpenBrowser={() => openPresetBrowser(activeTab as ChannelId)}
            onSaveCustomPreset={handleSaveCustomPreset}
            onDragStateChange={handleDragStateChange}
          />
        {/if}
      {/if}
    </main>
  {/if}

  <!-- Preset Browser Modal -->
  <PresetBrowserModal
    isOpen={isPresetBrowserOpen}
    activeChannel={browserTargetChannel}
    {allPresets}
    activePresetId={status.config.active_presets[browserTargetChannel] || ''}
    favoritePresetIds={browserFavorites}
    onClose={() => (isPresetBrowserOpen = false)}
    onSelectPreset={handleApplyPreset}
    onToggleFavorite={handleToggleFavorite}
    onDeletePreset={handleDeleteCustomPreset}
  />

  <!-- Settings Modal -->
  <SettingsModal
    isOpen={isSettingsOpen}
    {status}
    onClose={() => (isSettingsOpen = false)}
    onPanicReset={handlePanicReset}
    onQuitApp={handleQuitApp}
    onToggleAutoDetect={handleToggleAutoDetect}
    onSetCloseToTray={handleSetCloseToTray}
    onSetDevice={handleSetDevice}
    onSetQuantum={handleSetQuantum}
  />

  <!-- Sleek Dark Matte Toast Notification Stack -->
  {#if toasts.length > 0}
    <div class="toast-stack" role="status" aria-live="polite">
      {#each toasts as toast (toast.id)}
        <div class="toast-item {toast.variant}">
          <span class="toast-message">{toast.message}</span>
          <button
            type="button"
            class="toast-dismiss"
            aria-label={$t('common.close')}
            on:click={() => dismissToast(toast.id)}
          >
            <X size={13} aria-hidden="true" />
          </button>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  :global(*) {
    box-sizing: border-box;
    margin: 0;
    padding: 0;
  }

  :global(body) {
    background-color: var(--bg-app, #111317);
    color: var(--text-primary, #F3F4F6);
    font-family: var(--font-sans);
    overflow: hidden;
  }

  .voicegg-app {
    display: flex;
    flex-direction: column;
    height: 100vh;
    width: 100vw;
    background-color: var(--bg-app, #111317);
    position: relative;
  }

  .cold-start-loading {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
    background-color: var(--bg-app, #111317);
  }

  .sonar-spinner {
    width: 34px;
    height: 34px;
    border: 3px solid var(--border-subtle, #272B35);
    border-top-color: var(--color-accent-brand, #FF5200);
    border-radius: 50%;
    animation: sonar-spin 0.8s linear infinite;
  }

  @keyframes sonar-spin {
    from {
      transform: rotate(0deg);
    }
    to {
      transform: rotate(360deg);
    }
  }

  .loading-label {
    font-size: 12px;
    font-weight: 600;
    color: var(--text-secondary, #9CA3AF);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    font-family: var(--font-sans);
  }

  .main-viewport {
    flex: 1;
    overflow: hidden;
    background-color: var(--bg-app, #111317);
  }

  .toast-stack {
    position: fixed;
    bottom: 18px;
    inset-inline-end: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    z-index: 1200;
    pointer-events: none;
  }

  .toast-item {
    pointer-events: auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    min-width: 240px;
    max-width: 380px;
    padding: 10px 12px;
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-strong, #363C4A);
    border-inline-start: 3px solid var(--color-accent-info, #00B4D8);
    border-radius: var(--radius-sm, 4px);
    box-shadow: var(--shadow-depth-md);
    color: var(--text-primary, #F3F4F6);
    font-size: 12px;
    font-weight: 600;
  }

  .toast-item.success {
    border-inline-start-color: var(--color-accent-success, #00E599);
  }

  .toast-item.error {
    border-inline-start-color: var(--color-accent-danger, #EF4444);
  }

  .toast-message {
    line-height: 1.35;
  }

  .toast-dismiss {
    background: transparent;
    border: none;
    color: var(--text-secondary, #9CA3AF);
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 3px;
    border-radius: var(--radius-xs, 3px);
    flex-shrink: 0;
  }

  .toast-dismiss:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-elevated, #262B36);
  }
</style>
