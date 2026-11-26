<script lang="ts">
  import { onDestroy } from 'svelte';
  import type {
    ChannelId,
    SystemStatus,
    ActiveStream,
    ChannelMeter,
    Preset,
    EqConfig,
  } from '../types';
  import { CHANNELS } from './theme';
  import {
    Volume2,
    VolumeX,
    SlidersHorizontal,
    Gamepad2,
    MessageSquare,
    Music,
    Headphones,
    Mic,
    Radio,
    GripVertical,
    ShieldCheck,
  } from '@lucide/svelte';
  import { t, locale } from './i18n';
  import CustomSelect from './CustomSelect.svelte';
  import SonarFader from './SonarFader.svelte';
  import SonarSlider from './SonarSlider.svelte';
  import MiniEqPreview from './MiniEqPreview.svelte';

  export let status: SystemStatus;
  export let allPresets: Preset[] = [];
  export let streamerMode: boolean = false;
  export let micMonitorEnabled: boolean = false;
  export let micMonitorVolume: number = 50;
  export let meters: Record<ChannelId, ChannelMeter> | undefined = undefined;
  export let onSetVolume: (channel: ChannelId, volume: number) => void;
  export let onSetMute: (channel: ChannelId, muted: boolean) => void;
  export let onSetChatMix: (value: number) => void;
  export let onRouteApp: (binary: string, target: ChannelId) => void;
  export let onOpenPresetBrowser: (channel: ChannelId) => void;
  export let onSetDevice: (type: 'sink' | 'source', deviceName: string) => void;
  export let onSetMicMonitor: ((enabled: boolean, volume: number) => void) | undefined = undefined;
  export let onSetAppVolume: ((binary: string, volume: number) => void) | undefined = undefined;
  export let onSetAppMute: ((binary: string, muted: boolean) => void) | undefined = undefined;
  export let onSetPersonalMix: ((channel: ChannelId, enabled: boolean) => void) | undefined = undefined;
  export let onSetStreamMix: ((channel: ChannelId, enabled: boolean) => void) | undefined = undefined;
  export let onDragStateChange: ((dragging: boolean) => void) | undefined = undefined;

  interface GroupedApp {
    groupKey: string;
    routeKey: string;
    displayName: string;
    channel: ChannelId;
    streamCount: number;
  }

  // Stable popover keyed by normalized app key (NEVER ephemeral stream.id!)
  let openAppPopoverKey: string | null = null;
  let popoverPos = { top: 0, left: 0 };

  // Throttled app volume IPC
  let appVolThrottleTimer: ReturnType<typeof setTimeout> | null = null;
  let lastAppVolEmitAt = 0;

  function scheduleAppVolume(routeKey: string, vol: number, immediate = false) {
    const now = Date.now();
    if (immediate || now - lastAppVolEmitAt >= 40) {
      if (appVolThrottleTimer) {
        clearTimeout(appVolThrottleTimer);
        appVolThrottleTimer = null;
      }
      lastAppVolEmitAt = now;
      onSetAppVolume?.(routeKey, vol);
    } else if (!appVolThrottleTimer) {
      appVolThrottleTimer = setTimeout(() => {
        appVolThrottleTimer = null;
        lastAppVolEmitAt = Date.now();
        onSetAppVolume?.(routeKey, vol);
      }, 40 - (now - lastAppVolEmitAt));
    }
  }

  function toggleAppPopover(groupKey: string, event: MouseEvent) {
    if (openAppPopoverKey === groupKey) {
      openAppPopoverKey = null;
      return;
    }
    const btn = event.currentTarget as HTMLElement;
    const rect = btn.getBoundingClientRect();
    const popW = 224;
    const popH = 152;
    let top = rect.bottom + 6;
    let left = Math.min(window.innerWidth - popW - 12, Math.max(12, rect.left - 70));
    if (top + popH > window.innerHeight - 12) {
      top = Math.max(12, rect.top - popH - 6);
    }
    popoverPos = { top, left };
    openAppPopoverKey = groupKey;
  }

  function closeAppPopover() {
    openAppPopoverKey = null;
  }

  function lookupCaseInsensitive<T>(map: Record<string, T> | undefined, key: string): T | undefined {
    if (!map) return undefined;
    if (key in map) return map[key];
    const lower = key.toLowerCase();
    for (const [k, v] of Object.entries(map)) {
      if (k.toLowerCase() === lower) return v;
    }
    return undefined;
  }

  function getAppVolume(routeKey: string): number {
    const mapped = lookupCaseInsensitive(status.config.app_volumes, routeKey);
    if (mapped !== undefined) return mapped;
    const rule = status.config.routing_rules?.find(
      (r) => r.binary_name.toLowerCase() === routeKey.toLowerCase()
    );
    return rule?.volume ?? 100;
  }

  function isAppMuted(routeKey: string): boolean {
    const mapped = lookupCaseInsensitive(status.config.app_muted, routeKey);
    if (mapped !== undefined) return mapped;
    return false;
  }

  function handleToggleAppMute(routeKey: string) {
    const nextMuted = !isAppMuted(routeKey);
    onSetAppMute?.(routeKey, nextMuted);
  }

  $: playbackDeviceOptions = (() => {
    const list = (status.devices || []).filter((d) => d.device_type.toLowerCase() === 'sink');
    const options = [
      { value: 'default', label: $t('mixer.default_sink') },
      ...list.map((d) => ({ value: d.name, label: d.description || d.name })),
    ];
    const pref = status.config.preferred_output_device;
    if (pref && pref !== 'default' && !list.some((d) => d.name === pref)) {
      options.push({
        value: pref,
        label: `${pref} (${$t('mixer.device_disconnected')})`,
      });
    }
    return options;
  })();

  $: micDeviceOptions = (() => {
    const list = (status.devices || []).filter((d) => d.device_type.toLowerCase() === 'source');
    const options = [
      { value: 'default', label: $t('mixer.default_source') },
      ...list.map((d) => ({ value: d.name, label: d.description || d.name })),
    ];
    const pref = status.config.preferred_input_device;
    if (pref && pref !== 'default' && !list.some((d) => d.name === pref)) {
      options.push({
        value: pref,
        label: `${pref} (${$t('mixer.device_disconnected')})`,
      });
    }
    return options;
  })();

  function getChannelEq(ch: ChannelId): EqConfig | undefined {
    const presetId = status.config.active_presets[ch];
    if (!presetId) return undefined;
    if (status.config.custom_presets && status.config.custom_presets[presetId]) {
      return status.config.custom_presets[presetId].eq;
    }
    const found = allPresets.find((p) => p.id.toLowerCase() === presetId.toLowerCase());
    return found?.eq;
  }

  function getPresetLabel(ch: ChannelId): string {
    const presetId = status.config.active_presets[ch];
    if (!presetId) return $t('common.flat');
    const custom = status.config.custom_presets?.[presetId];
    if (custom?.name) return custom.name;
    const found = allPresets.find((p) => p.id.toLowerCase() === presetId.toLowerCase());
    if (found?.name) return found.name;
    return presetId.replace(/^game_|^chat_|^media_|^aux_|^mic_/, '').replace(/_/g, ' ');
  }

  const channelList: ChannelId[] = ['master', 'game', 'chat', 'media', 'aux', 'mic'];
  const routableChannels: ChannelId[] = ['game', 'chat', 'media', 'aux'];
  const channelIcons: Record<ChannelId, any> = {
    master: SlidersHorizontal,
    game: Gamepad2,
    chat: MessageSquare,
    media: Music,
    aux: Headphones,
    mic: Mic,
  };

  function resolveStreamChannel(stream: ActiveStream): ChannelId {
    const raw = (stream.current_channel || '').toLowerCase();
    if (raw === 'game' || raw === 'chat' || raw === 'media' || raw === 'aux') {
      return raw as ChannelId;
    }

    const bin = (stream.binary_name || '').toLowerCase();
    const app = (stream.app_name || '').toLowerCase();
    const rule = (status.config.routing_rules || []).find(
      (r) => r.binary_name.toLowerCase() === bin || r.binary_name.toLowerCase() === app
    );
    if (rule) {
      const rc = (rule.target_channel || '').toLowerCase();
      if (rc === 'game' || rc === 'chat' || rc === 'media' || rc === 'aux') {
        return rc as ChannelId;
      }
    }

    const combined = `${bin} ${app}`;
    if (
      /discord|vesktop|webcord|teamspeak|ts3|mumble|slack|zoom|telegram|signal|element|skype|webrtc/i.test(
        combined
      )
    ) {
      return 'chat';
    }
    if (
      /spotify|vlc|mpv|firefox|chrom|brave|opera|vivaldi|zen|edge|cider|rhythmbox|amberol|elisa|audacious|totem|celluloid|kodi|plex/i.test(
        combined
      )
    ) {
      return 'media';
    }
    if (
      /steam|wine|proton|gamescope|lutris|heroic|prism|minecraft|java|cs2|dota|apex|overwatch|elden|cyberpunk|baldurs|hl2|unreal|unity|godot/i.test(
        combined
      )
    ) {
      return 'game';
    }
    return 'aux';
  }

  function normalizeStreamApp(stream: ActiveStream): {
    groupKey: string;
    routeKey: string;
    displayName: string;
  } {
    const rawBin = (stream.binary_name || '').trim();
    const rawApp = (stream.app_name || '').trim();
    const binClean = rawBin && rawBin.toLowerCase() !== 'unknown' ? rawBin : '';
    const appClean = rawApp && rawApp.toLowerCase() !== 'unknown' ? rawApp : '';

    const isWebRtcDiscord =
      /webrtc\s*voiceengine/i.test(appClean) ||
      /webrtc\s*voiceengine/i.test(binClean) ||
      /^discord$/i.test(binClean) ||
      /^discord$/i.test(appClean);

    if (isWebRtcDiscord) {
      const routeKey = binClean && !/webrtc/i.test(binClean) ? binClean : 'Discord';
      return {
        groupKey: 'discord',
        routeKey,
        displayName: 'Discord',
      };
    }

    const routeKey = binClean || appClean || 'Audio';
    const rawDisplay = appClean || binClean || $t('common.app_fallback');
    const displayName =
      rawDisplay.length > 0 ? rawDisplay.charAt(0).toUpperCase() + rawDisplay.slice(1) : rawDisplay;

    return {
      groupKey: routeKey.toLowerCase(),
      routeKey,
      displayName,
    };
  }

  // Group streams cleanly per routable channel (1 chip per app, with streamCount badge)
  $: groupedByChannel = (() => {
    const result: Record<ChannelId, GroupedApp[]> = {
      master: [],
      game: [],
      chat: [],
      media: [],
      aux: [],
      mic: [],
    };
    const seen = new Map<string, GroupedApp>();
    for (const stream of status.streams || []) {
      const ch = resolveStreamChannel(stream);
      const { groupKey, routeKey, displayName } = normalizeStreamApp(stream);
      const mapKey = `${ch}::${groupKey}`;
      const existing = seen.get(mapKey);
      if (existing) {
        existing.streamCount += 1;
      } else {
        const entry: GroupedApp = {
          groupKey,
          routeKey,
          displayName,
          channel: ch,
          streamCount: 1,
        };
        seen.set(mapKey, entry);
        result[ch].push(entry);
      }
    }
    return result;
  })();

  $: allGroupedApps = [
    ...groupedByChannel.game,
    ...groupedByChannel.chat,
    ...groupedByChannel.media,
    ...groupedByChannel.aux,
  ];

  $: activePopoverApp =
    openAppPopoverKey !== null
      ? allGroupedApps.find((g) => g.groupKey === openAppPopoverKey) || null
      : null;

  // Smooth rAF-throttled Pointer-Event Drag-and-Drop for WebKitGTK
  interface DraggingApp {
    routeKey: string;
    displayName: string;
    fromChannel: ChannelId;
    x: number;
    y: number;
  }

  let pendingDrag: {
    routeKey: string;
    displayName: string;
    fromChannel: ChannelId;
    startX: number;
    startY: number;
  } | null = null;

  let draggingApp: DraggingApp | null = null;
  let dragOverChannel: ChannelId | null = null;
  let dragRafId: number | null = null;
  let latestPointerCoords: { x: number; y: number } | null = null;

  function handleChipPointerDown(e: PointerEvent, app: GroupedApp) {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, input, .app-vol-popover')) {
      return;
    }
    pendingDrag = {
      routeKey: app.routeKey,
      displayName: app.displayName,
      fromChannel: app.channel,
      startX: e.clientX,
      startY: e.clientY,
    };
  }

  function processDragFrame() {
    dragRafId = null;
    if (!latestPointerCoords || !draggingApp) return;
    const { x, y } = latestPointerCoords;
    draggingApp = { ...draggingApp, x, y };

    const el = document.elementFromPoint(x, y);
    const dropZone = el?.closest('[data-channel-drop]') as HTMLElement | null;
    const dropChannel = dropZone?.getAttribute('data-channel-drop') as ChannelId | null;

    if (
      dropChannel === 'game' ||
      dropChannel === 'chat' ||
      dropChannel === 'media' ||
      dropChannel === 'aux'
    ) {
      dragOverChannel = dropChannel;
    } else {
      dragOverChannel = null;
    }
  }

  function handleWindowPointerMove(e: PointerEvent) {
    if (!pendingDrag && !draggingApp) return;

    if (pendingDrag && !draggingApp) {
      const dist = Math.hypot(e.clientX - pendingDrag.startX, e.clientY - pendingDrag.startY);
      if (dist > 5) {
        draggingApp = {
          routeKey: pendingDrag.routeKey,
          displayName: pendingDrag.displayName,
          fromChannel: pendingDrag.fromChannel,
          x: e.clientX,
          y: e.clientY,
        };
        openAppPopoverKey = null;
        onDragStateChange?.(true);
      }
    }

    if (draggingApp) {
      e.preventDefault();
      latestPointerCoords = { x: e.clientX, y: e.clientY };
      if (dragRafId === null) {
        dragRafId = requestAnimationFrame(processDragFrame);
      }
    }
  }

  function handleWindowPointerUp() {
    if (dragRafId !== null) {
      cancelAnimationFrame(dragRafId);
      dragRafId = null;
    }
    if (draggingApp) {
      if (dragOverChannel && dragOverChannel !== draggingApp.fromChannel) {
        onRouteApp(draggingApp.routeKey, dragOverChannel);
      }
      onDragStateChange?.(false);
    }
    pendingDrag = null;
    draggingApp = null;
    dragOverChannel = null;
    latestPointerCoords = null;
  }

  onDestroy(() => {
    if (dragRafId !== null) cancelAnimationFrame(dragRafId);
    if (appVolThrottleTimer) clearTimeout(appVolThrottleTimer);
  });

  $: dirArrow = $locale === 'ar' ? '←' : '→';
  $: dragGhostAccent = draggingApp
    ? CHANNELS[dragOverChannel || draggingApp.fromChannel]?.defaultColor || '#E5E7EB'
    : '#E5E7EB';
</script>

<svelte:window
  on:pointermove={handleWindowPointerMove}
  on:pointerup={handleWindowPointerUp}
  on:pointercancel={handleWindowPointerUp}
  on:click={closeAppPopover}
  on:keydown={(e) => e.key === 'Escape' && closeAppPopover()}
/>

<div class="mixer-view" class:is-dragging-app={draggingApp !== null}>
  <div class="channel-strips">
    {#each channelList as ch}
      {@const info = CHANNELS[ch]}
      {@const chLabel = $t(`channels.${ch}`)}
      {@const vol = status.config.volumes[ch] ?? 100}
      {@const isMuted = status.config.muted[ch] ?? false}
      {@const presetLabel = getPresetLabel(ch)}
      {@const isRoutable = ch === 'game' || ch === 'chat' || ch === 'media' || ch === 'aux'}
      {@const apps = isRoutable ? groupedByChannel[ch] : []}

      <div
        class="strip"
        style="--ch-color: {info.defaultColor};"
        data-channel-drop={isRoutable ? ch : undefined}
        class:drag-over={dragOverChannel === ch}
        class:is-dimmed={draggingApp !== null && dragOverChannel !== ch && !isRoutable}
        class:is-eligible={draggingApp !== null && isRoutable}
        role="region"
        aria-label={$t('mixer.channel_strip_aria', { channel: chLabel })}
      >
        <div class="strip-top-bar" style="background-color: {info.defaultColor};"></div>

        <div class="strip-header">
          <svelte:component this={channelIcons[ch]} size={14} color={info.defaultColor} aria-hidden="true" />
          <span class="channel-name">{chLabel}</span>
        </div>

        {#if ch === 'master'}
          <!-- Master Strip: Output Device Selector + True-Peak Limiter Badge (NO fake FLAT EQ!) -->
          <div class="master-top-controls">
            <CustomSelect
              size="sm"
              accentColor={info.defaultColor}
              ariaLabel={$t('mixer.playback_select_aria')}
              value={status.config.preferred_output_device || 'default'}
              options={playbackDeviceOptions}
              dropdownMinWidth="240px"
              onChange={(val) => onSetDevice('sink', val)}
            />
            <div class="limiter-status-pill" title={$t('settings.limiter_desc')}>
              <ShieldCheck size={12} color="var(--color-accent-success)" aria-hidden="true" />
              <span class="limiter-label">{$t('settings.mandatory_active')}</span>
            </div>
          </div>
        {:else}
          <button
            type="button"
            class="preset-btn"
            aria-label={$t('mixer.preset_aria', { preset: presetLabel })}
            title={presetLabel}
            on:click={() => onOpenPresetBrowser(ch)}
          >
            {presetLabel}
          </button>

          <div class="mini-eq-wrap">
            <MiniEqPreview
              eqConfig={getChannelEq(ch)}
              accentColor={info.defaultColor}
              height={34}
            />
          </div>
        {/if}

        <div class="fader-container">
          <SonarFader
            value={vol}
            meter={meters?.[ch]}
            accentColor={info.defaultColor}
            disabled={isMuted}
            ariaLabel={$t('mixer.channel_vol_aria', { channel: chLabel })}
            onChange={(newVol) => onSetVolume(ch, newVol)}
            {onDragStateChange}
          />
        </div>

        <div class="strip-btn-row">
          <button
            type="button"
            class="mute-btn"
            class:muted={isMuted}
            aria-pressed={isMuted}
            on:click={() => onSetMute(ch, !isMuted)}
            aria-label={isMuted
              ? $t('mixer.unmute_ch', { channel: chLabel })
              : $t('mixer.mute_ch', { channel: chLabel })}
            title={isMuted ? $t('mixer.unmute') : $t('mixer.mute')}
          >
            {#if isMuted}
              <VolumeX size={15} aria-hidden="true" />
            {:else}
              <Volume2 size={15} aria-hidden="true" />
            {/if}
          </button>

          {#if ch === 'mic'}
            <button
              type="button"
              class="strip-monitor-btn"
              class:active={micMonitorEnabled}
              aria-pressed={micMonitorEnabled}
              on:click={() => onSetMicMonitor?.(!micMonitorEnabled, micMonitorVolume)}
              aria-label={micMonitorEnabled ? $t('mixer.disable_monitor') : $t('mixer.enable_monitor')}
              title={micMonitorEnabled ? $t('mixer.monitor_active') : $t('mixer.monitor_inactive')}
            >
              <Headphones size={15} aria-hidden="true" />
            </button>
          {/if}

          {#if streamerMode}
            <div class="streamer-bus-row">
              <button
                type="button"
                class="streamer-bus-btn personal"
                class:active={status.config.personal_mix?.[ch] ?? true}
                aria-pressed={status.config.personal_mix?.[ch] ?? true}
                on:click={() => onSetPersonalMix?.(ch, !(status.config.personal_mix?.[ch] ?? true))}
                title={$t('mixer.personal_mix')}
                aria-label="{$t('mixer.personal_mix')} ({chLabel})"
              >
                <Headphones size={13} aria-hidden="true" />
              </button>
              <button
                type="button"
                class="streamer-bus-btn stream"
                class:active={status.config.stream_mix?.[ch] ?? true}
                aria-pressed={status.config.stream_mix?.[ch] ?? true}
                on:click={() => onSetStreamMix?.(ch, !(status.config.stream_mix?.[ch] ?? true))}
                title={$t('mixer.stream_mix')}
                aria-label="{$t('mixer.stream_mix')} ({chLabel})"
              >
                <Radio size={13} aria-hidden="true" />
              </button>
            </div>
          {/if}
        </div>

        {#if isRoutable}
          <div class="apps-box">
            <div class="apps-box-header">
              <span class="apps-box-title">{$t('mixer.routed_apps')}</span>
              <span class="apps-count numeric-ltr" dir="ltr">{apps.length}</span>
            </div>

            {#each apps as app (app.groupKey)}
              {@const appVol = getAppVolume(app.routeKey)}
              {@const muted = isAppMuted(app.routeKey)}
              <!-- svelte-ignore a11y-no-static-element-interactions -->
              <div
                class="app-chip"
                class:is-being-dragged={draggingApp && draggingApp.routeKey === app.routeKey}
                class:is-popover-open={openAppPopoverKey === app.groupKey}
                aria-label={$t('mixer.route_app_aria', { name: app.displayName })}
                on:pointerdown={(e) => handleChipPointerDown(e, app)}
              >
                <span class="chip-drag-handle" title={$t('mixer.drag_hint')} aria-hidden="true">
                  <GripVertical size={11} />
                </span>
                <span class="chip-color" style="background: {info.defaultColor};" aria-hidden="true"></span>
                <span class="chip-name" title={app.displayName}>{app.displayName}</span>

                {#if app.streamCount > 1}
                  <span class="chip-stream-count numeric-ltr" dir="ltr">×{app.streamCount}</span>
                {/if}

                <button
                  type="button"
                  class="chip-mute-btn"
                  class:muted
                  aria-pressed={muted}
                  title={muted
                    ? $t('mixer.unmute_app', { name: app.displayName })
                    : $t('mixer.mute_app', { name: app.displayName })}
                  aria-label={muted
                    ? $t('mixer.unmute_app', { name: app.displayName })
                    : $t('mixer.mute_app', { name: app.displayName })}
                  on:click|stopPropagation={() => handleToggleAppMute(app.routeKey)}
                >
                  {#if muted}
                    <VolumeX size={12} aria-hidden="true" />
                  {:else}
                    <Volume2 size={12} aria-hidden="true" />
                  {/if}
                </button>

                <button
                  type="button"
                  class="chip-vol-badge numeric-ltr"
                  dir="ltr"
                  title={$t('mixer.app_volume_title', { name: app.displayName, vol: appVol })}
                  aria-label={$t('mixer.app_volume_title', { name: app.displayName, vol: appVol })}
                  on:click|stopPropagation={(e) => toggleAppPopover(app.groupKey, e)}
                >
                  {appVol}%
                </button>
              </div>
            {/each}

            {#if apps.length === 0}
              <div class="empty-drop-hint" class:highlight={dragOverChannel === ch}>
                {draggingApp ? $t('mixer.drop_here') : $t('mixer.no_apps')}
              </div>
            {/if}
          </div>
        {:else if ch === 'master'}
          <div class="apps-box bus-info-well">
            <span class="bus-info-title">{$t('mixer.master_bus_title')}</span>
            <span class="bus-info-desc">{$t('mixer.master_bus_desc')}</span>
          </div>
        {:else if ch === 'mic'}
          <div class="apps-box mic-device-well">
            <span class="bus-info-title">{$t('mixer.microphone')}</span>
            <CustomSelect
              size="sm"
              accentColor={info.defaultColor}
              ariaLabel={$t('mixer.mic_select_aria')}
              value={status.config.preferred_input_device || 'default'}
              options={micDeviceOptions}
              dropdownAlign="end"
              dropdownMinWidth="240px"
              onChange={(val) => onSetDevice('source', val)}
            />
            <span class="bus-info-desc">{$t('mixer.mic_bus_desc')}</span>
          </div>
        {/if}
      </div>
    {/each}
  </div>

  <!-- Dual-Color Game <-> Chat ChatMix Balance Dock -->
  <div class="chatmix-dock-card">
    <div class="chatmix-header">
      <div class="chatmix-side game">
        <Gamepad2 size={16} color="var(--color-channel-game, #00E599)" aria-hidden="true" />
        <span class="side-title">{$t('mixer.game')}</span>
        <span class="side-pct numeric-ltr" dir="ltr">{100 - Math.max(0, status.config.chatmix)}%</span>
      </div>

      <div class="chatmix-center-badge">
        <span class="badge-text">
          {status.config.chatmix === 0
            ? $t('mixer.chatmix_balanced')
            : status.config.chatmix < 0
              ? $t('mixer.chatmix_game_favor')
              : $t('mixer.chatmix_chat_favor')}
        </span>
      </div>

      <div class="chatmix-side chat">
        <span class="side-pct numeric-ltr" dir="ltr">{100 + Math.min(0, status.config.chatmix)}%</span>
        <span class="side-title">{$t('mixer.chat')}</span>
        <MessageSquare size={16} color="var(--color-channel-chat, #00B4D8)" aria-hidden="true" />
      </div>
    </div>

    <SonarSlider
      value={status.config.chatmix}
      min={-100}
      max={100}
      step={1}
      centerDetent={true}
      defaultValue={0}
      ariaLabel={$t('mixer.chatmix')}
      accentColor="#E5E7EB"
      leftColor="#00E599"
      rightColor="#00B4D8"
      onChange={(v) => onSetChatMix(v)}
      {onDragStateChange}
    />
  </div>

  <!-- Floating Drag Ghost Pill (styled with target channel accent + RTL arrow) -->
  {#if draggingApp}
    <div
      class="drag-ghost-pill"
      style="left: {draggingApp.x + 14}px; top: {draggingApp.y - 18}px; border-color: {dragGhostAccent};"
      aria-hidden="true"
    >
      <span class="ghost-dot" style="background: {dragGhostAccent};"></span>
      <span class="ghost-name">{draggingApp.displayName}</span>
      <span
        class="ghost-target-badge"
        style={dragOverChannel && dragOverChannel !== draggingApp.fromChannel
          ? `color: ${dragGhostAccent}; border-color: ${dragGhostAccent}; background: color-mix(in srgb, ${dragGhostAccent} 14%, transparent);`
          : ''}
      >
        {#if dragOverChannel}
          {dirArrow} {$t(`channels.${dragOverChannel}`)}
        {:else}
          {$t(`channels.${draggingApp.fromChannel}`)}
        {/if}
      </span>
    </div>
  {/if}

  <!-- Clean Dark App Volume / Mute / Quick Channel Move Popover -->
  {#if activePopoverApp}
    {@const popAccent = CHANNELS[activePopoverApp.channel]?.defaultColor || '#E5E7EB'}
    {@const popVol = getAppVolume(activePopoverApp.routeKey)}
    {@const popMuted = isAppMuted(activePopoverApp.routeKey)}
    <!-- svelte-ignore a11y-no-static-element-interactions -->
    <div
      class="app-vol-popover fixed-popover"
      style="top: {popoverPos.top}px; left: {popoverPos.left}px; --pop-accent: {popAccent};"
      role="dialog"
      tabindex="-1"
      aria-label={$t('mixer.app_volume')}
      on:click|stopPropagation
      on:pointerdown|stopPropagation
      on:keydown|stopPropagation
    >
      <div class="popover-header">
        <div class="popover-title-wrap">
          <span class="popover-dot" style="background: {popAccent};"></span>
          <span class="popover-title" title={activePopoverApp.displayName}>
            {activePopoverApp.displayName}
          </span>
        </div>
        <button
          type="button"
          class="popover-mute-btn"
          class:muted={popMuted}
          aria-pressed={popMuted}
          aria-label={popMuted
            ? $t('mixer.unmute_app', { name: activePopoverApp.displayName })
            : $t('mixer.mute_app', { name: activePopoverApp.displayName })}
          on:click={() => handleToggleAppMute(activePopoverApp.routeKey)}
        >
          {#if popMuted}
            <VolumeX size={13} aria-hidden="true" />
          {:else}
            <Volume2 size={13} aria-hidden="true" />
          {/if}
        </button>
      </div>

      <SonarSlider
        size="sm"
        label={$t('mixer.app_volume')}
        value={popVol}
        min={0}
        max={150}
        step={1}
        defaultValue={100}
        unit="%"
        accentColor={popAccent}
        onChange={(v) => scheduleAppVolume(activePopoverApp.routeKey, v, false)}
        onCommit={(v) => scheduleAppVolume(activePopoverApp.routeKey, v, true)}
        {onDragStateChange}
      />

      <div class="popover-move-section">
        <span class="popover-move-label">
          {$t('mixer.route_to_channel', { name: activePopoverApp.displayName })}
        </span>
        <div class="popover-move-grid">
          {#each routableChannels as targetCh}
            {@const targetColor = CHANNELS[targetCh].defaultColor}
            {@const isCurrent = activePopoverApp.channel === targetCh}
            <button
              type="button"
              class="popover-ch-btn"
              class:current={isCurrent}
              style="--btn-accent: {targetColor};"
              disabled={isCurrent}
              on:click={() => {
                onRouteApp(activePopoverApp.routeKey, targetCh);
                openAppPopoverKey = null;
              }}
            >
              {$t(`channels.${targetCh}`)}
            </button>
          {/each}
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .mixer-view {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--bg-app, #111317);
    padding: 14px 18px;
    gap: 12px;
    font-family: var(--font-sans);
    overflow-y: auto;
  }

  .mixer-view.is-dragging-app {
    user-select: none;
    cursor: grabbing;
  }

  .channel-strips {
    direction: ltr;
    display: grid;
    grid-template-columns: repeat(6, minmax(0, 1fr));
    gap: 10px;
    flex: 1;
    min-height: 430px;
  }

  .strip {
    position: relative;
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-md, 6px);
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 13px 10px 10px;
    transition: border-color var(--transition-fast), background-color var(--transition-fast), opacity var(--transition-fast);
  }

  .strip-top-bar {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 2px;
    border-radius: var(--radius-md, 6px) var(--radius-md, 6px) 0 0;
  }

  .strip:hover {
    border-color: var(--border-strong, #363C4A);
  }

  .strip.is-dimmed {
    opacity: 0.45;
  }

  .strip.is-eligible {
    border-style: dashed;
    border-color: var(--border-strong, #363C4A);
  }

  .strip.drag-over {
    border-style: solid;
    border-color: var(--ch-color, #00E599);
    background: var(--bg-well, #20242D);
  }

  .strip-header {
    display: flex;
    align-items: center;
    gap: 7px;
    margin-bottom: 10px;
  }

  .channel-name {
    font-size: 11px;
    font-weight: 800;
    letter-spacing: 0.6px;
    color: var(--text-primary, #F3F4F6);
    text-transform: uppercase;
  }

  .master-top-controls {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 10px;
  }

  .limiter-status-pill {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    width: 100%;
    height: 28px;
    padding: 0 7px;
    background: var(--bg-app, #111317);
    border: 1px solid rgba(0, 229, 153, 0.3);
    border-radius: var(--radius-sm, 4px);
    color: var(--color-accent-success, #00E599);
  }

  .limiter-label {
    font-size: 9.5px;
    font-weight: 700;
    font-family: var(--font-mono);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .preset-btn {
    width: 100%;
    height: 30px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    color: var(--text-primary, #F3F4F6);
    font-size: 10.5px;
    font-weight: 700;
    font-family: var(--font-sans);
    padding: 0 8px;
    border-radius: var(--radius-sm, 4px);
    cursor: pointer;
    margin-bottom: 8px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .preset-btn:hover {
    background: var(--bg-elevated, #262B36);
    border-color: var(--ch-color, #363C4A);
  }

  .mini-eq-wrap {
    width: 100%;
    margin-bottom: 8px;
  }

  .fader-container {
    direction: ltr;
    position: relative;
    width: 100%;
    display: flex;
    justify-content: center;
    align-items: center;
    margin-bottom: 8px;
  }

  .strip-btn-row {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    margin-bottom: 10px;
    flex-wrap: wrap;
  }

  .mute-btn,
  .strip-monitor-btn {
    width: 36px;
    height: 34px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    color: var(--text-secondary, #9CA3AF);
    display: flex;
    justify-content: center;
    align-items: center;
    border-radius: var(--radius-sm, 4px);
    cursor: pointer;
    transition: background-color var(--transition-fast), color var(--transition-fast), border-color var(--transition-fast);
  }

  .mute-btn:hover,
  .strip-monitor-btn:hover {
    background: var(--bg-elevated, #262B36);
    color: var(--text-primary, #F3F4F6);
    border-color: var(--border-strong, #363C4A);
  }

  .mute-btn.muted {
    background: var(--color-accent-danger-subtle);
    border-color: var(--color-accent-danger, #EF4444);
    color: var(--color-accent-danger, #EF4444);
  }

  .strip-monitor-btn.active {
    background: var(--color-accent-brand-subtle);
    border-color: var(--color-channel-mic, #FF5200);
    color: var(--color-channel-mic, #FF5200);
  }

  .streamer-bus-row {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .streamer-bus-btn {
    width: 28px;
    height: 28px;
    border-radius: var(--radius-sm, 4px);
    border: 1px solid var(--border-subtle, #272B35);
    background: var(--bg-well, #20242D);
    color: var(--text-muted, #7C8594);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: color var(--transition-fast), border-color var(--transition-fast), background-color var(--transition-fast);
  }

  .streamer-bus-btn:hover {
    border-color: var(--border-strong, #363C4A);
    color: var(--text-primary, #F3F4F6);
  }

  .streamer-bus-btn.personal.active {
    background: var(--color-accent-info-subtle);
    color: var(--color-channel-chat, #00B4D8);
    border-color: var(--color-channel-chat, #00B4D8);
  }

  .streamer-bus-btn.stream.active {
    background: var(--color-accent-brand-subtle);
    color: var(--color-accent-brand, #FF5200);
    border-color: var(--color-accent-brand, #FF5200);
  }

  .apps-box {
    width: 100%;
    flex: 1;
    background: var(--bg-app, #111317);
    border: 1px solid var(--border-subtle, #272B35);
    padding: 7px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    overflow-y: auto;
    border-radius: var(--radius-sm, 4px);
    min-height: 112px;
  }

  .apps-box-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 2px 3px 4px;
    border-bottom: 1px solid var(--border-subtle, #272B35);
    margin-bottom: 2px;
  }

  .apps-box-title {
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.5px;
    color: var(--text-secondary, #9CA3AF);
    text-transform: uppercase;
  }

  .apps-count {
    font-size: 10px;
    font-weight: 700;
    color: var(--text-secondary, #9CA3AF);
  }

  .bus-info-well {
    align-items: center;
    justify-content: center;
    text-align: center;
    padding: 12px 10px;
    gap: 6px;
  }

  .mic-device-well {
    justify-content: flex-start;
    padding: 9px 8px;
    gap: 7px;
    overflow: visible;
  }

  .bus-info-title {
    font-size: 9.5px;
    font-weight: 800;
    letter-spacing: 0.5px;
    color: var(--text-secondary, #9CA3AF);
    text-transform: uppercase;
  }

  .bus-info-desc {
    font-size: 10.5px;
    color: var(--text-muted, #7C8594);
    line-height: 1.4;
  }

  .empty-drop-hint {
    padding: 14px 6px;
    border: 1px dashed var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    font-size: 10px;
    font-weight: 700;
    color: var(--text-muted, #7C8594);
    text-align: center;
    letter-spacing: 0.4px;
    margin-top: 4px;
    transition: border-color var(--transition-fast), color var(--transition-fast), background-color var(--transition-fast);
  }

  .empty-drop-hint.highlight {
    border-color: var(--ch-color, #00E599);
    color: var(--text-primary, #F3F4F6);
    background: color-mix(in srgb, var(--ch-color, #00E599) 10%, transparent);
  }

  .app-chip {
    display: flex;
    align-items: center;
    gap: 5px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    padding: 5px 6px;
    border-radius: var(--radius-sm, 4px);
    font-size: 11px;
    font-weight: 600;
    color: var(--text-primary, #F3F4F6);
    cursor: grab;
    user-select: none;
    touch-action: none;
    transition: border-color var(--transition-fast), background-color var(--transition-fast), opacity var(--transition-fast);
  }

  .app-chip:hover,
  .app-chip.is-popover-open {
    border-color: var(--ch-color, #363C4A);
    background: var(--bg-elevated, #262B36);
  }

  .app-chip.is-being-dragged {
    opacity: 0.35;
    border-style: dashed;
  }

  .chip-drag-handle {
    display: flex;
    align-items: center;
    color: var(--text-muted, #7C8594);
    flex-shrink: 0;
  }

  .chip-color {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    flex-shrink: 0;
  }

  .chip-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
  }

  .chip-stream-count {
    font-size: 9.5px;
    font-weight: 700;
    color: var(--text-secondary, #9CA3AF);
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-xs, 3px);
    padding: 0 4px;
    flex-shrink: 0;
  }

  .chip-mute-btn {
    background: transparent;
    border: none;
    color: var(--text-secondary, #9CA3AF);
    cursor: pointer;
    padding: 3px;
    border-radius: var(--radius-xs, 3px);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    transition: color var(--transition-fast), background-color var(--transition-fast);
  }

  .chip-mute-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-panel, #181B21);
  }

  .chip-mute-btn.muted {
    color: var(--color-accent-danger, #EF4444);
  }

  .chip-vol-badge {
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-xs, 3px);
    padding: 2px 5px;
    font-size: 10px;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
    cursor: pointer;
    flex-shrink: 0;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .chip-vol-badge:hover {
    background: var(--bg-elevated, #262B36);
    border-color: var(--ch-color, #363C4A);
  }

  /* App Popover */
  .app-vol-popover.fixed-popover {
    position: fixed;
    width: 224px;
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--pop-accent, #363C4A);
    border-radius: var(--radius-md, 6px);
    padding: 12px;
    box-shadow: var(--shadow-depth-lg);
    z-index: 1000;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .popover-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }

  .popover-title-wrap {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .popover-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex-shrink: 0;
  }

  .popover-title {
    font-size: 12px;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .popover-mute-btn {
    width: 26px;
    height: 26px;
    border-radius: var(--radius-xs, 3px);
    border: 1px solid var(--border-subtle, #272B35);
    background: var(--bg-well, #20242D);
    color: var(--text-secondary, #9CA3AF);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    flex-shrink: 0;
  }

  .popover-mute-btn.muted {
    background: var(--color-accent-danger-subtle);
    border-color: var(--color-accent-danger, #EF4444);
    color: var(--color-accent-danger, #EF4444);
  }

  .popover-move-section {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-top: 8px;
    border-top: 1px solid var(--border-subtle, #272B35);
  }

  .popover-move-label {
    font-size: 10px;
    font-weight: 700;
    color: var(--text-secondary, #9CA3AF);
    text-transform: uppercase;
    letter-spacing: 0.4px;
  }

  .popover-move-grid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 4px;
  }

  .popover-ch-btn {
    height: 26px;
    padding: 0 4px;
    border-radius: var(--radius-xs, 3px);
    border: 1px solid var(--border-subtle, #272B35);
    background: var(--bg-well, #20242D);
    color: var(--text-secondary, #9CA3AF);
    font-size: 9.5px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    transition: color var(--transition-fast), border-color var(--transition-fast), background-color var(--transition-fast);
  }

  .popover-ch-btn:hover:not(:disabled) {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--btn-accent);
    background: var(--bg-elevated, #262B36);
  }

  .popover-ch-btn.current {
    color: var(--btn-accent);
    border-color: var(--btn-accent);
    background: color-mix(in srgb, var(--btn-accent) 14%, transparent);
    cursor: default;
  }

  /* Floating Drag Ghost */
  .drag-ghost-pill {
    position: fixed;
    pointer-events: none;
    z-index: 9999;
    display: flex;
    align-items: center;
    gap: 8px;
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-strong, #363C4A);
    border-radius: var(--radius-sm, 4px);
    padding: 6px 10px;
    box-shadow: var(--shadow-depth-lg);
    font-family: var(--font-sans);
  }

  .ghost-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }

  .ghost-name {
    font-size: 11.5px;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
  }

  .ghost-target-badge {
    font-size: 10px;
    font-weight: 800;
    font-family: var(--font-mono);
    padding: 2px 6px;
    border-radius: var(--radius-xs, 3px);
    background: var(--bg-well, #20242D);
    color: var(--text-secondary, #9CA3AF);
    border: 1px solid var(--border-strong, #363C4A);
  }

  /* Dual-Color ChatMix Dock */
  .chatmix-dock-card {
    direction: ltr;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--bg-panel, #181B21);
    padding: 12px 20px;
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-md, 6px);
    flex-shrink: 0;
  }

  .chatmix-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .chatmix-side {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .side-title {
    font-size: 12px;
    font-weight: 800;
    text-transform: uppercase;
    letter-spacing: 0.5px;
  }

  .chatmix-side.game .side-title {
    color: var(--color-channel-game, #00E599);
  }

  .chatmix-side.chat .side-title {
    color: var(--color-channel-chat, #00B4D8);
  }

  .side-pct {
    font-size: 12px;
    font-weight: 700;
    color: var(--text-secondary, #9CA3AF);
  }

  .chatmix-center-badge {
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    padding: 3px 10px;
  }

  .badge-text {
    font-size: 10.5px;
    font-weight: 700;
    color: var(--text-secondary, #9CA3AF);
    letter-spacing: 0.4px;
    text-transform: uppercase;
  }
</style>
