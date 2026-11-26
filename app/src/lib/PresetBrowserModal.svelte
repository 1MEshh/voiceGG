<script lang="ts">
  import { tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { ChannelId, Preset } from '../types';
  import { CHANNELS } from './theme';
  import { X, Search, Check, Sliders, Trash2, Star, AlertTriangle } from '@lucide/svelte';
  import { t } from './i18n';

  export let isOpen: boolean;
  export let activeChannel: ChannelId = 'game';
  export let allPresets: Preset[];
  export let activePresetId: string;
  export let favoritePresetIds: string[] = [];
  export let onClose: () => void;
  export let onSelectPreset: (preset: Preset) => void;
  export let onToggleFavorite: ((channel: ChannelId, presetId: string) => void) | undefined = undefined;
  export let onDeletePreset: ((presetId: string) => void) | undefined = undefined;

  type CategoryTab = 'all' | 'game' | 'chat' | 'media' | 'aux' | 'mic' | 'custom';
  const categoryTabs: CategoryTab[] = ['all', 'game', 'chat', 'media', 'aux', 'mic', 'custom'];

  let selectedCategory: CategoryTab = 'all';
  let searchQuery = '';
  let searchInputEl: HTMLInputElement | null = null;
  let pendingDeletePreset: Preset | null = null;
  let wasOpen = false;

  $: if (isOpen && !wasOpen) {
    wasOpen = true;
    searchQuery = '';
    pendingDeletePreset = null;
    if (
      activeChannel === 'game' ||
      activeChannel === 'chat' ||
      activeChannel === 'media' ||
      activeChannel === 'aux' ||
      activeChannel === 'mic'
    ) {
      selectedCategory = activeChannel;
    } else {
      selectedCategory = 'all';
    }
    tick().then(() => searchInputEl?.focus());
  } else if (!isOpen && wasOpen) {
    wasOpen = false;
    pendingDeletePreset = null;
  }

  function getCategoryAccent(cat: string): string {
    if (cat === 'game' || cat === 'chat' || cat === 'media' || cat === 'aux' || cat === 'mic') {
      return CHANNELS[cat].defaultColor;
    }
    return CHANNELS[activeChannel]?.defaultColor || '#E5E7EB';
  }

  $: modalAccent = getCategoryAccent(selectedCategory === 'all' || selectedCategory === 'custom' ? activeChannel : selectedCategory);

  $: filteredPresets = (() => {
    const query = searchQuery.trim().toLowerCase();
    const list = allPresets.filter((p) => {
      if (p.category === 'custom') {
        const isMicCustom =
          p.tags?.includes('mic') ||
          p.description?.toLowerCase().includes('mic') ||
          p.description?.toLowerCase().includes('microphone') ||
          Boolean(p.noise_gate);
        if (activeChannel === 'mic' && !isMicCustom) return false;
        if (activeChannel !== 'mic' && isMicCustom) return false;
      }

      const matchCat =
        selectedCategory === 'all'
          ? activeChannel === 'mic'
            ? p.category === 'mic' || p.category === 'custom'
            : p.category !== 'mic'
          : p.category === selectedCategory;

      const matchSearch =
        query === '' ||
        p.name.toLowerCase().includes(query) ||
        p.description.toLowerCase().includes(query) ||
        (p.tags || []).some((tag) => tag.toLowerCase().includes(query));

      return matchCat && matchSearch;
    });

    const favSet = new Set(favoritePresetIds);
    return list.sort((a, b) => {
      const aFav = favSet.has(a.id) ? 0 : 1;
      const bFav = favSet.has(b.id) ? 0 : 1;
      return aFav - bFav;
    });
  })();

  function requestDeleteCustom(e: MouseEvent, preset: Preset) {
    e.stopPropagation();
    pendingDeletePreset = preset;
  }

  async function confirmDeleteCustom() {
    if (!pendingDeletePreset) return;
    const presetId = pendingDeletePreset.id;
    pendingDeletePreset = null;
    if (onDeletePreset) {
      onDeletePreset(presetId);
    } else {
      try {
        await invoke('delete_custom_preset', { presetId });
      } catch (err) {
        console.error('Failed to delete custom preset:', err);
      }
    }
  }

  function handleWindowKeyDown(e: KeyboardEvent) {
    if (!isOpen) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      if (pendingDeletePreset) {
        pendingDeletePreset = null;
      } else {
        onClose();
      }
    }
  }
</script>

<svelte:window on:keydown={handleWindowKeyDown} />

{#if isOpen}
  <div class="modal-backdrop" role="presentation" on:click={onClose}>
    <div
      class="modal-window"
      style="--modal-accent: {modalAccent};"
      role="dialog"
      aria-modal="true"
      aria-label={$t('presets.modal_aria')}
      tabindex="-1"
      on:click|stopPropagation
      on:keydown|stopPropagation
    >
      <div class="modal-header">
        <div class="header-left">
          <Sliders size={18} color={modalAccent} aria-hidden="true" />
          <span class="modal-title">{$t('presets.browse_presets')}</span>
        </div>
        <button type="button" class="close-btn" aria-label={$t('presets.close')} on:click={onClose}>
          <X size={18} aria-hidden="true" />
        </button>
      </div>

      <div class="modal-toolbar">
        <div class="category-tabs" role="tablist" aria-label={$t('presets.categories_aria')}>
          {#each categoryTabs as cat}
            {@const tabAccent = getCategoryAccent(cat)}
            <button
              type="button"
              role="tab"
              class="cat-btn"
              class:active={selectedCategory === cat}
              style="--tab-accent: {tabAccent};"
              aria-selected={selectedCategory === cat}
              on:click={() => (selectedCategory = cat)}
            >
              {cat === 'aux' ? $t('channels.aux') : $t(`presets.${cat}`)}
            </button>
          {/each}
        </div>

        <div class="search-box">
          <Search size={14} color="var(--text-secondary)" aria-hidden="true" />
          <input
            bind:this={searchInputEl}
            type="text"
            aria-label={$t('presets.search_aria')}
            placeholder={$t('presets.search_placeholder')}
            bind:value={searchQuery}
          />
        </div>
      </div>

      <div class="preset-grid">
        {#each filteredPresets as preset (preset.id)}
          {@const isActive = preset.id === activePresetId}
          {@const isFav = favoritePresetIds.includes(preset.id)}
          {@const cardAccent = getCategoryAccent(preset.category)}
          <div
            role="button"
            tabindex="0"
            class="preset-card"
            class:active={isActive}
            style="--card-accent: {cardAccent};"
            aria-label={$t('presets.preset_aria', { name: preset.name, desc: preset.description })}
            on:click={() => onSelectPreset(preset)}
            on:keydown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                onSelectPreset(preset);
              }
            }}
          >
            <div class="card-top">
              <span class="category-badge">
                {preset.category === 'aux' ? $t('channels.aux') : $t(`presets.${preset.category}`)}
              </span>
              <div class="card-top-right">
                {#if isActive}
                  <div class="active-badge">
                    <Check size={12} aria-hidden="true" />
                    <span>{$t('presets.active')}</span>
                  </div>
                {/if}
                {#if onToggleFavorite}
                  <button
                    type="button"
                    class="star-preset-btn"
                    class:active={isFav}
                    aria-pressed={isFav}
                    title={isFav
                      ? $t('channel_tab.favorite_remove')
                      : $t('channel_tab.favorite_add')}
                    aria-label={isFav
                      ? $t('channel_tab.favorite_remove')
                      : $t('channel_tab.favorite_add')}
                    on:click|stopPropagation={() => onToggleFavorite?.(activeChannel, preset.id)}
                  >
                    <Star size={13} fill={isFav ? 'currentColor' : 'none'} aria-hidden="true" />
                  </button>
                {/if}
                {#if preset.category === 'custom' || preset.id.startsWith('custom_')}
                  <button
                    type="button"
                    class="delete-preset-btn"
                    title={$t('presets.delete_preset')}
                    aria-label={$t('presets.delete_preset')}
                    on:click={(e) => requestDeleteCustom(e, preset)}
                  >
                    <Trash2 size={13} aria-hidden="true" />
                  </button>
                {/if}
              </div>
            </div>

            <span class="preset-card-title">{preset.name}</span>
            <p class="preset-card-desc">{preset.description}</p>

            {#if preset.tags && preset.tags.length > 0}
              <div class="tags-row">
                {#each preset.tags as tag}
                  <span class="tag-pill">#{tag}</span>
                {/each}
              </div>
            {/if}
          </div>
        {:else}
          <div class="no-results">
            <span>{$t('presets.no_results')}</span>
          </div>
        {/each}
      </div>

      <!-- Dark In-App Confirm Delete Dialog (Zero native OS confirm()) -->
      {#if pendingDeletePreset}
        <div
          class="confirm-overlay"
          role="presentation"
          on:click={() => (pendingDeletePreset = null)}
        >
          <div
            class="confirm-box"
            role="alertdialog"
            tabindex="-1"
            aria-modal="true"
            aria-label={$t('presets.delete_preset')}
            on:click|stopPropagation
            on:keydown|stopPropagation
          >
            <div class="confirm-header">
              <AlertTriangle size={17} color="var(--color-accent-danger)" aria-hidden="true" />
              <h4>{$t('presets.delete_preset')}</h4>
            </div>
            <p class="confirm-desc">
              {$t('presets.delete_confirm', { name: pendingDeletePreset.name })}
            </p>
            <div class="confirm-actions">
              <button
                type="button"
                class="confirm-cancel-btn"
                on:click={() => (pendingDeletePreset = null)}
              >
                {$t('common.cancel')}
              </button>
              <button type="button" class="confirm-danger-btn" on:click={confirmDeleteCustom}>
                {$t('common.delete')}
              </button>
            </div>
          </div>
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(11, 13, 17, 0.82);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 200;
  }

  .modal-window {
    position: relative;
    width: 820px;
    max-width: calc(100vw - 32px);
    max-height: 82vh;
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-strong, #363C4A);
    border-radius: var(--radius-lg, 8px);
    box-shadow: var(--shadow-depth-lg);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    user-select: none;
    font-family: var(--font-sans);
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 15px 20px;
    background: var(--bg-well, #20242D);
    border-bottom: 1px solid var(--border-subtle, #272B35);
  }

  .header-left {
    display: flex;
    align-items: center;
    gap: 9px;
  }

  .modal-title {
    font-size: 13px;
    font-weight: 800;
    color: var(--text-primary, #F3F4F6);
    letter-spacing: 0.4px;
    text-transform: uppercase;
  }

  .close-btn {
    background: transparent;
    border: 1px solid transparent;
    color: var(--text-secondary, #9CA3AF);
    cursor: pointer;
    width: 32px;
    height: 32px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-sm, 4px);
    transition: color var(--transition-fast), background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .close-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background-color: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .modal-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 20px;
    background: var(--bg-panel, #181B21);
    border-bottom: 1px solid var(--border-subtle, #272B35);
    gap: 14px;
    flex-wrap: wrap;
  }

  .category-tabs {
    display: flex;
    gap: 4px;
    flex-wrap: wrap;
  }

  .cat-btn {
    padding: 6px 11px;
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

  .cat-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .cat-btn.active {
    background: color-mix(in srgb, var(--tab-accent) 16%, transparent);
    border-color: var(--tab-accent);
    color: var(--tab-accent);
  }

  .search-box {
    flex: 1;
    min-width: 210px;
    display: flex;
    align-items: center;
    gap: 8px;
    background: var(--bg-app, #111317);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    padding: 7px 11px;
    transition: border-color var(--transition-fast);
  }

  .search-box:focus-within {
    border-color: var(--modal-accent);
  }

  .search-box input {
    width: 100%;
    background: transparent;
    border: none;
    outline: none;
    color: var(--text-primary, #F3F4F6);
    font-size: 12px;
    font-family: var(--font-sans);
  }

  .search-box input::placeholder {
    color: var(--text-muted, #7C8594);
  }

  .preset-grid {
    padding: 16px 20px;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
    overflow-y: auto;
    max-height: 540px;
  }

  .preset-card {
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-md, 6px);
    padding: 13px 14px;
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
    display: flex;
    flex-direction: column;
    gap: 6px;
    text-align: start;
  }

  .preset-card:hover {
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .preset-card.active {
    border-color: var(--card-accent);
    background: color-mix(in srgb, var(--card-accent) 12%, var(--bg-well, #20242D));
  }

  .card-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .card-top-right {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .star-preset-btn,
  .delete-preset-btn {
    background: transparent;
    border: none;
    color: var(--text-secondary, #9CA3AF);
    cursor: pointer;
    padding: 4px;
    border-radius: var(--radius-xs, 3px);
    display: flex;
    align-items: center;
    justify-content: center;
    transition: color var(--transition-fast), background-color var(--transition-fast);
  }

  .star-preset-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background: var(--bg-panel, #181B21);
  }

  .star-preset-btn.active {
    color: var(--color-accent-warning, #F59E0B);
  }

  .delete-preset-btn:hover {
    color: var(--color-accent-danger, #EF4444);
    background: var(--color-accent-danger-subtle);
  }

  .category-badge {
    font-size: 9.5px;
    font-weight: 800;
    color: var(--card-accent);
    letter-spacing: 0.4px;
    text-transform: uppercase;
  }

  .active-badge {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 10px;
    font-weight: 800;
    color: var(--card-accent);
  }

  .preset-card-title {
    font-size: 13px;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
  }

  .preset-card-desc {
    font-size: 11.5px;
    color: var(--text-secondary, #9CA3AF);
    line-height: 1.4;
    margin: 0;
  }

  .tags-row {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 2px;
  }

  .tag-pill {
    font-size: 10px;
    color: var(--text-secondary, #9CA3AF);
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-subtle, #272B35);
    padding: 1px 6px;
    border-radius: var(--radius-xs, 3px);
    font-family: var(--font-mono);
  }

  .no-results {
    grid-column: span 2;
    text-align: center;
    padding: 40px 20px;
    color: var(--text-secondary, #9CA3AF);
    font-size: 13px;
  }

  /* In-app confirm overlay */
  .confirm-overlay {
    position: absolute;
    inset: 0;
    background: rgba(11, 13, 17, 0.8);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 30;
  }

  .confirm-box {
    width: 360px;
    max-width: calc(100% - 32px);
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-strong, #363C4A);
    border-radius: var(--radius-md, 6px);
    padding: 18px 20px;
    box-shadow: var(--shadow-depth-lg);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .confirm-header {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .confirm-header h4 {
    margin: 0;
    font-size: 14px;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
  }

  .confirm-desc {
    margin: 0;
    font-size: 12px;
    color: var(--text-secondary, #9CA3AF);
    line-height: 1.45;
  }

  .confirm-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 6px;
  }

  .confirm-cancel-btn {
    padding: 7px 13px;
    border-radius: var(--radius-sm, 4px);
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    color: var(--text-secondary, #9CA3AF);
    font-size: 12px;
    font-weight: 600;
    font-family: var(--font-sans);
    cursor: pointer;
  }

  .confirm-cancel-btn:hover {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--border-strong, #363C4A);
  }

  .confirm-danger-btn {
    padding: 7px 14px;
    border-radius: var(--radius-sm, 4px);
    background: var(--color-accent-danger, #EF4444);
    border: none;
    color: #FFFFFF;
    font-size: 12px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
  }

  .confirm-danger-btn:hover {
    background: var(--color-accent-danger-hover, #DC2626);
  }
</style>
