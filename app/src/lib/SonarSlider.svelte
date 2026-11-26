<script lang="ts">
  import { t } from './i18n';

  export let value: number = 0;
  export let min: number = 0;
  export let max: number = 100;
  export let step: number = 1;
  export let centerDetent: boolean = false;
  export let defaultValue: number | undefined = undefined;
  export let unit: string = '';
  export let label: string = '';
  export let ariaLabel: string = '';
  export let accentColor: string = '#FF5200';
  export let leftColor: string = '';
  export let rightColor: string = '';
  export let zoneStart: number | null = null;
  export let zoneEnd: number | null = null;
  export let zoneColor: string = 'rgba(255, 82, 0, 0.24)';
  export let disabled: boolean = false;
  export let size: 'sm' | 'md' = 'md';
  export let onChange: ((val: number) => void) | undefined = undefined;
  export let onCommit: ((val: number) => void) | undefined = undefined;
  export let onDragStateChange: ((dragging: boolean) => void) | undefined = undefined;

  let trackEl: HTMLElement | null = null;
  let isDragging = false;
  let localValue = value;

  $: if (!isDragging) {
    localValue = value;
  }

  $: stepDecimals = step < 1 ? Math.max(1, String(step).split('.')[1]?.length ?? 1) : 0;

  function roundStep(val: number): number {
    if (step <= 0) return val;
    const stepped = Math.round((val - min) / step) * step + min;
    const clamped = Math.max(min, Math.min(max, stepped));
    return Number(clamped.toFixed(stepDecimals));
  }

  // Always clamp defaultValue strictly inside [min, max]
  $: resolvedDefault = (() => {
    const raw = defaultValue !== undefined ? defaultValue : centerDetent ? 0 : min;
    return roundStep(Math.min(max, Math.max(min, raw)));
  })();

  $: range = max - min;
  $: normalizedPos = range > 0 ? Math.max(0, Math.min(1, (localValue - min) / range)) : 0;
  $: thumbPercent = normalizedPos * 100;

  // Center detent fill calculations
  $: centerNorm = range > 0 ? Math.max(0, Math.min(1, (0 - min) / range)) : 0.5;
  $: centerPercent = centerNorm * 100;
  $: fillLeft = centerDetent ? Math.min(centerPercent, thumbPercent) : 0;
  $: fillWidth = centerDetent ? Math.abs(thumbPercent - centerPercent) : thumbPercent;

  // Dynamic fill & thumb color supporting dual-color tracks (e.g. ChatMix Game <-> Chat)
  $: activeFillColor = (() => {
    if (centerDetent && leftColor && rightColor) {
      if (localValue < 0) return leftColor;
      if (localValue > 0) return rightColor;
      return accentColor;
    }
    return accentColor;
  })();

  // Optional highlight zone geometry (e.g. 70-100% Voice-Only Isolation Zone)
  $: hasZone = zoneStart !== null && zoneEnd !== null && range > 0 && zoneEnd > zoneStart;
  $: zoneLeftPct = hasZone ? Math.max(0, Math.min(100, (((zoneStart as number) - min) / range) * 100)) : 0;
  $: zoneWidthPct = hasZone
    ? Math.max(0, Math.min(100 - zoneLeftPct, (((zoneEnd as number) - (zoneStart as number)) / range) * 100))
    : 0;

  function updateFromClientX(clientX: number) {
    if (!trackEl || disabled) return;
    const rect = trackEl.getBoundingClientRect();
    if (rect.width <= 0) return;

    const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    let rawVal = min + ratio * range;

    rawVal = roundStep(rawVal);

    // Snap cleanly to 0 if centerDetent and within 3% deadzone
    if (centerDetent && min < 0 && max > 0 && Math.abs(rawVal) <= Math.abs(range * 0.03)) {
      rawVal = 0;
    }

    rawVal = Math.max(min, Math.min(max, rawVal));

    if (rawVal !== localValue) {
      localValue = rawVal;
      value = rawVal;
      onChange?.(rawVal);
    }
  }

  function handlePointerDown(e: PointerEvent) {
    if (disabled || e.button !== 0) return;
    isDragging = true;
    onDragStateChange?.(true);
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    updateFromClientX(e.clientX);
  }

  function handlePointerMove(e: PointerEvent) {
    if (!isDragging) return;
    updateFromClientX(e.clientX);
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
    onCommit?.(localValue);
  }

  function handleDoubleClick() {
    if (disabled) return;
    localValue = resolvedDefault;
    value = resolvedDefault;
    onChange?.(resolvedDefault);
    onCommit?.(resolvedDefault);
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (disabled) return;
    let delta = 0;
    if (e.key === 'ArrowRight' || e.key === 'ArrowUp') delta = e.shiftKey ? step * 5 : step;
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') delta = e.shiftKey ? -step * 5 : -step;
    else if (e.key === 'Home') {
      e.preventDefault();
      localValue = min;
      value = min;
      onChange?.(min);
      onCommit?.(min);
      return;
    } else if (e.key === 'End') {
      e.preventDefault();
      localValue = max;
      value = max;
      onChange?.(max);
      onCommit?.(max);
      return;
    }

    if (delta !== 0) {
      e.preventDefault();
      const newVal = roundStep(Math.max(min, Math.min(max, localValue + delta)));
      if (newVal !== localValue) {
        localValue = newVal;
        value = newVal;
        onChange?.(newVal);
        onCommit?.(newVal);
      }
    }
  }

  function formatValue(v: number): string {
    const trimmedUnit = unit.trim();
    let str = stepDecimals > 0 ? v.toFixed(stepDecimals) : String(Math.round(v));
    if (trimmedUnit === 'dB' && v > 0) str = '+' + str;
    if (!trimmedUnit) return str;
    if (trimmedUnit === '%' || trimmedUnit === ':1') return `${str}${trimmedUnit}`;
    return `${str} ${trimmedUnit}`;
  }
</script>

<div class="sonar-slider-container {size}" class:disabled class:is-dragging={isDragging}>
  {#if label || $$slots.label}
    <div class="slider-header">
      <span class="slider-label">
        {#if $$slots.label}<slot name="label" />{:else}{label}{/if}
      </span>
      <span class="slider-value numeric-ltr" dir="ltr" style="color: {activeFillColor};">
        {formatValue(localValue)}
      </span>
    </div>
  {/if}

  <!-- svelte-ignore a11y-no-static-element-interactions -->
  <div
    class="slider-track-rail"
    dir="ltr"
    bind:this={trackEl}
    on:pointerdown={handlePointerDown}
    on:pointermove={handlePointerMove}
    on:pointerup={handlePointerUp}
    on:pointercancel={handlePointerUp}
    on:dblclick={handleDoubleClick}
    on:keydown={handleKeyDown}
    role="slider"
    tabindex={disabled ? -1 : 0}
    aria-label={ariaLabel || label || $t('mixer.fader')}
    aria-valuemin={min}
    aria-valuemax={max}
    aria-valuenow={localValue}
    aria-valuetext={formatValue(localValue)}
    aria-disabled={disabled}
  >
    <div class="rail-slot">
      {#if hasZone}
        <div
          class="rail-zone"
          style="left: {zoneLeftPct}%; width: {zoneWidthPct}%; background-color: {zoneColor};"
          aria-hidden="true"
        ></div>
      {/if}

      <div
        class="rail-fill"
        style="left: {fillLeft}%; width: {fillWidth}%; background-color: {activeFillColor};"
      ></div>

      {#if centerDetent}
        <div class="center-detent-marker" style="left: {centerPercent}%;" aria-hidden="true"></div>
      {/if}
    </div>

    <div class="slider-thumb" style="left: {thumbPercent}%;">
      <div class="thumb-groove" style="background-color: {activeFillColor};"></div>
    </div>
  </div>
</div>

<style>
  .sonar-slider-container {
    display: flex;
    flex-direction: column;
    gap: 5px;
    width: 100%;
    user-select: none;
    font-family: var(--font-sans);
  }

  .slider-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 11.5px;
  }

  .slider-label {
    color: var(--text-secondary, #9CA3AF);
    font-weight: 600;
  }

  .slider-value {
    direction: ltr;
    unicode-bidi: isolate;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    font-size: 11.5px;
    font-weight: 700;
    flex-shrink: 0;
  }

  .slider-track-rail {
    position: relative;
    width: 100%;
    height: 20px;
    display: flex;
    align-items: center;
    cursor: pointer;
    touch-action: none;
    outline: none;
    direction: ltr;
  }

  .slider-track-rail:focus-visible .slider-thumb {
    outline: 2px solid var(--focus-ring-color, #FF5200);
    outline-offset: 2px;
  }

  .rail-slot {
    position: relative;
    width: 100%;
    height: 5px;
    background: var(--bg-app, #111317);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: 3px;
    overflow: hidden;
  }

  .rail-zone {
    position: absolute;
    top: 0;
    bottom: 0;
    border-left: 1px solid rgba(255, 255, 255, 0.25);
    pointer-events: none;
  }

  .rail-fill {
    position: absolute;
    top: 0;
    bottom: 0;
    border-radius: 2px;
    opacity: 0.92;
    pointer-events: none;
  }

  .center-detent-marker {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    transform: translateX(-50%);
    background: var(--text-secondary, #9CA3AF);
    z-index: 1;
    pointer-events: none;
  }

  .slider-thumb {
    position: absolute;
    top: 50%;
    transform: translate(-50%, -50%);
    width: 13px;
    height: 17px;
    background: #E5E7EB;
    border: 1px solid var(--bg-app, #111317);
    border-radius: 3px;
    box-shadow: var(--shadow-depth-sm);
    display: flex;
    align-items: center;
    justify-content: center;
    pointer-events: none;
    z-index: 2;
  }

  .is-dragging .slider-thumb {
    background: #FFFFFF;
  }

  .thumb-groove {
    width: 2px;
    height: 9px;
    border-radius: 1px;
  }

  .sm .slider-track-rail {
    height: 16px;
  }

  .sm .rail-slot {
    height: 4px;
  }

  .sm .slider-thumb {
    width: 11px;
    height: 14px;
  }

  .sm .thumb-groove {
    height: 7px;
  }

  .disabled {
    opacity: 0.42;
    pointer-events: none;
  }
</style>
