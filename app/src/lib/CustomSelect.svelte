<script context="module" lang="ts">
  export interface SelectOption {
    value: string;
    label: string;
    icon?: string;
    badge?: string;
  }
</script>

<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { t } from './i18n';

  export let value: string = '';
  export let options: SelectOption[] = [];
  export let placeholder: string = '';
  export let disabled: boolean = false;
  export let size: 'sm' | 'md' = 'md';
  export let accentColor: string = 'var(--color-accent-brand, #FF5200)';
  export let ariaLabel: string = '';
  export let dropdownAlign: 'start' | 'end' = 'start';
  export let dropdownMinWidth: string = '';
  export let onChange: ((val: string) => void) | undefined = undefined;

  let isOpen = false;
  let containerEl: HTMLElement | null = null;
  let triggerEl: HTMLButtonElement | null = null;
  let focusedIndex = -1;

  $: selectedOption = options.find((o) => o.value === value);
  $: resolvedPlaceholder = placeholder || $t('common.select_placeholder');

  function toggleOpen() {
    if (disabled) return;
    isOpen = !isOpen;
    if (isOpen) {
      focusedIndex = options.findIndex((o) => o.value === value);
      if (focusedIndex < 0 && options.length > 0) focusedIndex = 0;
    }
  }

  function selectOption(opt: SelectOption) {
    if (disabled) return;
    value = opt.value;
    isOpen = false;
    onChange?.(opt.value);
    triggerEl?.focus();
  }

  function handleKeyDown(event: KeyboardEvent) {
    if (disabled) return;

    if (!isOpen) {
      if (
        event.key === 'ArrowDown' ||
        event.key === 'ArrowUp' ||
        event.key === 'Enter' ||
        event.key === ' '
      ) {
        event.preventDefault();
        isOpen = true;
        focusedIndex = options.findIndex((o) => o.value === value);
        if (focusedIndex < 0 && options.length > 0) focusedIndex = 0;
      }
      return;
    }

    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      isOpen = false;
      triggerEl?.focus();
      return;
    }

    if (event.key === 'Tab') {
      isOpen = false;
      return;
    }

    if (options.length === 0) return;

    if (event.key === 'ArrowDown') {
      event.preventDefault();
      focusedIndex = (focusedIndex + 1) % options.length;
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      focusedIndex = (focusedIndex - 1 + options.length) % options.length;
    } else if (event.key === 'Home') {
      event.preventDefault();
      focusedIndex = 0;
    } else if (event.key === 'End') {
      event.preventDefault();
      focusedIndex = options.length - 1;
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      if (focusedIndex >= 0 && focusedIndex < options.length) {
        selectOption(options[focusedIndex]);
      }
    }
  }

  function handleClickOutside(event: MouseEvent) {
    if (containerEl && !containerEl.contains(event.target as Node)) {
      isOpen = false;
    }
  }

  onMount(() => {
    window.addEventListener('click', handleClickOutside);
  });

  onDestroy(() => {
    if (typeof window !== 'undefined') {
      window.removeEventListener('click', handleClickOutside);
    }
  });
</script>

<!-- svelte-ignore a11y-no-static-element-interactions -->
<div
  class="custom-select-container {size}"
  class:is-open={isOpen}
  class:is-disabled={disabled}
  style="--select-accent: {accentColor};"
  bind:this={containerEl}
  on:keydown={handleKeyDown}
>
  <button
    bind:this={triggerEl}
    type="button"
    class="select-trigger"
    aria-haspopup="listbox"
    aria-expanded={isOpen}
    aria-disabled={disabled}
    aria-label={ariaLabel || undefined}
    title={selectedOption ? selectedOption.label : resolvedPlaceholder}
    {disabled}
    on:click={toggleOpen}
  >
    <div class="selected-content">
      {#if selectedOption?.icon}
        <span class="opt-icon" aria-hidden="true">{selectedOption.icon}</span>
      {/if}
      <span class="opt-label" class:placeholder={!selectedOption}>
        {selectedOption ? selectedOption.label : resolvedPlaceholder}
      </span>
      {#if selectedOption?.badge}
        <span class="opt-badge">{selectedOption.badge}</span>
      {/if}
    </div>
    <svg
      class="chevron"
      class:rotate={isOpen}
      aria-hidden="true"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="2"
      stroke-linecap="round"
      stroke-linejoin="round"
    >
      <polyline points="6 9 12 15 18 9"></polyline>
    </svg>
  </button>

  {#if isOpen}
    <div
      class="select-dropdown"
      class:align-end={dropdownAlign === 'end'}
      style={dropdownMinWidth ? `min-width: ${dropdownMinWidth};` : ''}
      role="listbox"
    >
      {#each options as opt, i}
        <!-- svelte-ignore a11y-click-events-have-key-events -->
        <div
          role="option"
          tabindex="-1"
          aria-selected={opt.value === value}
          class="select-option"
          class:is-selected={opt.value === value}
          class:is-focused={i === focusedIndex}
          on:click={() => selectOption(opt)}
          on:pointerenter={() => (focusedIndex = i)}
        >
          <div class="option-left">
            {#if opt.icon}
              <span class="opt-icon" aria-hidden="true">{opt.icon}</span>
            {/if}
            <span class="option-name" title={opt.label}>{opt.label}</span>
            {#if opt.badge}
              <span class="opt-badge">{opt.badge}</span>
            {/if}
          </div>
          {#if opt.value === value}
            <svg
              class="check-icon"
              aria-hidden="true"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2.5"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <polyline points="20 6 9 17 4 12"></polyline>
            </svg>
          {/if}
        </div>
      {/each}
      {#if options.length === 0}
        <div class="select-empty">{$t('common.no_options')}</div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .custom-select-container {
    position: relative;
    width: 100%;
    user-select: none;
    font-family: var(--font-sans);
  }

  .select-trigger {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    color: var(--text-primary, #F3F4F6);
    cursor: pointer;
    font-weight: 500;
    font-family: var(--font-sans);
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
    text-align: start;
    box-sizing: border-box;
  }

  .sm .select-trigger {
    padding: 5px 9px;
    height: 34px;
    font-size: 12px;
  }

  .md .select-trigger {
    padding: 7px 11px;
    height: 36px;
    font-size: 12.5px;
  }

  .select-trigger:hover:not(:disabled) {
    background: var(--bg-elevated, #262B36);
    border-color: var(--border-strong, #363C4A);
  }

  .select-trigger:focus-visible {
    border-color: var(--select-accent, #FF5200);
  }

  .is-open .select-trigger {
    border-color: var(--select-accent, #FF5200);
    background: var(--bg-elevated, #262B36);
  }

  .is-disabled .select-trigger {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .selected-content {
    display: flex;
    align-items: center;
    gap: 7px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    flex: 1;
    min-width: 0;
  }

  .opt-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .opt-label.placeholder {
    color: var(--text-secondary, #9CA3AF);
  }

  .opt-icon {
    font-size: 13px;
    line-height: 1;
    display: inline-flex;
    align-items: center;
  }

  .opt-badge {
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    padding: 1px 5px;
    border-radius: var(--radius-xs, 3px);
    background: var(--bg-panel, #181B21);
    color: var(--select-accent, #FF5200);
    border: 1px solid var(--border-strong, #363C4A);
  }

  .chevron {
    width: 14px;
    height: 14px;
    color: var(--text-secondary, #9CA3AF);
    transition: transform var(--transition-fast), color var(--transition-fast);
    flex-shrink: 0;
    margin-inline-start: 6px;
  }

  .chevron.rotate {
    transform: rotate(180deg);
    color: var(--select-accent, #FF5200);
  }

  .select-dropdown {
    position: absolute;
    top: calc(100% + 4px);
    inset-inline-start: 0;
    min-width: 100%;
    max-width: 320px;
    background: var(--bg-panel, #181B21);
    border: 1px solid var(--border-strong, #363C4A);
    border-radius: var(--radius-md, 6px);
    box-shadow: var(--shadow-depth-lg);
    max-height: 240px;
    overflow-y: auto;
    z-index: 250;
    padding: 4px;
    box-sizing: border-box;
  }

  .select-dropdown.align-end {
    inset-inline-start: auto;
    inset-inline-end: 0;
  }

  .select-option {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 7px 9px;
    border-radius: var(--radius-sm, 4px);
    color: var(--text-primary, #F3F4F6);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    text-align: start;
    transition: background-color var(--transition-fast);
  }

  .select-option:hover,
  .select-option.is-focused {
    background: var(--bg-elevated, #262B36);
  }

  .select-option.is-selected {
    background: var(--bg-well, #20242D);
    color: var(--select-accent, #FF5200);
    font-weight: 700;
  }

  .option-left {
    display: flex;
    align-items: center;
    gap: 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }

  .option-name {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .check-icon {
    width: 14px;
    height: 14px;
    color: var(--select-accent, #FF5200);
    flex-shrink: 0;
    margin-inline-start: 8px;
  }

  .select-empty {
    padding: 12px;
    text-align: center;
    font-size: 12px;
    color: var(--text-secondary, #9CA3AF);
  }
</style>
