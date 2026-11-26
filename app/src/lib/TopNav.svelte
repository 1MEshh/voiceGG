<script lang="ts">
  import type { ChannelId } from '../types';
  import { CHANNELS } from './theme';
  import {
    SlidersHorizontal,
    Gamepad2,
    MessageSquare,
    Music,
    Headphones,
    Mic,
    Settings,
    Radio,
  } from '@lucide/svelte';
  import { t } from './i18n';

  export let activeTab: 'mixer' | ChannelId = 'mixer';
  export let activeGame: string | null = null;
  export let streamerMode: boolean = false;
  export let onSelectTab: (tab: 'mixer' | ChannelId) => void;
  export let onOpenSettings: () => void;
  export let onToggleStreamer: () => void;

  type NavTabId = 'mixer' | 'game' | 'chat' | 'media' | 'aux' | 'mic';

  const tabIds: NavTabId[] = ['mixer', 'game', 'chat', 'media', 'aux', 'mic'];
  const tabIcons: Record<NavTabId, any> = {
    mixer: SlidersHorizontal,
    game: Gamepad2,
    chat: MessageSquare,
    media: Music,
    aux: Headphones,
    mic: Mic,
  };

  function getTabAccent(tabId: NavTabId): string {
    if (tabId === 'mixer') return '#FF5200';
    return CHANNELS[tabId]?.defaultColor || '#FF5200';
  }
</script>

<header class="top-nav">
  <div class="brand">
    <div class="brand-mark" dir="ltr">
      <img src="/logo.svg" alt="" aria-hidden="true" class="brand-logo" width="22" height="22" />
      <span class="brand-wordmark">VOICE<span class="brand-gg">GG</span></span>
    </div>

    {#if activeGame}
      <div class="game-badge" title={$t('nav.auto_game_detected', { game: activeGame })}>
        <span class="game-dot" aria-hidden="true"></span>
        <span class="game-name">{activeGame}</span>
      </div>
    {/if}
  </div>

  <nav class="nav-tabs" aria-label={$t('nav.sonar_nav')}>
    {#each tabIds as tabId}
      {@const label = $t(`nav.${tabId}`)}
      {@const accent = getTabAccent(tabId)}
      <button
        type="button"
        class="tab-btn"
        class:active={activeTab === tabId}
        style="--tab-accent: {accent};"
        aria-current={activeTab === tabId ? 'page' : undefined}
        aria-label={$t('nav.navigate_to', { label })}
        on:click={() => onSelectTab(tabId)}
      >
        <svelte:component
          this={tabIcons[tabId]}
          size={14}
          aria-hidden="true"
          color={activeTab === tabId ? accent : 'currentColor'}
        />
        <span>{label}</span>
      </button>
    {/each}
  </nav>

  <div class="actions">
    <button
      type="button"
      class="streamer-pill"
      class:active={streamerMode}
      on:click={onToggleStreamer}
      aria-pressed={streamerMode}
      aria-label={$t('nav.toggle_streamer')}
      title={$t('nav.streamer_mode')}
    >
      <Radio size={13} aria-hidden="true" />
      <span>{$t('nav.streamer_mode_btn')}</span>
      <span class="pill-led" class:on={streamerMode} aria-hidden="true"></span>
    </button>

    <button
      type="button"
      class="icon-btn"
      on:click={onOpenSettings}
      aria-label={$t('nav.open_settings')}
      title={$t('nav.settings')}
    >
      <Settings size={15} aria-hidden="true" />
    </button>
  </div>
</header>

<style>
  .top-nav {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 48px;
    padding: 0 18px;
    background-color: var(--bg-panel, #181B21);
    border-bottom: 1px solid var(--border-subtle, #272B35);
    user-select: none;
    font-family: var(--font-sans);
    flex-shrink: 0;
    gap: 12px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .brand-mark {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
    direction: ltr;
    unicode-bidi: isolate;
  }

  .brand-logo {
    width: 22px;
    height: 22px;
    display: block;
    border-radius: 4px;
  }

  .brand-wordmark {
    font-size: 14px;
    font-weight: 900;
    letter-spacing: 1.4px;
    color: var(--text-primary, #F3F4F6);
    line-height: 1;
  }

  .brand-gg {
    color: var(--color-accent-brand, #FF5200);
  }

  .game-badge {
    display: flex;
    align-items: center;
    gap: 6px;
    background: var(--bg-well, #20242D);
    border: 1px solid rgba(0, 229, 153, 0.35);
    color: var(--color-channel-game, #00E599);
    font-size: 10px;
    font-weight: 700;
    padding: 4px 8px;
    border-radius: var(--radius-sm, 4px);
    max-width: 180px;
  }

  .game-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background-color: var(--color-channel-game, #00E599);
    flex-shrink: 0;
  }

  .game-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    letter-spacing: 0.3px;
  }

  .nav-tabs {
    display: flex;
    height: 100%;
    gap: 2px;
  }

  .tab-btn {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 0 14px;
    height: 100%;
    background: transparent;
    border: none;
    border-bottom: 2px solid transparent;
    color: var(--text-secondary, #9CA3AF);
    font-size: 11px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    transition: color var(--transition-fast), border-color var(--transition-fast), background-color var(--transition-fast);
    letter-spacing: 0.6px;
    text-transform: uppercase;
    white-space: nowrap;
  }

  .tab-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background-color: var(--bg-well, #20242D);
  }

  .tab-btn.active {
    color: var(--text-primary, #F3F4F6);
    border-bottom-color: var(--tab-accent, #FF5200);
    background-color: var(--bg-app, #111317);
  }

  .actions {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-shrink: 0;
  }

  .streamer-pill {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 32px;
    padding: 0 11px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    color: var(--text-secondary, #9CA3AF);
    font-size: 10px;
    font-weight: 700;
    font-family: var(--font-sans);
    letter-spacing: 0.5px;
    cursor: pointer;
    white-space: nowrap;
    transition: color var(--transition-fast), border-color var(--transition-fast), background-color var(--transition-fast);
  }

  .streamer-pill:hover {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--border-strong, #363C4A);
    background: var(--bg-elevated, #262B36);
  }

  .streamer-pill.active {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--color-accent-brand, #FF5200);
    background: var(--color-accent-brand-subtle);
  }

  .pill-led {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-muted, #7C8594);
    flex-shrink: 0;
  }

  .pill-led.on {
    background: var(--color-accent-brand, #FF5200);
  }

  .icon-btn {
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    color: var(--text-secondary, #9CA3AF);
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    border-radius: var(--radius-sm, 4px);
    transition: color var(--transition-fast), background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .icon-btn:hover {
    color: var(--text-primary, #F3F4F6);
    background-color: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }
</style>
