<script lang="ts">
  import type { SystemStatus } from '../types';
  import CustomSelect, { type SelectOption } from './CustomSelect.svelte';
  import {
    X,
    Settings,
    AlertTriangle,
    ShieldCheck,
    Cpu,
    Globe,
    Headphones,
    Minimize2,
  } from '@lucide/svelte';
  import { t, locale, setLanguage } from './i18n';

  export let isOpen: boolean;
  export let status: SystemStatus;
  export let onClose: () => void;
  export let onPanicReset: () => void;
  export let onQuitApp: () => void;
  export let onToggleAutoDetect: (enabled: boolean) => void;
  export let onSetCloseToTray: (enabled: boolean) => void;
  export let onSetDevice: (deviceType: 'sink' | 'source', deviceName: string) => void;
  export let onSetQuantum: (quantum: number) => void;

  let pendingConfirm: 'panic' | 'quit' | null = null;

  $: if (!isOpen) {
    pendingConfirm = null;
  }

  $: autoDetect = status?.config?.auto_game_detection ?? true;
  $: closeToTray = status?.config?.close_to_tray ?? true;
  $: currentQuantum = String(status?.config?.buffer_quantum || 256);

  $: quantumOptions = [
    { value: '64', label: $t('settings.quantum_64') },
    { value: '128', label: $t('settings.quantum_128') },
    { value: '256', label: $t('settings.quantum_256') },
    { value: '512', label: $t('settings.quantum_512') },
    { value: '1024', label: $t('settings.quantum_1024') },
  ] as SelectOption[];

  $: playbackDeviceOptions = [
    { value: 'default', label: $t('mixer.default_sink') },
    ...(status?.devices || [])
      .filter((d) => d.device_type.toLowerCase() === 'sink')
      .map((d) => ({ value: d.name, label: d.description || d.name })),
  ];

  $: micDeviceOptions = [
    { value: 'default', label: $t('mixer.default_source') },
    ...(status?.devices || [])
      .filter((d) => d.device_type.toLowerCase() === 'source')
      .map((d) => ({ value: d.name, label: d.description || d.name })),
  ];

  function executeConfirmedAction() {
    const action = pendingConfirm;
    pendingConfirm = null;
    if (action === 'panic') {
      onPanicReset();
    } else if (action === 'quit') {
      onQuitApp();
    }
  }

  function handleWindowKeyDown(e: KeyboardEvent) {
    if (!isOpen) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      if (pendingConfirm) {
        pendingConfirm = null;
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
      role="dialog"
      aria-modal="true"
      aria-label={$t('settings.modal_aria')}
      tabindex="-1"
      on:click|stopPropagation
      on:keydown|stopPropagation
    >
      <div class="modal-header">
        <div class="header-left">
          <Settings size={18} color="var(--color-accent-brand)" aria-hidden="true" />
          <span class="modal-title">{$t('settings.title')}</span>
        </div>
        <button type="button" class="close-btn" aria-label={$t('settings.close')} on:click={onClose}>
          <X size={18} aria-hidden="true" />
        </button>
      </div>

      <div class="modal-body">
        <!-- Language Selection -->
        <div class="setting-section">
          <div class="section-title-row">
            <Globe size={15} color="var(--color-accent-brand)" aria-hidden="true" />
            <span class="section-title">{$t('settings.language_section')}</span>
          </div>
          <div class="setting-card">
            <div class="card-left">
              <span class="card-label">{$t('settings.language')}</span>
              <span class="card-desc">{$t('settings.language_desc')}</span>
            </div>
            <div class="lang-selector">
              <button
                type="button"
                class="lang-pill"
                class:active={$locale === 'en'}
                aria-pressed={$locale === 'en'}
                on:click={() => setLanguage('en')}
              >
                {$t('settings.english')}
              </button>
              <button
                type="button"
                class="lang-pill"
                class:active={$locale === 'ar'}
                aria-pressed={$locale === 'ar'}
                on:click={() => setLanguage('ar')}
              >
                {$t('settings.arabic')}
              </button>
            </div>
          </div>
        </div>

        <!-- Window & Tray Behavior (fixed duplicate heading!) -->
        <div class="setting-section">
          <div class="section-title-row">
            <Minimize2 size={15} color="var(--color-accent-info)" aria-hidden="true" />
            <span class="section-title">{$t('nav.minimize_to_bg')}</span>
          </div>
          <div class="setting-card">
            <div class="card-left">
              <span class="card-label">{$t('settings.close_behavior')}</span>
              <span class="card-desc">{$t('settings.close_behavior_desc')}</span>
            </div>
            <div class="lang-selector">
              <button
                type="button"
                class="lang-pill"
                class:active={closeToTray}
                aria-pressed={closeToTray}
                on:click={() => onSetCloseToTray(true)}
              >
                {$t('settings.close_to_tray')}
              </button>
              <button
                type="button"
                class="lang-pill"
                class:active={!closeToTray}
                aria-pressed={!closeToTray}
                on:click={() => onSetCloseToTray(false)}
              >
                {$t('settings.close_and_quit')}
              </button>
            </div>
          </div>
        </div>

        <!-- Hardware Audio Devices -->
        <div class="setting-section">
          <div class="section-title-row">
            <Headphones size={15} color="var(--color-accent-brand)" aria-hidden="true" />
            <span class="section-title">{$t('settings.devices_section')}</span>
          </div>
          <div class="setting-card">
            <div class="card-left">
              <span class="card-label">{$t('mixer.playback_device')}</span>
              <span class="card-desc">{$t('settings.playback_device_desc')}</span>
            </div>
            <div class="device-select-wrapper">
              <CustomSelect
                value={status?.config?.preferred_output_device || 'default'}
                options={playbackDeviceOptions}
                size="sm"
                ariaLabel={$t('mixer.playback_select_aria')}
                onChange={(val) => onSetDevice('sink', val)}
              />
            </div>
          </div>
          <div class="setting-card">
            <div class="card-left">
              <span class="card-label">{$t('mixer.microphone')}</span>
              <span class="card-desc">{$t('settings.mic_device_desc')}</span>
            </div>
            <div class="device-select-wrapper">
              <CustomSelect
                value={status?.config?.preferred_input_device || 'default'}
                options={micDeviceOptions}
                size="sm"
                ariaLabel={$t('mixer.mic_select_aria')}
                onChange={(val) => onSetDevice('source', val)}
              />
            </div>
          </div>
        </div>

        <!-- Audio Engine & Latency -->
        <div class="setting-section">
          <div class="section-title-row">
            <ShieldCheck size={15} color="var(--color-accent-success)" aria-hidden="true" />
            <span class="section-title">{$t('settings.audio_safety')}</span>
          </div>
          <div class="setting-card">
            <div class="card-left">
              <span class="card-label">{$t('settings.limiter_title')}</span>
              <span class="card-desc">{$t('settings.limiter_desc')}</span>
            </div>
            <span class="badge active-badge numeric-ltr" dir="ltr">
              {$t('settings.mandatory_active')}
            </span>
          </div>
          <div class="setting-card">
            <div class="card-left">
              <span class="card-label">{$t('settings.low_latency_quantum')}</span>
              <span class="card-desc">{$t('settings.low_latency_desc')}</span>
            </div>
            <div class="quantum-select-wrapper">
              <CustomSelect
                value={currentQuantum}
                options={quantumOptions}
                size="sm"
                ariaLabel={$t('settings.low_latency_quantum')}
                onChange={(val) => onSetQuantum(Number(val))}
              />
            </div>
          </div>
        </div>

        <!-- Gaming Integration -->
        <div class="setting-section">
          <div class="section-title-row">
            <Cpu size={15} color="var(--color-accent-info)" aria-hidden="true" />
            <span class="section-title">{$t('settings.gaming_integration')}</span>
          </div>
          <div class="setting-card">
            <div class="card-left">
              <span class="card-label">{$t('settings.auto_game_detection')}</span>
              <span class="card-desc">{$t('settings.auto_game_desc')}</span>
            </div>
            <label class="toggle-switch">
              <input
                type="checkbox"
                aria-label={$t('settings.toggle_auto_game_aria')}
                checked={autoDetect}
                on:change={(e) => onToggleAutoDetect(e.currentTarget.checked)}
              />
              <span class="toggle-slider"></span>
            </label>
          </div>
        </div>

        <!-- Emergency Restore & Shutdown -->
        <div class="setting-section danger-section">
          <div class="section-title-row">
            <AlertTriangle size={15} color="var(--color-accent-danger)" aria-hidden="true" />
            <span class="section-title text-red">{$t('settings.emergency_restore')}</span>
          </div>
          <div class="danger-card">
            <div class="card-left">
              <span class="card-label">{$t('settings.reset_audio_graph')}</span>
              <span class="card-desc">{$t('settings.reset_desc')}</span>
            </div>
            <button
              type="button"
              class="danger-btn"
              aria-label={$t('settings.restore_aria')}
              on:click={() => (pendingConfirm = 'panic')}
            >
              {$t('settings.restore_defaults')}
            </button>
          </div>
          <div class="danger-card">
            <div class="card-left">
              <span class="card-label">{$t('settings.quit_title')}</span>
              <span class="card-desc">{$t('settings.quit_desc')}</span>
            </div>
            <button
              type="button"
              class="danger-btn"
              aria-label={$t('settings.quit_title')}
              on:click={() => (pendingConfirm = 'quit')}
            >
              {$t('settings.quit_btn')}
            </button>
          </div>
        </div>

        <!-- Version Info -->
        <div class="version-row">
          <span class="version-label">{$t('settings.version')}</span>
          <span class="version-val numeric-ltr" dir="ltr">{$t('settings.version_value')}</span>
        </div>
      </div>

      <!-- Dark In-App Confirmation Dialog (Zero double/native confirm()) -->
      {#if pendingConfirm}
        <div
          class="confirm-overlay"
          role="presentation"
          on:click={() => (pendingConfirm = null)}
        >
          <div
            class="confirm-box"
            role="alertdialog"
            tabindex="-1"
            aria-modal="true"
            aria-label={pendingConfirm === 'panic'
              ? $t('settings.confirm_panic_title')
              : $t('settings.confirm_quit_title')}
            on:click|stopPropagation
            on:keydown|stopPropagation
          >
            <div class="confirm-header">
              <AlertTriangle size={17} color="var(--color-accent-danger)" aria-hidden="true" />
              <h4>
                {pendingConfirm === 'panic'
                  ? $t('settings.confirm_panic_title')
                  : $t('settings.confirm_quit_title')}
              </h4>
            </div>
            <p class="confirm-desc">
              {pendingConfirm === 'panic'
                ? $t('settings.confirm_panic')
                : $t('settings.confirm_quit')}
            </p>
            <div class="confirm-actions">
              <button
                type="button"
                class="confirm-cancel-btn"
                on:click={() => (pendingConfirm = null)}
              >
                {$t('common.cancel')}
              </button>
              <button type="button" class="danger-btn" on:click={executeConfirmedAction}>
                {pendingConfirm === 'panic'
                  ? $t('settings.restore_defaults')
                  : $t('settings.quit_btn')}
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
    width: 680px;
    max-width: calc(100vw - 32px);
    max-height: 86vh;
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

  .modal-body {
    padding: 20px;
    display: flex;
    flex-direction: column;
    gap: 18px;
    overflow-y: auto;
  }

  .setting-section {
    display: flex;
    flex-direction: column;
    gap: 9px;
  }

  .section-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .section-title {
    font-size: 11px;
    font-weight: 800;
    color: var(--text-secondary, #9CA3AF);
    letter-spacing: 0.5px;
    text-transform: uppercase;
  }

  .text-red {
    color: var(--color-accent-danger, #EF4444);
  }

  .setting-card,
  .danger-card {
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-md, 6px);
    padding: 13px 16px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }

  .danger-card {
    border-color: rgba(239, 68, 68, 0.45);
    background: var(--color-accent-danger-subtle);
  }

  .card-left {
    display: flex;
    flex-direction: column;
    gap: 3px;
    flex: 1;
    min-width: 0;
  }

  .card-label {
    font-size: 13px;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
  }

  .card-desc {
    font-size: 11.5px;
    color: var(--text-secondary, #9CA3AF);
    line-height: 1.4;
  }

  .badge {
    padding: 4px 8px;
    border-radius: var(--radius-sm, 4px);
    font-size: 10.5px;
    font-weight: 700;
    white-space: nowrap;
  }

  .active-badge {
    background: var(--color-accent-success-subtle);
    border: 1px solid var(--color-accent-success, #00E599);
    color: var(--color-accent-success, #00E599);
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
    background-color: var(--bg-app, #111317);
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
    border-color: var(--color-accent-brand, #FF5200);
  }

  .toggle-switch input:checked + .toggle-slider:before {
    transform: translateX(18px);
    background-color: var(--color-accent-brand, #FF5200);
  }

  .toggle-switch input:focus-visible + .toggle-slider {
    outline: 2px solid var(--focus-ring-color, #FF5200);
    outline-offset: 2px;
  }

  .quantum-select-wrapper,
  .device-select-wrapper {
    width: 280px;
    flex-shrink: 0;
  }

  .danger-btn {
    padding: 8px 15px;
    min-height: 34px;
    background: var(--color-accent-danger, #EF4444);
    border: none;
    border-radius: var(--radius-sm, 4px);
    color: #FFFFFF;
    font-size: 11px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    white-space: nowrap;
    transition: background-color var(--transition-fast);
    flex-shrink: 0;
  }

  .danger-btn:hover {
    background: var(--color-accent-danger-hover, #DC2626);
  }

  .lang-selector {
    display: flex;
    gap: 4px;
    background: var(--bg-app, #111317);
    padding: 3px;
    border-radius: var(--radius-sm, 4px);
    border: 1px solid var(--border-subtle, #272B35);
    flex-shrink: 0;
  }

  .lang-pill {
    padding: 6px 13px;
    background: transparent;
    border: 1px solid transparent;
    border-radius: var(--radius-xs, 3px);
    color: var(--text-secondary, #9CA3AF);
    font-size: 11px;
    font-weight: 700;
    font-family: var(--font-sans);
    cursor: pointer;
    transition: color var(--transition-fast), background-color var(--transition-fast), border-color var(--transition-fast);
    white-space: nowrap;
  }

  .lang-pill:hover {
    color: var(--text-primary, #F3F4F6);
  }

  .lang-pill.active {
    background: var(--bg-elevated, #262B36);
    color: var(--color-accent-brand, #FF5200);
    border-color: var(--border-strong, #363C4A);
  }

  .version-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 10px 14px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    font-size: 11.5px;
    color: var(--text-secondary, #9CA3AF);
  }

  .version-label {
    font-weight: 700;
  }

  .version-val {
    color: var(--text-primary, #F3F4F6);
    font-weight: 600;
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
    width: 380px;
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

  .confirm-cancel-btn:hover {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--border-strong, #363C4A);
  }
</style>
