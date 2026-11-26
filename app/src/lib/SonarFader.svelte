<script context="module" lang="ts">
  export function volumeToDb(vol: number): string {
    if (vol <= 0) return '-∞ dB';
    const db = 20 * Math.log10(vol / 100);
    return (db >= 0 ? '+' : '') + db.toFixed(1) + ' dB';
  }
</script>

<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { ChannelMeter } from '../types';
  import { t } from './i18n';

  export let value: number = 100; // 0 to 150
  export let meter: ChannelMeter | undefined = undefined;
  export let accentColor: string = '#FF5200';
  export let disabled: boolean = false;
  export let ariaLabel: string = '';
  export let onChange: ((val: number) => void) | undefined = undefined;
  export let onDragStateChange: ((dragging: boolean) => void) | undefined = undefined;

  let trackEl: HTMLElement | null = null;
  let isDragging = false;
  let localValue = value;
  let rafId: number | null = null;
  let pendingValue: number | null = null;

  function scheduleEmit(val: number, immediate = false) {
    if (!onChange) return;
    pendingValue = val;
    if (immediate) {
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
      onChange(val);
      pendingValue = null;
      return;
    }
    if (rafId === null) {
      rafId = requestAnimationFrame(() => {
        rafId = null;
        if (pendingValue !== null && onChange) {
          onChange(pendingValue);
          pendingValue = null;
        }
      });
    }
  }

  onDestroy(() => {
    if (rafId !== null) cancelAnimationFrame(rafId);
  });

  $: if (!isDragging) {
    localValue = value;
  }

  $: displayDb = volumeToDb(localValue);
  $: sliderPositionPct = Math.min(100, Math.max(0, (localValue / 150) * 100));

  // Meter scale: -60 dBFS to 0 dBFS mapped to 0% - 100%
  $: peakDbfs = meter?.peak_dbfs ?? -100;
  $: rmsDbfs = meter?.rms_dbfs ?? -100;
  $: peakNorm = meter ? Math.max(0, Math.min(100, ((peakDbfs + 60) / 60) * 100)) : 0;
  $: rmsNorm = meter ? Math.max(0, Math.min(100, ((rmsDbfs + 60) / 60) * 100)) : 0;
  $: isClipping = peakDbfs >= -1.0;
  $: isHot = peakDbfs >= -6.0 && !isClipping;
  $: activeMeterColor = isClipping ? '#EF4444' : isHot ? '#F59E0B' : accentColor;

  function updateFromPointer(clientY: number) {
    if (!trackEl || disabled) return;
    const rect = trackEl.getBoundingClientRect();
    if (rect.height <= 0) return;

    const offset = rect.bottom - clientY;
    const ratio = Math.max(0, Math.min(1, offset / rect.height));
    const newVal = Math.round(ratio * 150);

    if (newVal !== localValue) {
      localValue = newVal;
      value = newVal;
      scheduleEmit(newVal, false);
    }
  }

  function handlePointerDown(e: PointerEvent) {
    if (disabled || e.button !== 0) return;
    isDragging = true;
    onDragStateChange?.(true);
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    updateFromPointer(e.clientY);
  }

  function handlePointerMove(e: PointerEvent) {
    if (!isDragging) return;
    updateFromPointer(e.clientY);
  }

  function handlePointerUp(e: PointerEvent) {
    if (!isDragging) return;
    isDragging = false;
    onDragStateChange?.(false);
    try {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {
      // Ignored if capture already released
    }
    scheduleEmit(localValue, true);
  }

  function handleDoubleClick() {
    if (disabled) return;
    localValue = 100;
    value = 100;
    scheduleEmit(100, true);
  }

  function handleWheel(e: WheelEvent) {
    if (disabled) return;
    e.preventDefault();
    const delta = e.deltaY < 0 ? 2 : -2;
    const newVal = Math.max(0, Math.min(150, localValue + delta));
    if (newVal !== localValue) {
      localValue = newVal;
      value = newVal;
      scheduleEmit(newVal, false);
    }
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (disabled) return;
    let step = 0;
    if (e.key === 'ArrowUp' || e.key === 'ArrowRight') step = e.shiftKey ? 5 : 1;
    else if (e.key === 'ArrowDown' || e.key === 'ArrowLeft') step = e.shiftKey ? -5 : -1;
    else if (e.key === 'Home') {
      e.preventDefault();
      localValue = 150;
      value = 150;
      scheduleEmit(150, true);
      return;
    } else if (e.key === 'End') {
      e.preventDefault();
      localValue = 0;
      value = 0;
      scheduleEmit(0, true);
      return;
    }

    if (step !== 0) {
      e.preventDefault();
      const newVal = Math.max(0, Math.min(150, localValue + step));
      if (newVal !== localValue) {
        localValue = newVal;
        value = newVal;
        scheduleEmit(newVal, true);
      }
    }
  }
</script>

<div
  class="sonar-fader"
  dir="ltr"
  class:disabled
  class:is-dragging={isDragging}
  on:wheel={handleWheel}
>
  <div class="fader-bay">
    <!-- Scale Ticks Left -->
    <div class="scale-ticks" aria-hidden="true">
      <div class="tick-label top" style="bottom: 100%;">+3.5</div>
      <div class="tick-label zero" style="bottom: 66.7%;">0</div>
      <div class="tick-label" style="bottom: 33.3%;">-6</div>
      <div class="tick-label" style="bottom: 16.7%;">-12</div>
      <div class="tick-label bottom" style="bottom: 0%;">-∞</div>
    </div>

    <!-- Active Fader Rail & Thumb -->
    <!-- svelte-ignore a11y-no-static-element-interactions -->
    <div
      class="fader-track-rail"
      bind:this={trackEl}
      on:pointerdown={handlePointerDown}
      on:pointermove={handlePointerMove}
      on:pointerup={handlePointerUp}
      on:pointercancel={handlePointerUp}
      on:dblclick={handleDoubleClick}
      on:keydown={handleKeyDown}
      role="slider"
      tabindex={disabled ? -1 : 0}
      aria-orientation="vertical"
      aria-label={ariaLabel || $t('mixer.fader')}
      aria-valuemin="0"
      aria-valuemax="150"
      aria-valuenow={localValue}
      aria-valuetext="{localValue}% ({displayDb})"
      aria-disabled={disabled}
    >
      <div class="unity-gain-line" style="bottom: 66.7%;" aria-hidden="true"></div>

      <div class="rail-slot">
        <div
          class="rail-fill"
          style="height: {sliderPositionPct}%; background-color: {accentColor};"
        ></div>
      </div>

      <div class="fader-thumb" style="bottom: calc({sliderPositionPct}% - 9px);">
        <div class="thumb-grip-line" style="background-color: {accentColor};"></div>
      </div>
    </div>

    <!-- Matte Segmented Channel-Colored Level Meter -->
    <div class="fader-meter" aria-hidden="true">
      <div class="clip-indicator" class:clipped={isClipping}></div>
      <div class="meter-channel-bar">
        <div
          class="meter-level rms"
          style="height: {rmsNorm}%; background-color: {activeMeterColor};"
        ></div>
        <div class="meter-segments-overlay"></div>
        {#if peakNorm > 1}
          <div
            class="meter-peak-marker"
            style="bottom: {peakNorm}%; background-color: {isClipping ? '#EF4444' : isHot ? '#F59E0B' : '#F3F4F6'};"
          ></div>
        {/if}
      </div>
    </div>
  </div>

  <div class="readout-block numeric-ltr" dir="ltr">
    <span class="db-val">{displayDb}</span>
    <span class="pct-val">{localValue}%</span>
  </div>
</div>

<style>
  .sonar-fader {
    display: flex;
    flex-direction: column;
    align-items: center;
    width: 68px;
    user-select: none;
    font-family: var(--font-sans);
    direction: ltr;
  }

  .fader-bay {
    display: flex;
    align-items: stretch;
    justify-content: center;
    gap: 7px;
    height: 176px;
    position: relative;
    padding: 6px 0;
  }

  .scale-ticks {
    position: relative;
    width: 24px;
    height: 100%;
  }

  .tick-label {
    position: absolute;
    right: 2px;
    transform: translateY(50%);
    font-size: 9.5px;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    color: var(--text-muted, #7C8594);
    line-height: 1;
    pointer-events: none;
  }

  .tick-label.zero {
    color: var(--text-primary, #F3F4F6);
    font-weight: 700;
  }

  .fader-track-rail {
    position: relative;
    width: 24px;
    height: 100%;
    cursor: pointer;
    touch-action: none;
    outline: none;
  }

  .fader-track-rail:focus-visible .fader-thumb {
    outline: 2px solid var(--focus-ring-color, #FF5200);
    outline-offset: 2px;
  }

  .unity-gain-line {
    position: absolute;
    left: -2px;
    right: -2px;
    height: 1px;
    background: var(--border-strong, #363C4A);
    pointer-events: none;
    z-index: 1;
  }

  .rail-slot {
    position: absolute;
    left: 50%;
    top: 0;
    bottom: 0;
    width: 5px;
    transform: translateX(-50%);
    background: var(--bg-app, #111317);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: 3px;
    overflow: hidden;
  }

  .rail-fill {
    position: absolute;
    bottom: 0;
    left: 0;
    right: 0;
    opacity: 0.65;
    pointer-events: none;
  }

  .fader-thumb {
    position: absolute;
    left: 50%;
    transform: translateX(-50%);
    width: 24px;
    height: 18px;
    background: #E5E7EB;
    border: 1px solid var(--bg-app, #111317);
    border-radius: 3px;
    box-shadow: var(--shadow-depth-sm);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 5;
    pointer-events: none;
  }

  .is-dragging .fader-thumb {
    background: #FFFFFF;
  }

  .thumb-grip-line {
    width: 14px;
    height: 2px;
    border-radius: 1px;
  }

  .fader-meter {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    width: 8px;
    height: 100%;
  }

  .clip-indicator {
    width: 6px;
    height: 4px;
    border-radius: 1px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    transition: background-color 60ms ease-out;
  }

  .clip-indicator.clipped {
    background: var(--color-accent-danger, #EF4444);
    border-color: var(--color-accent-danger, #EF4444);
  }

  .meter-channel-bar {
    position: relative;
    width: 8px;
    flex: 1;
    background: var(--bg-app, #111317);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: 2px;
    overflow: hidden;
  }

  .meter-level.rms {
    position: absolute;
    bottom: 0;
    left: 0;
    right: 0;
    opacity: 0.88;
    transition: height 50ms linear;
  }

  /* Matte segmented LED bar slits */
  .meter-segments-overlay {
    position: absolute;
    inset: 0;
    background-image: repeating-linear-gradient(
      to top,
      transparent 0px,
      transparent 4px,
      rgba(17, 19, 23, 0.85) 4px,
      rgba(17, 19, 23, 0.85) 6px
    );
    pointer-events: none;
    z-index: 1;
  }

  .meter-peak-marker {
    position: absolute;
    left: 0;
    right: 0;
    height: 2px;
    z-index: 2;
  }

  .readout-block {
    display: flex;
    flex-direction: column;
    align-items: center;
    margin-top: 6px;
    gap: 1px;
    direction: ltr;
    unicode-bidi: isolate;
  }

  .db-val {
    font-size: 11.5px;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    font-weight: 700;
    color: var(--text-primary, #F3F4F6);
  }

  .pct-val {
    font-size: 10.5px;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    color: var(--text-secondary, #9CA3AF);
  }

  .disabled {
    opacity: 0.42;
    pointer-events: none;
  }
</style>
