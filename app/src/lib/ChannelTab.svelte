<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { ChannelId, Preset, ChannelMeter } from '../types';
  import { CHANNELS } from './theme';
  import EqGraph from './EqGraph.svelte';
  import SonarSlider from './SonarSlider.svelte';
  import {
    Search,
    Sliders,
    Sparkles,
    Volume2,
    BookmarkPlus,
    RotateCcw,
    Star,
    Waves,
  } from '@lucide/svelte';
  import { t } from './i18n';

  export let channel: ChannelId;
  export let currentPreset: Preset;
  export let allPresets: Preset[];
  export let builtinPresets: Preset[] = [];
  export let favoritePresetIds: string[] = [];
  export let meter: ChannelMeter | undefined = undefined;
  export let onApplyPreset: (preset: Preset) => void;
  export let onSelectPreset: ((preset: Preset) => void) | undefined = undefined;
  export let onResetPreset: ((channel: ChannelId, presetId: string) => void) | undefined = undefined;
  export let onToggleFavorite: ((channel: ChannelId, presetId: string) => void) | undefined = undefined;
  export let onOpenBrowser: () => void;
  export let onSaveCustomPreset: ((channel: ChannelId, preset: Preset) => void) | undefined = undefined;
  export let onDragStateChange: ((dragging: boolean) => void) | undefined = undefined;

  $: info = CHANNELS[channel];

  let isSavingCustom = false;
  let customPresetName = '';
  let customNameInputEl: HTMLInputElement | null = null;

  let localPreset: Preset = clonePreset(currentPreset);
  let lastIncomingPresetId = currentPreset?.id || '';
  let lastLocalEditAt = 0;
  let saveThrottleTimer: ReturnType<typeof setTimeout> | null = null;
  let lastSaveAt = 0;

  function clonePreset(p: Preset): Preset {
    const copy: Preset = JSON.parse(JSON.stringify(p));
    if (!copy.spatial) {
      copy.spatial = { enabled: false, immersion_pct: 50, distance_pct: 50 };
    } else if (copy.spatial.distance_pct === undefined) {
      copy.spatial.distance_pct = 50;
    }
    if (!copy.smart_volume) {
      copy.smart_volume = { enabled: false, mode: 'balanced' };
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

  $: factoryPreset = builtinPresets.find((bp) => bp.id === localPreset.id);
  $: isModified = Boolean(
    factoryPreset &&
      (JSON.stringify(localPreset.eq) !== JSON.stringify(factoryPreset.eq) ||
        JSON.stringify(localPreset.spatial) !== JSON.stringify(clonePreset(factoryPreset).spatial) ||
        JSON.stringify(localPreset.smart_volume) !==
          JSON.stringify(clonePreset(factoryPreset).smart_volume) ||
        (channel === 'chat' &&
          JSON.stringify(localPreset.noise_canceller) !==
            JSON.stringify(clonePreset(factoryPreset).noise_canceller)))
  );

  $: isCurrentFavorite = favoritePresetIds.includes(localPreset.id);

  async function handleResetToFactory() {
    if (factoryPreset) {
      localPreset = clonePreset(factoryPreset);
      lastIncomingPresetId = factoryPreset.id;
    }
    if (onResetPreset) {
      onResetPreset(channel, localPreset.id);
    } else {
      try {
        await invoke('reset_preset', { channel, presetId: localPreset.id });
      } catch {
        if (factoryPreset) onApplyPreset(clonePreset(factoryPreset));
      }
    }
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
      onApplyPreset(clonePreset(localPreset));
    } else if (!saveThrottleTimer) {
      const remaining = 40 - (now - lastSaveAt);
      saveThrottleTimer = setTimeout(() => {
        saveThrottleTimer = null;
        lastSaveAt = Date.now();
        onApplyPreset(clonePreset(localPreset));
      }, remaining);
    }
  }

  onDestroy(() => {
    if (saveThrottleTimer) clearTimeout(saveThrottleTimer);
  });

  function handleToneChange(type: 'bass' | 'voice' | 'treble', val: number) {
    if (type === 'bass') localPreset.eq.bass_db = val;
    if (type === 'voice') localPreset.eq.voice_db = val;
    if (type === 'treble') localPreset.eq.treble_db = val;
    localPreset = { ...localPreset };
    scheduleSavePreset(false);
  }

  function handleChatNoiseAmount(val: number, immediate = false) {
    if (!localPreset.noise_canceller) {
      localPreset.noise_canceller = {
        enabled: val > 0,
        amount: val,
        vad_threshold: 0.35,
        background_suppression: true,
        impact_suppression: true,
        ambient_reduction: false,
      };
    } else {
      localPreset.noise_canceller.amount = val;
      localPreset.noise_canceller.enabled = val > 0;
    }
    localPreset = { ...localPreset };
    scheduleSavePreset(immediate);
  }

  function handleChatNoiseToggle(enabled: boolean) {
    if (!localPreset.noise_canceller) {
      localPreset.noise_canceller = {
        enabled,
        amount: enabled ? 60 : 0,
        vad_threshold: 0.35,
        background_suppression: true,
        impact_suppression: true,
        ambient_reduction: false,
      };
    } else {
      localPreset.noise_canceller.enabled = enabled;
      if (enabled && localPreset.noise_canceller.amount === 0) {
        localPreset.noise_canceller.amount = 60;
      }
    }
    localPreset = { ...localPreset };
    scheduleSavePreset(true);
  }

  function handleChatSubToggle(field: 'background_suppression' | 'impact_suppression', checked: boolean) {
    if (!localPreset.noise_canceller) return;
    localPreset.noise_canceller[field] = checked;
    localPreset = { ...localPreset };
    scheduleSavePreset(true);
  }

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
      description: $t('channel_tab.save_custom_desc'),
      category: 'custom',
      tags: [channel, 'custom'],
    };
    onSaveCustomPreset?.(channel, newPreset);
    isSavingCustom = false;
  }

  // Filter presets for this channel, putting favorited presets first
  $: categoryPresets = (() => {
    const filtered = allPresets.filter((p) => {
      if (p.category === channel) return true;
      if (p.category === 'custom') {
        if (p.tags?.includes('mic') || p.noise_gate) return false;
        if (p.tags && p.tags.some((tag) => ['game', 'chat', 'media', 'aux'].includes(tag))) {
          return p.tags.includes(channel);
        }
        return true;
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

  $: chatNoiseAmount = localPreset.noise_canceller?.amount ?? 0;
  $: chatNoiseEnabled = Boolean(localPreset.noise_canceller?.enabled && chatNoiseAmount > 0);
  $: hasTwoDspCards = channel === 'game' || channel === 'chat';
</script>

<div class="channel-view" style="--ch-accent: {info.defaultColor};">
  <!-- Preset Bar -->
  <div class="preset-bar">
    <div class="preset-info">
      <div class="preset-icon-badge">
        <Sliders size={18} color={info.defaultColor} aria-hidden="true" />
      </div>
      <div class="preset-titles">
        <div class="preset-title-row">
          <span class="preset-name">{localPreset.name}</span>
          <span class="preset-ch-tag">{$t(`channels.${channel}`)}</span>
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
              on:click={() => onToggleFavorite?.(channel, localPreset.id)}
            >
              <Star size={14} fill={isCurrentFavorite ? 'currentColor' : 'none'} aria-hidden="true" />
            </button>
          {/if}
        </div>
        <span class="preset-desc">{localPreset.description}</span>
      </div>
    </div>

    <div class="preset-actions-right">
      {#if isModified}
        <button
          type="button"
          class="reset-preset-btn"
          on:click={handleResetToFactory}
          title={$t('channel_tab.reset_preset_desc')}
        >
          <RotateCcw size={14} aria-hidden="true" />
          <span>{$t('channel_tab.reset_preset')}</span>
        </button>
      {/if}

      <button
        type="button"
        class="save-custom-btn"
        on:click={openSaveCustomModal}
        title={$t('channel_tab.save_custom_desc')}
      >
        <BookmarkPlus size={14} aria-hidden="true" />
        <span>{$t('channel_tab.save_custom')}</span>
      </button>

      <button
        type="button"
        class="browse-btn"
        aria-label={$t('channel_tab.browse_presets_aria', { channel: $t(`channels.${channel}`) })}
        on:click={onOpenBrowser}
      >
        <Search size={14} aria-hidden="true" />
        <span>{$t('channel_tab.browse_presets')}</span>
      </button>
    </div>
  </div>

  <!-- Quick-Select Preset Strip (Favorites first) -->
  <div class="favorites-strip">
    <span class="fav-label">{$t('channel_tab.favorites')}</span>
    <div class="fav-slots">
      {#each categoryPresets.slice(0, 8) as favPreset, idx}
        {@const isFav = favoritePresetIds.includes(favPreset.id)}
        <button
          type="button"
          class="fav-pill"
          class:active={favPreset.id === localPreset.id}
          aria-label={$t('channel_tab.select_favorite', { idx: idx + 1, name: favPreset.name })}
          on:click={() => {
            lastIncomingPresetId = favPreset.id;
            localPreset = clonePreset(favPreset);
            if (onSelectPreset) {
              onSelectPreset(favPreset);
            } else {
              onApplyPreset(favPreset);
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

  <!-- Main Content Grid -->
  <div class="cards-grid">
    <!-- Parametric EQ Card (single crisp channel-colored toggle switch, no duplicate bypass btn) -->
    <div class="card eq-card">
      <div class="card-header">
        <div class="card-title">
          <Sliders size={15} color={info.defaultColor} aria-hidden="true" />
          <span>{$t('channel_tab.parametric_eq')}</span>
        </div>
        <div class="card-actions">
          <span class="eq-state-pill" class:active={localPreset.eq.enabled}>
            {localPreset.eq.enabled ? $t('common.active') : $t('common.bypass')}
          </span>
          <label class="toggle-switch">
            <input
              type="checkbox"
              aria-label={$t('channel_tab.toggle_eq_aria')}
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
        accentColor={info.defaultColor}
        {onDragStateChange}
        onChange={(eq) => {
          localPreset.eq = eq;
          localPreset = { ...localPreset };
          scheduleSavePreset(false);
        }}
      />

      <!-- Quick Tone Macro Sliders -->
      <div class="quick-tone-row">
        <SonarSlider
          label={$t('channel_tab.bass_depth')}
          ariaLabel={$t('channel_tab.bass_aria')}
          value={localPreset.eq.bass_db}
          min={-12}
          max={12}
          step={0.5}
          unit="dB"
          centerDetent={true}
          defaultValue={0}
          accentColor={info.defaultColor}
          disabled={!localPreset.eq.enabled}
          onChange={(v) => handleToneChange('bass', v)}
          {onDragStateChange}
        />

        <SonarSlider
          label={$t('channel_tab.vocal_clarity')}
          ariaLabel={$t('channel_tab.voice_aria')}
          value={localPreset.eq.voice_db}
          min={-12}
          max={12}
          step={0.5}
          unit="dB"
          centerDetent={true}
          defaultValue={0}
          accentColor={info.defaultColor}
          disabled={!localPreset.eq.enabled}
          onChange={(v) => handleToneChange('voice', v)}
          {onDragStateChange}
        />

        <SonarSlider
          label={$t('channel_tab.crisp_air')}
          ariaLabel={$t('channel_tab.treble_aria')}
          value={localPreset.eq.treble_db}
          min={-12}
          max={12}
          step={0.5}
          unit="dB"
          centerDetent={true}
          defaultValue={0}
          accentColor={info.defaultColor}
          disabled={!localPreset.eq.enabled}
          onChange={(v) => handleToneChange('treble', v)}
          {onDragStateChange}
        />
      </div>
    </div>

    <!-- Bottom DSP Cards Row -->
    <div class="dsp-bottom-grid" class:two-col={hasTwoDspCards}>
      <!-- GAME: Spatial Audio (Performance <-> Immersion + Distance) -->
      {#if channel === 'game' && localPreset.spatial}
        <div class="card dsp-card">
          <div class="card-header">
            <div class="card-title">
              <Sparkles size={15} color={info.defaultColor} aria-hidden="true" />
              <span>{$t('channel_tab.spatial_audio')}</span>
            </div>
            <label class="toggle-switch">
              <input
                type="checkbox"
                aria-label={$t('channel_tab.toggle_spatial_aria')}
                bind:checked={localPreset.spatial.enabled}
                on:change={() => {
                  localPreset = { ...localPreset };
                  scheduleSavePreset(true);
                }}
              />
              <span class="toggle-slider"></span>
            </label>
          </div>
          <p class="card-info">{$t('channel_tab.spatial_audio_desc')}</p>

          <div class="spatial-controls">
            <div class="spatial-slider-block">
              <SonarSlider
                label={$t('channel_tab.immersion_distance')}
                value={localPreset.spatial.immersion_pct}
                min={0}
                max={100}
                step={1}
                defaultValue={50}
                unit="%"
                accentColor={info.defaultColor}
                disabled={!localPreset.spatial.enabled}
                onChange={(v) => {
                  if (localPreset.spatial) {
                    localPreset.spatial.immersion_pct = v;
                    localPreset = { ...localPreset };
                    scheduleSavePreset(false);
                  }
                }}
                {onDragStateChange}
              />
              <div class="slider-endpoints">
                <span>{$t('channel_tab.spatial_performance')}</span>
                <span>{$t('channel_tab.spatial_immersion')}</span>
              </div>
            </div>

            <div class="spatial-slider-block">
              <SonarSlider
                label={$t('channel_tab.spatial_distance')}
                value={localPreset.spatial.distance_pct ?? 50}
                min={0}
                max={100}
                step={1}
                defaultValue={50}
                unit="%"
                accentColor={info.defaultColor}
                disabled={!localPreset.spatial.enabled}
                onChange={(v) => {
                  if (localPreset.spatial) {
                    localPreset.spatial.distance_pct = v;
                    localPreset = { ...localPreset };
                    scheduleSavePreset(false);
                  }
                }}
                {onDragStateChange}
              />
              <div class="slider-endpoints numeric-ltr" dir="ltr">
                <span>0%</span>
                <span>100%</span>
              </div>
            </div>
          </div>
        </div>
      {/if}

      <!-- CHAT: Incoming AI Noise Cancellation (cleans teammates' noisy mics) -->
      {#if channel === 'chat' && localPreset.noise_canceller}
        <div class="card dsp-card">
          <div class="card-header">
            <div class="card-title">
              <Waves size={15} color={info.defaultColor} aria-hidden="true" />
              <span>{$t('channel_tab.chat_ai_title')}</span>
            </div>
            <div class="card-actions">
              <span class="dsp-telemetry-pill numeric-ltr" dir="ltr" class:active={chatNoiseEnabled}>
                {#if chatNoiseEnabled && meter?.ai_lsnr_db !== undefined}
                  LSNR {meter.ai_lsnr_db >= 0 ? '+' : ''}{meter.ai_lsnr_db.toFixed(1)} dB
                {:else if chatNoiseEnabled}
                  {chatNoiseAmount}%
                {:else}
                  {$t('channel_tab.off')}
                {/if}
              </span>
              <label class="toggle-switch">
                <input
                  type="checkbox"
                  aria-label={$t('channel_tab.chat_ai_title')}
                  checked={localPreset.noise_canceller.enabled}
                  on:change={(e) => handleChatNoiseToggle(e.currentTarget.checked)}
                />
                <span class="toggle-slider"></span>
              </label>
            </div>
          </div>

          <p class="card-info">{$t('channel_tab.chat_ai_desc')}</p>

          <div class="ai-quick-pills">
            {#each [
              { val: 0, key: 'mic.ai_off' },
              { val: 40, key: 'mic.ai_light' },
              { val: 70, key: 'mic.ai_studio' },
              { val: 90, key: 'mic.ai_voice_only' },
            ] as opt}
              <button
                type="button"
                class="pill-btn compact"
                class:active={chatNoiseAmount === opt.val}
                on:click={() => handleChatNoiseAmount(opt.val, true)}
              >
                {$t(opt.key)}
              </button>
            {/each}
          </div>

          <div class="ai-slider-wrap">
            <SonarSlider
              label={$t('channel_tab.suppression')}
              ariaLabel={$t('channel_tab.suppression_aria')}
              value={chatNoiseAmount}
              min={0}
              max={100}
              step={1}
              defaultValue={0}
              unit="%"
              accentColor={info.defaultColor}
              zoneStart={70}
              zoneEnd={100}
              zoneColor="rgba(0, 180, 216, 0.24)"
              onChange={(v) => handleChatNoiseAmount(v, false)}
              onCommit={(v) => handleChatNoiseAmount(v, true)}
              {onDragStateChange}
            />
          </div>

          <div class="sub-toggles-row" class:disabled={!chatNoiseEnabled}>
            <button
              type="button"
              class="sub-toggle-chip"
              class:active={localPreset.noise_canceller.background_suppression ?? true}
              aria-pressed={localPreset.noise_canceller.background_suppression ?? true}
              disabled={!chatNoiseEnabled}
              on:click={() =>
                handleChatSubToggle(
                  'background_suppression',
                  !(localPreset.noise_canceller?.background_suppression ?? true)
                )}
            >
              <span class="chip-dot" aria-hidden="true"></span>
              <span>{$t('mic.bg_suppression')}</span>
            </button>

            <button
              type="button"
              class="sub-toggle-chip"
              class:active={localPreset.noise_canceller.impact_suppression ?? true}
              aria-pressed={localPreset.noise_canceller.impact_suppression ?? true}
              disabled={!chatNoiseEnabled}
              on:click={() =>
                handleChatSubToggle(
                  'impact_suppression',
                  !(localPreset.noise_canceller?.impact_suppression ?? true)
                )}
            >
              <span class="chip-dot" aria-hidden="true"></span>
              <span>{$t('mic.impact_suppression')}</span>
            </button>
          </div>
        </div>
      {/if}

      <!-- ALL CHANNELS (Game, Chat, Media, Aux): Smart Volume -->
      {#if localPreset.smart_volume}
        <div class="card dsp-card">
          <div class="card-header">
            <div class="card-title">
              <Volume2 size={15} color={info.defaultColor} aria-hidden="true" />
              <span>{$t('channel_tab.volume_normalizer')}</span>
            </div>
            <label class="toggle-switch">
              <input
                type="checkbox"
                aria-label={$t('channel_tab.volume_normalizer')}
                bind:checked={localPreset.smart_volume.enabled}
                on:change={() => {
                  localPreset = { ...localPreset };
                  scheduleSavePreset(true);
                }}
              />
              <span class="toggle-slider"></span>
            </label>
          </div>
          <p class="card-info">{$t('channel_tab.volume_normalizer_desc')}</p>

          <div class="radio-group" class:disabled={!localPreset.smart_volume.enabled}>
            {#each ['quiet', 'balanced', 'loud'] as mode}
              <button
                type="button"
                class="pill-btn"
                class:active={localPreset.smart_volume.enabled && localPreset.smart_volume.mode === mode}
                aria-pressed={localPreset.smart_volume.enabled && localPreset.smart_volume.mode === mode}
                on:click={() => {
                  if (localPreset.smart_volume) {
                    localPreset.smart_volume.mode = mode;
                    localPreset.smart_volume.enabled = true;
                    localPreset = { ...localPreset };
                    scheduleSavePreset(true);
                  }
                }}
              >
                {$t(`channel_tab.${mode}`)}
              </button>
            {/each}
          </div>
        </div>
      {/if}
    </div>
  </div>

  <!-- Save Custom Preset Modal (fully localized, channel-accented, zero blur) -->
  {#if isSavingCustom}
    <!-- svelte-ignore a11y-click-events-have-key-events -->
    <!-- svelte-ignore a11y-no-static-element-interactions -->
    <div class="custom-modal-backdrop" on:click={() => (isSavingCustom = false)}>
      <div
        class="custom-modal-box"
        role="dialog"
        tabindex="-1"
        aria-modal="true"
        aria-label={$t('channel_tab.save_custom')}
        on:click|stopPropagation
        on:keydown|stopPropagation
      >
        <div class="modal-header">
          <BookmarkPlus size={18} color={info.defaultColor} aria-hidden="true" />
          <h3>{$t('channel_tab.save_custom_title')}</h3>
        </div>
        <p class="modal-desc">{$t('channel_tab.save_custom_desc')}</p>
        <input
          bind:this={customNameInputEl}
          type="text"
          class="custom-name-input"
          placeholder={$t('channel_tab.preset_name_placeholder')}
          aria-label={$t('channel_tab.preset_name_placeholder')}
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
            {$t('channel_tab.save_preset_btn')}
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
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-md, 6px);
    padding: 12px 16px;
    gap: 12px;
    flex-wrap: wrap;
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
    border: 1px solid color-mix(in srgb, var(--ch-accent) 45%, transparent);
    color: var(--ch-accent);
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
    transition: color var(--transition-fast), background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .fav-star-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-well, #20242D);
    border-color: var(--border-subtle, #272B35);
  }

  .fav-star-btn.active {
    color: var(--color-accent-warning, #F59E0B);
  }

  .preset-desc {
    font-size: 11.5px;
    color: var(--text-secondary, #9CA3AF);
  }

  .preset-actions-right {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .browse-btn,
  .save-custom-btn,
  .reset-preset-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 34px;
    padding: 0 12px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    color: var(--text-primary, #F3F4F6);
    font-size: 11px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast);
  }

  .reset-preset-btn {
    border-color: color-mix(in srgb, var(--ch-accent) 45%, transparent);
    color: var(--ch-accent);
  }

  .browse-btn:hover,
  .save-custom-btn:hover {
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .reset-preset-btn:hover {
    background: color-mix(in srgb, var(--ch-accent) 14%, transparent);
    border-color: var(--ch-accent);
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
    padding: 5px 11px;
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
    border-color: var(--ch-accent);
    color: var(--ch-accent);
    background: color-mix(in srgb, var(--ch-accent) 12%, transparent);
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

  .dsp-bottom-grid {
    display: grid;
    grid-template-columns: 1fr;
    gap: 14px;
  }

  .dsp-bottom-grid.two-col {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .card {
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-md, 6px);
    padding: 16px 18px;
  }

  .dsp-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .card-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 8px;
  }

  .dsp-card .card-header {
    margin-bottom: 0;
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
    gap: 10px;
  }

  .eq-state-pill,
  .dsp-telemetry-pill {
    font-size: 10px;
    font-weight: 700;
    font-family: var(--font-mono);
    padding: 2px 7px;
    border-radius: var(--radius-xs, 3px);
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    color: var(--text-secondary, #9CA3AF);
    text-transform: uppercase;
  }

  .eq-state-pill.active,
  .dsp-telemetry-pill.active {
    background: color-mix(in srgb, var(--ch-accent) 14%, transparent);
    border-color: var(--ch-accent);
    color: var(--ch-accent);
  }

  /* Channel-Accented Toggle Switch (Zero orange bleed!) */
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
    background-color: color-mix(in srgb, var(--ch-accent) 18%, transparent);
    border-color: var(--ch-accent);
  }

  .toggle-switch input:checked + .toggle-slider:before {
    transform: translateX(18px);
    background-color: var(--ch-accent);
  }

  .toggle-switch input:focus-visible + .toggle-slider {
    outline: 2px solid var(--focus-ring-color, #FF5200);
    outline-offset: 2px;
  }

  .quick-tone-row {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 18px;
    margin-top: 14px;
    padding-top: 14px;
    border-top: 1px solid var(--border-subtle, #272B35);
  }

  .card-info {
    font-size: 11.5px;
    color: var(--text-secondary, #9CA3AF);
    line-height: 1.45;
    margin: 0;
  }

  .spatial-controls {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin-top: 4px;
  }

  .spatial-slider-block {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .slider-endpoints {
    display: flex;
    justify-content: space-between;
    font-size: 10px;
    font-weight: 600;
    color: var(--text-muted, #7C8594);
  }

  .ai-quick-pills {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
  }

  .ai-slider-wrap {
    margin-top: 2px;
  }

  .sub-toggles-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 2px;
  }

  .sub-toggles-row.disabled {
    opacity: 0.45;
  }

  .sub-toggle-chip {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    border-radius: var(--radius-sm, 4px);
    border: 1px solid var(--border-subtle, #272B35);
    background: var(--bg-well, #20242D);
    color: var(--text-secondary, #9CA3AF);
    font-size: 11px;
    font-weight: 600;
    font-family: var(--font-sans);
    cursor: pointer;
    transition: border-color var(--transition-fast), color var(--transition-fast), background-color var(--transition-fast);
  }

  .sub-toggle-chip:hover:not(:disabled) {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--border-strong, #363C4A);
  }

  .sub-toggle-chip.active {
    border-color: var(--ch-accent);
    color: var(--text-primary, #F3F4F6);
    background: color-mix(in srgb, var(--ch-accent) 14%, transparent);
  }

  .chip-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-muted, #7C8594);
  }

  .sub-toggle-chip.active .chip-dot {
    background: var(--ch-accent);
  }

  .radio-group {
    display: flex;
    gap: 8px;
    margin-top: 4px;
  }

  .radio-group.disabled {
    opacity: 0.48;
  }

  .pill-btn {
    flex: 1;
    padding: 7px 12px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    color: var(--text-secondary, #9CA3AF);
    font-size: 10.5px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    text-transform: uppercase;
    transition: color var(--transition-fast), background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .pill-btn.compact {
    padding: 5px 6px;
    font-size: 10px;
  }

  .pill-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .pill-btn.active {
    background: color-mix(in srgb, var(--ch-accent) 16%, transparent);
    border-color: var(--ch-accent);
    color: var(--ch-accent);
  }

  /* Save Custom Modal (matte scrim, zero blur) */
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
    border-color: var(--ch-accent);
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
    background: var(--ch-accent);
    border: none;
    color: #111317;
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
