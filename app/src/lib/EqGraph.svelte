<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import type { EqConfig, EqBand, FilterType, ChannelMeter } from '../types';
  import CustomSelect, { type SelectOption } from './CustomSelect.svelte';
  import { RotateCcw } from '@lucide/svelte';
  import { t, locale } from './i18n';

  export let eqConfig: EqConfig;
  export let meter: ChannelMeter | undefined = undefined;
  export let accentColor: string = '#00E599';
  export let onChange: (config: EqConfig) => void;
  export let onDragStateChange: ((dragging: boolean) => void) | undefined = undefined;

  let containerEl: HTMLElement | null = null;
  let canvas: HTMLCanvasElement | null = null;
  let ctx: CanvasRenderingContext2D | null = null;
  let selectedBandIndex: number = 0;
  let hoveredBandIndex: number = -1;
  let isDragging = false;
  let resizeObserver: ResizeObserver | null = null;

  // Local working copy for zero-snap 60fps pointer dragging (preserving input_gain_db!)
  let localEq: EqConfig = cloneEq(eqConfig);
  let lastSyncedJson = JSON.stringify(eqConfig);
  let throttleTimer: ReturnType<typeof setTimeout> | null = null;
  let lastEmitAt = 0;

  function cloneEq(cfg: EqConfig): EqConfig {
    return {
      enabled: cfg?.enabled ?? true,
      bass_db: cfg?.bass_db ?? 0,
      voice_db: cfg?.voice_db ?? 0,
      treble_db: cfg?.treble_db ?? 0,
      input_gain_db: cfg?.input_gain_db ?? 0,
      bands: (cfg?.bands || []).map((b) => ({ ...b })),
    };
  }

  $: {
    const incomingJson = JSON.stringify(eqConfig);
    if (!isDragging && incomingJson !== lastSyncedJson) {
      localEq = cloneEq(eqConfig);
      lastSyncedJson = incomingJson;
      if (localEq.bands.length === 0) {
        selectedBandIndex = 0;
      } else if (selectedBandIndex >= localEq.bands.length) {
        selectedBandIndex = 0;
      }
      draw();
    }
  }

  function emitChange(immediate = false) {
    lastSyncedJson = JSON.stringify(localEq);
    const now = Date.now();
    if (immediate || now - lastEmitAt >= 40) {
      if (throttleTimer) {
        clearTimeout(throttleTimer);
        throttleTimer = null;
      }
      lastEmitAt = now;
      onChange(cloneEq(localEq));
    } else if (!throttleTimer) {
      const remaining = 40 - (now - lastEmitAt);
      throttleTimer = setTimeout(() => {
        throttleTimer = null;
        lastEmitAt = Date.now();
        onChange(cloneEq(localEq));
      }, remaining);
    }
  }

  const MIN_FREQ = 20;
  const MAX_FREQ = 20000;
  const MIN_GAIN = -12;
  const MAX_GAIN = 12;

  function isGainLockedFilter(ft: FilterType): boolean {
    return ft === 'high_pass' || ft === 'low_pass' || ft === 'notch';
  }

  function freqToX(freq: number, width: number): number {
    const logMin = Math.log10(MIN_FREQ);
    const logMax = Math.log10(MAX_FREQ);
    return (
      ((Math.log10(Math.max(MIN_FREQ, Math.min(MAX_FREQ, freq))) - logMin) / (logMax - logMin)) *
      width
    );
  }

  function xToFreq(x: number, width: number): number {
    const logMin = Math.log10(MIN_FREQ);
    const logMax = Math.log10(MAX_FREQ);
    const clampedX = Math.max(0, Math.min(width, x));
    return Math.pow(10, logMin + (clampedX / width) * (logMax - logMin));
  }

  function gainToY(gain: number, height: number): number {
    const clamped = Math.max(MIN_GAIN, Math.min(MAX_GAIN, gain));
    return height / 2 - (clamped / MAX_GAIN) * ((height / 2) * 0.8);
  }

  function yToGain(y: number, height: number): number {
    const norm = (height / 2 - y) / ((height / 2) * 0.8);
    return Math.max(MIN_GAIN, Math.min(MAX_GAIN, norm * MAX_GAIN));
  }

  // Exact RBJ Audio EQ Cookbook magnitude response in dB at frequency f
  function computeBiquadGainDb(band: EqBand, f: number, fs = 48000): number {
    if (!band.enabled) return 0;
    if (
      band.gain_db === 0 &&
      band.filter_type !== 'low_pass' &&
      band.filter_type !== 'high_pass' &&
      band.filter_type !== 'notch'
    ) {
      return 0;
    }

    const f0 = Math.max(10, Math.min(fs * 0.49, band.freq_hz));
    const q = Math.max(0.1, band.q);
    const w0 = (2 * Math.PI * f0) / fs;
    const cosW0 = Math.cos(w0);
    const sinW0 = Math.sin(w0);
    const alpha = sinW0 / (2 * q);
    const A = Math.pow(10, band.gain_db / 40);

    let b0 = 1,
      b1 = 0,
      b2 = 0,
      a0 = 1,
      a1 = 0,
      a2 = 0;

    switch (band.filter_type) {
      case 'peak':
        b0 = 1 + alpha * A;
        b1 = -2 * cosW0;
        b2 = 1 - alpha * A;
        a0 = 1 + alpha / A;
        a1 = -2 * cosW0;
        a2 = 1 - alpha / A;
        break;
      case 'low_shelf': {
        const twoSqrtAAlpha = 2 * Math.sqrt(A) * alpha;
        b0 = A * (A + 1 - (A - 1) * cosW0 + twoSqrtAAlpha);
        b1 = 2 * A * (A - 1 - (A + 1) * cosW0);
        b2 = A * (A + 1 - (A - 1) * cosW0 - twoSqrtAAlpha);
        a0 = A + 1 + (A - 1) * cosW0 + twoSqrtAAlpha;
        a1 = -2 * (A - 1 + (A + 1) * cosW0);
        a2 = A + 1 + (A - 1) * cosW0 - twoSqrtAAlpha;
        break;
      }
      case 'high_shelf': {
        const twoSqrtAAlpha = 2 * Math.sqrt(A) * alpha;
        b0 = A * (A + 1 + (A - 1) * cosW0 + twoSqrtAAlpha);
        b1 = -2 * A * (A - 1 + (A + 1) * cosW0);
        b2 = A * (A + 1 + (A - 1) * cosW0 - twoSqrtAAlpha);
        a0 = A + 1 - (A - 1) * cosW0 + twoSqrtAAlpha;
        a1 = 2 * (A - 1 - (A + 1) * cosW0);
        a2 = A + 1 - (A - 1) * cosW0 - twoSqrtAAlpha;
        break;
      }
      case 'notch':
        b0 = 1;
        b1 = -2 * cosW0;
        b2 = 1;
        a0 = 1 + alpha;
        a1 = -2 * cosW0;
        a2 = 1 - alpha;
        break;
      case 'high_pass':
        b0 = (1 + cosW0) / 2;
        b1 = -(1 + cosW0);
        b2 = (1 + cosW0) / 2;
        a0 = 1 + alpha;
        a1 = -2 * cosW0;
        a2 = 1 - alpha;
        break;
      case 'low_pass':
        b0 = (1 - cosW0) / 2;
        b1 = 1 - cosW0;
        b2 = (1 - cosW0) / 2;
        a0 = 1 + alpha;
        a1 = -2 * cosW0;
        a2 = 1 - alpha;
        break;
      default:
        return 0;
    }

    b0 /= a0;
    b1 /= a0;
    b2 /= a0;
    a1 /= a0;
    a2 /= a0;

    const w = (2 * Math.PI * f) / fs;
    const cosW = Math.cos(w);
    const cos2W = Math.cos(2 * w);
    const sinW = Math.sin(w);
    const sin2W = Math.sin(2 * w);

    const numReal = b0 + b1 * cosW + b2 * cos2W;
    const numImag = -b1 * sinW - b2 * sin2W;
    const denReal = 1 + a1 * cosW + a2 * cos2W;
    const denImag = -a1 * sinW - a2 * sin2W;

    const numMagSq = numReal * numReal + numImag * numImag;
    const denMagSq = denReal * denReal + denImag * denImag;

    if (denMagSq < 1e-12) return 0;
    return 10 * Math.log10(Math.max(1e-12, numMagSq / denMagSq));
  }

  function getMacroGainAt(f: number): number {
    let macro = 0;
    if (localEq.bass_db) {
      macro += computeBiquadGainDb(
        { freq_hz: 120, gain_db: localEq.bass_db, q: 0.707, filter_type: 'low_shelf', enabled: true },
        f
      );
    }
    if (localEq.voice_db) {
      macro += computeBiquadGainDb(
        { freq_hz: 1200, gain_db: localEq.voice_db, q: 1.0, filter_type: 'peak', enabled: true },
        f
      );
    }
    if (localEq.treble_db) {
      macro += computeBiquadGainDb(
        { freq_hz: 6000, gain_db: localEq.treble_db, q: 0.707, filter_type: 'high_shelf', enabled: true },
        f
      );
    }
    return macro;
  }

  function calculateOtherBandsAndMacroGain(f: number, excludeIndex: number): number {
    if (!localEq.enabled) return 0;
    let total = getMacroGainAt(f);
    for (let i = 0; i < localEq.bands.length; i++) {
      if (i === excludeIndex) continue;
      total += computeBiquadGainDb(localEq.bands[i], f);
    }
    return total;
  }

  function calculateTotalGain(f: number): number {
    if (!localEq.enabled) return 0;
    let total = getMacroGainAt(f);
    for (const band of localEq.bands) {
      total += computeBiquadGainDb(band, f);
    }
    return total;
  }

  function getBandNodeY(band: EqBand, height: number): number {
    if (!localEq.enabled || isGainLockedFilter(band.filter_type)) {
      return gainToY(0, height);
    }
    const effectiveGain = calculateTotalGain(band.freq_hz);
    return gainToY(effectiveGain, height);
  }

  export function draw() {
    if (!canvas) return;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (width <= 0 || height <= 0) return;

    const dpr = window.devicePixelRatio || 1;
    const targetW = Math.round(width * dpr);
    const targetH = Math.round(height * dpr);
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }

    ctx = canvas.getContext('2d');
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    // 1. Matte Studio Background
    ctx.fillStyle = '#111317';
    ctx.fillRect(0, 0, width, height);

    // 2. Subtle alternating frequency regions
    const regions = [
      { label: $t('eq.zone_sub_bass'), start: 20, end: 60, col: 'rgba(255, 255, 255, 0.008)' },
      { label: $t('eq.zone_bass'), start: 60, end: 250, col: 'rgba(255, 255, 255, 0.018)' },
      { label: $t('eq.zone_low_mids'), start: 250, end: 500, col: 'rgba(255, 255, 255, 0.008)' },
      { label: $t('eq.zone_mid_range'), start: 500, end: 2000, col: 'rgba(255, 255, 255, 0.018)' },
      { label: $t('eq.zone_upper_mids'), start: 2000, end: 6000, col: 'rgba(255, 255, 255, 0.008)' },
      { label: $t('eq.zone_highs'), start: 6000, end: 20000, col: 'rgba(255, 255, 255, 0.018)' },
    ];

    ctx.font = '700 9px "Inter", "IBM Plex Sans Arabic", system-ui, sans-serif';
    ctx.textAlign = 'center';
    for (const r of regions) {
      const x1 = freqToX(r.start, width);
      const x2 = freqToX(r.end, width);
      ctx.fillStyle = r.col;
      ctx.fillRect(x1, 0, x2 - x1, height);

      ctx.fillStyle = '#7C8594';
      ctx.fillText(r.label.toUpperCase(), (x1 + x2) / 2, 14);
    }

    // 3. Horizontal dB Grid lines
    ctx.lineWidth = 1;
    ctx.font = '10px "JetBrains Mono", ui-monospace, monospace';
    ctx.textAlign = 'right';

    for (const db of [-12, -6, 0, 6, 12]) {
      const y = Math.round(gainToY(db, height)) + 0.5;
      ctx.beginPath();
      ctx.strokeStyle = db === 0 ? '#363C4A' : '#20242D';
      ctx.moveTo(0, y);
      ctx.lineTo(width, y);
      ctx.stroke();

      ctx.fillStyle = db === 0 ? '#9CA3AF' : '#7C8594';
      ctx.fillText(`${db > 0 ? '+' : ''}${db} dB`, width - 8, y - 4);
    }

    // Vertical Frequency Grid lines
    const freqs = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
    ctx.textAlign = 'center';
    ctx.font = '10px "JetBrains Mono", ui-monospace, monospace';
    for (const f of freqs) {
      const x = Math.round(freqToX(f, width)) + 0.5;
      ctx.beginPath();
      ctx.strokeStyle = '#20242D';
      ctx.moveTo(x, 22);
      ctx.lineTo(x, height - 18);
      ctx.stroke();

      const label = f >= 1000 ? `${f / 1000}k` : `${f}`;
      ctx.fillStyle = '#7C8594';
      ctx.fillText(label, x, height - 6);
    }

    // 4. Individual subtle response preview for currently selected band
    const active = localEq.bands[selectedBandIndex];
    if (localEq.enabled && active && active.enabled) {
      ctx.beginPath();
      const step = 3;
      for (let x = 0; x <= width; x += step) {
        const f = xToFreq(x, width);
        const g = computeBiquadGainDb(active, f);
        const y = gainToY(g, height);
        if (x === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.strokeStyle = `${accentColor}45`;
      ctx.lineWidth = 1;
      ctx.setLineDash([3, 3]);
      ctx.stroke();
      ctx.setLineDash([]);
    }

    // 5. Total RBJ EQ Response Curve + Matte Fill
    const step = 2;
    ctx.beginPath();
    for (let x = 0; x <= width; x += step) {
      const f = xToFreq(x, width);
      const gain = calculateTotalGain(f);
      const y = gainToY(gain, height);
      if (x === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }

    ctx.strokeStyle = localEq.enabled ? accentColor : '#7C8594';
    ctx.lineWidth = 2;
    ctx.stroke();

    const zeroY = gainToY(0, height);
    ctx.lineTo(width, zeroY);
    ctx.lineTo(0, zeroY);
    ctx.closePath();
    const grad = ctx.createLinearGradient(0, 0, 0, height);
    grad.addColorStop(0, localEq.enabled ? `${accentColor}26` : 'rgba(124, 133, 148, 0.12)');
    grad.addColorStop(0.5, localEq.enabled ? `${accentColor}08` : 'rgba(124, 133, 148, 0.03)');
    grad.addColorStop(1, localEq.enabled ? `${accentColor}1C` : 'rgba(124, 133, 148, 0.08)');
    ctx.fillStyle = grad;
    ctx.fill();

    // 6. Draggable Band Nodes
    localEq.bands.forEach((band, index) => {
      const x = freqToX(band.freq_hz, width);
      const y = getBandNodeY(band, height);
      const isSelected = selectedBandIndex === index;
      const isHovered = hoveredBandIndex === index;

      if (isSelected || isHovered) {
        ctx!.beginPath();
        ctx!.arc(x, y, isSelected ? 11.5 : 10, 0, Math.PI * 2);
        ctx!.strokeStyle = isSelected ? accentColor : `${accentColor}80`;
        ctx!.lineWidth = 1.5;
        ctx!.stroke();
      }

      ctx!.beginPath();
      ctx!.arc(x, y, 7.5, 0, Math.PI * 2);
      ctx!.fillStyle = !band.enabled
        ? '#262B36'
        : isSelected
          ? '#F3F4F6'
          : accentColor;
      ctx!.fill();
      ctx!.strokeStyle = '#111317';
      ctx!.lineWidth = 1.5;
      ctx!.stroke();

      ctx!.fillStyle = isSelected && band.enabled ? '#111317' : !band.enabled ? '#9CA3AF' : '#111317';
      ctx!.font = '800 8.5px "JetBrains Mono", ui-monospace, monospace';
      ctx!.textAlign = 'center';
      ctx!.fillText(`${index + 1}`, x, y + 3);
    });
  }

  function findNearestBand(x: number, y: number, radius = 16): number {
    if (!canvas || localEq.bands.length === 0) return -1;
    let found = -1;
    let minDistance = radius;
    for (let i = 0; i < localEq.bands.length; i++) {
      const bx = freqToX(localEq.bands[i].freq_hz, canvas.clientWidth);
      const by = getBandNodeY(localEq.bands[i], canvas.clientHeight);
      const dist = Math.hypot(x - bx, y - by);
      if (dist <= minDistance) {
        minDistance = dist;
        found = i;
      }
    }
    return found;
  }

  function handlePointerDown(e: PointerEvent) {
    if (!canvas || e.button !== 0 || localEq.bands.length === 0) return;
    canvas.focus();
    const rect = canvas.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const y = e.clientY - rect.top;

    const found = findNearestBand(x, y, 18);
    if (found !== -1) {
      selectedBandIndex = found;
      isDragging = true;
      onDragStateChange?.(true);
      canvas.setPointerCapture(e.pointerId);
      draw();
    }
  }

  function handlePointerMove(e: PointerEvent) {
    if (!canvas || localEq.bands.length === 0) return;
    const rect = canvas.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const y = e.clientY - rect.top;

    if (!isDragging) {
      const hoverIdx = findNearestBand(x, y, 16);
      if (hoverIdx !== hoveredBandIndex) {
        hoveredBandIndex = hoverIdx;
        draw();
      }
      return;
    }

    const band = localEq.bands[selectedBandIndex];
    if (!band) return;

    const newFreq = Math.max(MIN_FREQ, Math.min(MAX_FREQ, Math.round(xToFreq(x, canvas.clientWidth))));
    const targetGain = yToGain(y, canvas.clientHeight);

    band.freq_hz = newFreq;

    if (isGainLockedFilter(band.filter_type)) {
      band.gain_db = 0;
    } else {
      // Subtract ALL other bands + Bass/Voice/Treble macros so dragged node tracks cursor 1-to-1
      const otherContribution = calculateOtherBandsAndMacroGain(newFreq, selectedBandIndex);
      const rawDelta = targetGain - otherContribution;
      // RBJ shelf magnitude at corner freq f0 is half of nominal gain_db
      const compensated =
        band.filter_type === 'low_shelf' || band.filter_type === 'high_shelf'
          ? rawDelta * 2
          : rawDelta;
      const newGain = Math.round(compensated * 10) / 10;
      band.gain_db = Math.max(MIN_GAIN, Math.min(MAX_GAIN, newGain));
    }

    localEq.bands = [...localEq.bands];
    draw();
    emitChange(false);
  }

  function handlePointerUp(e: PointerEvent) {
    if (!isDragging) return;
    isDragging = false;
    onDragStateChange?.(false);
    try {
      canvas?.releasePointerCapture(e.pointerId);
    } catch {
      // Ignore
    }
    emitChange(true);
  }

  function handlePointerLeave() {
    if (!isDragging && hoveredBandIndex !== -1) {
      hoveredBandIndex = -1;
      draw();
    }
  }

  function handleDoubleClick(e: MouseEvent) {
    if (!canvas || localEq.bands.length === 0) return;
    const rect = canvas.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const y = e.clientY - rect.top;

    const found = findNearestBand(x, y, 18);
    if (found !== -1) {
      localEq.bands[found].gain_db = 0.0;
      localEq.bands = [...localEq.bands];
      selectedBandIndex = found;
      draw();
      emitChange(true);
    }
  }

  function handleWheel(e: WheelEvent) {
    if (!canvas || localEq.bands.length === 0) return;
    const rect = canvas.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const y = e.clientY - rect.top;

    let targetIndex = findNearestBand(x, y, 20);
    if (targetIndex === -1 && localEq.bands[selectedBandIndex]) {
      const bx = freqToX(localEq.bands[selectedBandIndex].freq_hz, canvas.clientWidth);
      const by = getBandNodeY(localEq.bands[selectedBandIndex], canvas.clientHeight);
      if (Math.hypot(x - bx, y - by) <= 30) {
        targetIndex = selectedBandIndex;
      }
    }

    if (targetIndex !== -1) {
      e.preventDefault();
      selectedBandIndex = targetIndex;
      const currentQ = Math.max(0.1, localEq.bands[targetIndex].q ?? 1.0);
      // Logarithmic Q scaling feels uniform across [0.1, 10.0]
      const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
      const nextQ = Math.max(0.1, Math.min(10.0, Math.round(currentQ * factor * 100) / 100));
      localEq.bands[targetIndex].q = Number(nextQ.toFixed(2));
      localEq.bands = [...localEq.bands];
      draw();
      emitChange(false);
    }
  }

  function handleCanvasKeyDown(e: KeyboardEvent) {
    if (localEq.bands.length === 0) return;
    const band = localEq.bands[selectedBandIndex];
    if (!band) return;

    if (e.key === '[' || e.key === ',') {
      e.preventDefault();
      selectedBandIndex = (selectedBandIndex - 1 + localEq.bands.length) % localEq.bands.length;
      draw();
      return;
    }
    if (e.key === ']' || e.key === '.') {
      e.preventDefault();
      selectedBandIndex = (selectedBandIndex + 1) % localEq.bands.length;
      draw();
      return;
    }
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      if (isGainLockedFilter(band.filter_type)) return;
      const delta = (e.key === 'ArrowUp' ? 1 : -1) * (e.shiftKey ? 1.0 : 0.5);
      const nextGain = Math.max(MIN_GAIN, Math.min(MAX_GAIN, Math.round((band.gain_db + delta) * 10) / 10));
      updateSelectedBand({ gain_db: nextGain }, true);
      return;
    }
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      e.preventDefault();
      const mult = e.key === 'ArrowRight' ? (e.shiftKey ? 1.1 : 1.04) : e.shiftKey ? 0.9 : 0.96;
      const nextFreq = Math.max(MIN_FREQ, Math.min(MAX_FREQ, Math.round(band.freq_hz * mult)));
      updateSelectedBand({ freq_hz: nextFreq }, true);
      return;
    }
    if (e.key === '+' || e.key === '=' || e.key === '-') {
      e.preventDefault();
      const mult = e.key === '-' ? 1 / 1.12 : 1.12;
      const nextQ = Math.max(0.1, Math.min(10.0, Number((band.q * mult).toFixed(2))));
      updateSelectedBand({ q: nextQ }, true);
      return;
    }
    if (e.key === '0' || e.key === 'Backspace' || e.key === 'Delete') {
      e.preventDefault();
      updateSelectedBand({ gain_db: 0 }, true);
      return;
    }
    if (e.key === ' ') {
      e.preventDefault();
      updateSelectedBand({ enabled: !band.enabled }, true);
    }
  }

  $: filterTypeOptions = [
    { value: 'peak', label: $t('eq.peak') },
    { value: 'low_shelf', label: $t('eq.low_shelf') },
    { value: 'high_shelf', label: $t('eq.high_shelf') },
    { value: 'high_pass', label: $t('eq.high_pass') },
    { value: 'low_pass', label: $t('eq.low_pass') },
    { value: 'notch', label: $t('eq.notch') },
  ] as SelectOption[];

  function updateSelectedBand(patch: Partial<EqBand>, immediate = true) {
    if (!localEq.bands[selectedBandIndex]) return;
    localEq.bands[selectedBandIndex] = {
      ...localEq.bands[selectedBandIndex],
      ...patch,
    };
    localEq.bands = [...localEq.bands];
    draw();
    emitChange(immediate);
  }

  function handleFilterTypeChange(val: string) {
    const ft = val as FilterType;
    const patch: Partial<EqBand> = { filter_type: ft };
    if (isGainLockedFilter(ft)) {
      patch.gain_db = 0;
    }
    updateSelectedBand(patch, true);
  }

  function handleFreqChange(e: Event) {
    if (!activeBand) return;
    const input = e.currentTarget as HTMLInputElement;
    const raw = parseFloat(input.value);
    if (isNaN(raw)) {
      input.value = String(Math.round(activeBand.freq_hz));
      return;
    }
    const clamped = Math.max(MIN_FREQ, Math.min(MAX_FREQ, Math.round(raw)));
    input.value = String(clamped);
    updateSelectedBand({ freq_hz: clamped }, true);
  }

  function handleGainChange(e: Event) {
    if (!activeBand) return;
    const input = e.currentTarget as HTMLInputElement;
    const raw = parseFloat(input.value);
    if (isNaN(raw)) {
      input.value = String(activeBand.gain_db);
      return;
    }
    const clamped = Math.max(MIN_GAIN, Math.min(MAX_GAIN, Math.round(raw * 10) / 10));
    input.value = String(clamped);
    updateSelectedBand({ gain_db: clamped }, true);
  }

  function handleQChange(e: Event) {
    if (!activeBand) return;
    const input = e.currentTarget as HTMLInputElement;
    const raw = parseFloat(input.value);
    if (isNaN(raw)) {
      input.value = String(activeBand.q);
      return;
    }
    const clamped = Math.max(0.1, Math.min(10, Math.round(raw * 100) / 100));
    input.value = String(clamped);
    updateSelectedBand({ q: clamped }, true);
  }

  // Real-time peak input level bar (pure CSS transform — zero canvas redraw on 60ms meter poll!)
  $: peakInputNorm = meter ? Math.max(0, Math.min(1, (meter.peak_dbfs + 60) / 60)) : 0;
  $: peakIsHot = (meter?.peak_dbfs ?? -100) >= -6.0;
  $: peakIsClip = (meter?.peak_dbfs ?? -100) >= -1.0;

  onMount(() => {
    draw();
    if (containerEl && typeof ResizeObserver !== 'undefined') {
      resizeObserver = new ResizeObserver(() => draw());
      resizeObserver.observe(containerEl);
    }
  });

  onDestroy(() => {
    if (throttleTimer) clearTimeout(throttleTimer);
    resizeObserver?.disconnect();
  });

  // Redraw ONLY when visual graph dependencies change (NOT on meter polls!)
  $: if (canvas && (accentColor || $locale)) {
    draw();
  }

  $: activeBand = localEq.bands[selectedBandIndex] || localEq.bands[0] || null;
  $: isGainLocked = activeBand ? isGainLockedFilter(activeBand.filter_type) : false;
</script>

<div class="eq-component-wrapper" style="--eq-accent: {accentColor};">
  {#if activeBand}
    <div class="sonar-band-bar">
      <!-- Keep band 1..10 ordered left-to-right to match 20Hz..20kHz canvas axis in RTL -->
      <div class="band-selector-pills" dir="ltr" role="tablist" aria-label={$t('eq.band')}>
        <span class="bar-section-label">{$t('eq.band')}</span>
        {#each localEq.bands as band, i}
          <button
            type="button"
            role="tab"
            aria-selected={selectedBandIndex === i}
            class="band-num-pill tabular-nums"
            class:selected={selectedBandIndex === i}
            class:disabled-band={!band.enabled}
            on:click={() => {
              selectedBandIndex = i;
              draw();
            }}
            title="{$t('eq.band')} {i + 1}: {Math.round(band.freq_hz)} Hz ({band.gain_db >= 0 ? '+' : ''}{band.gain_db} dB)"
          >
            {i + 1}
          </button>
        {/each}
      </div>

      <div class="band-inline-controls">
        <div class="inline-field filter-field">
          <span class="field-label">{$t('eq.filter_type')}</span>
          <div class="filter-select-wrap">
            <CustomSelect
              size="sm"
              {accentColor}
              ariaLabel={$t('eq.filter_type')}
              value={activeBand.filter_type}
              options={filterTypeOptions}
              onChange={handleFilterTypeChange}
            />
          </div>
        </div>

        <div class="inline-field">
          <span class="field-label">{$t('eq.frequency')}</span>
          <div class="num-input-wrap numeric-ltr" dir="ltr">
            <input
              type="number"
              aria-label={$t('eq.frequency')}
              min="20"
              max="20000"
              step="1"
              class="inline-num-input tabular-nums"
              value={Math.round(activeBand.freq_hz)}
              on:change={handleFreqChange}
              on:keydown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
            />
            <span class="unit">Hz</span>
          </div>
        </div>

        <div class="inline-field" class:is-disabled-field={isGainLocked}>
          <span class="field-label">{$t('eq.gain')}</span>
          <div class="num-input-wrap numeric-ltr" dir="ltr">
            <input
              type="number"
              aria-label={$t('eq.gain')}
              min="-12"
              max="12"
              step="0.5"
              class="inline-num-input tabular-nums"
              disabled={isGainLocked}
              value={isGainLocked ? 0 : activeBand.gain_db}
              on:change={handleGainChange}
              on:keydown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
            />
            <span class="unit">dB</span>
          </div>
        </div>

        <div class="inline-field">
          <span class="field-label">{$t('eq.q')}</span>
          <div class="num-input-wrap q-wrap numeric-ltr" dir="ltr">
            <input
              type="number"
              aria-label={$t('eq.q')}
              min="0.1"
              max="10"
              step="0.1"
              class="inline-num-input tabular-nums"
              value={activeBand.q}
              on:change={handleQChange}
              on:keydown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
            />
          </div>
        </div>

        <button
          type="button"
          class="band-reset-btn"
          disabled={isGainLocked || activeBand.gain_db === 0}
          on:click={() => updateSelectedBand({ gain_db: 0 }, true)}
          title={$t('eq.reset_band')}
          aria-label={$t('eq.reset_band')}
        >
          <RotateCcw size={12} aria-hidden="true" />
        </button>

        <button
          type="button"
          class="band-state-btn"
          class:active={activeBand.enabled}
          aria-pressed={activeBand.enabled}
          on:click={() => updateSelectedBand({ enabled: !activeBand.enabled }, true)}
          title={activeBand.enabled ? $t('eq.disable_band') : $t('eq.enable_band')}
        >
          {activeBand.enabled ? $t('common.active') : $t('common.bypass')}
        </button>
      </div>
    </div>
  {/if}

  <div class="eq-graph-container" bind:this={containerEl}>
    <canvas
      bind:this={canvas}
      tabindex="0"
      aria-label={$t('eq.parametric_eq')}
      class:is-hovering={hoveredBandIndex !== -1}
      class:is-dragging={isDragging}
      on:pointerdown={handlePointerDown}
      on:pointermove={handlePointerMove}
      on:pointerup={handlePointerUp}
      on:pointercancel={handlePointerUp}
      on:pointerleave={handlePointerLeave}
      on:dblclick={handleDoubleClick}
      on:wheel={handleWheel}
      on:keydown={handleCanvasKeyDown}
    ></canvas>

    <!-- Real-Time Peak Input Level Bar (pure CSS compositor transform, zero canvas redraws) -->
    <div class="eq-peak-bar-track" dir="ltr" aria-hidden="true">
      <div
        class="eq-peak-bar-fill"
        style="transform: scaleX({peakInputNorm}); background-color: {peakIsClip ? '#EF4444' : peakIsHot ? '#F59E0B' : accentColor};"
      ></div>
    </div>
  </div>
</div>

<style>
  .eq-component-wrapper {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 100%;
    font-family: var(--font-sans);
  }

  .sonar-band-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    background: var(--bg-well, #20242D);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    padding: 8px 12px;
  }

  .band-selector-pills {
    display: flex;
    align-items: center;
    gap: 4px;
    direction: ltr;
    unicode-bidi: isolate;
  }

  .bar-section-label {
    font-size: 10px;
    font-weight: 700;
    color: var(--text-secondary, #9CA3AF);
    letter-spacing: 0.5px;
    margin-right: 4px;
    text-transform: uppercase;
  }

  .band-num-pill {
    width: 24px;
    height: 24px;
    border-radius: var(--radius-xs, 3px);
    background: var(--bg-elevated, #262B36);
    border: 1px solid var(--border-subtle, #272B35);
    color: var(--text-secondary, #9CA3AF);
    font-size: 10.5px;
    font-weight: 700;
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: color var(--transition-fast), border-color var(--transition-fast), background-color var(--transition-fast);
  }

  .band-num-pill:hover {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--border-strong, #363C4A);
  }

  .band-num-pill.selected {
    background: var(--eq-accent, #00E599);
    border-color: var(--eq-accent, #00E599);
    color: #111317;
    font-weight: 800;
  }

  .band-num-pill.disabled-band {
    opacity: 0.42;
  }

  .band-inline-controls {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }

  .inline-field {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .inline-field.is-disabled-field {
    opacity: 0.4;
    pointer-events: none;
  }

  .field-label {
    font-size: 10px;
    font-weight: 700;
    color: var(--text-secondary, #9CA3AF);
    letter-spacing: 0.4px;
    text-transform: uppercase;
  }

  .filter-select-wrap {
    width: 126px;
  }

  .num-input-wrap {
    display: flex;
    align-items: center;
    gap: 4px;
    background: var(--bg-app, #111317);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-xs, 3px);
    padding: 4px 7px;
    width: 80px;
    height: 28px;
    direction: ltr;
    unicode-bidi: isolate;
  }

  .num-input-wrap.q-wrap {
    width: 56px;
  }

  .num-input-wrap:focus-within {
    border-color: var(--eq-accent, #00E599);
  }

  .inline-num-input {
    width: 100%;
    background: transparent;
    border: none;
    color: var(--text-primary, #F3F4F6);
    font-family: var(--font-mono);
    font-size: 11px;
    font-weight: 700;
    outline: none;
    padding: 0;
  }

  .unit {
    font-size: 9.5px;
    color: var(--text-secondary, #9CA3AF);
    font-family: var(--font-mono);
    flex-shrink: 0;
  }

  .band-reset-btn {
    width: 28px;
    height: 28px;
    border-radius: var(--radius-xs, 3px);
    background: var(--bg-elevated, #262B36);
    border: 1px solid var(--border-subtle, #272B35);
    color: var(--text-secondary, #9CA3AF);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: color var(--transition-fast), border-color var(--transition-fast);
  }

  .band-reset-btn:hover:not(:disabled) {
    color: var(--text-primary, #F3F4F6);
    border-color: var(--border-strong, #363C4A);
  }

  .band-reset-btn:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }

  .band-state-btn {
    height: 28px;
    padding: 0 9px;
    border-radius: var(--radius-xs, 3px);
    font-size: 10px;
    font-weight: 800;
    font-family: var(--font-mono);
    border: 1px solid var(--border-subtle, #272B35);
    background: var(--bg-elevated, #262B36);
    color: var(--text-secondary, #9CA3AF);
    cursor: pointer;
    text-transform: uppercase;
    transition: color var(--transition-fast), border-color var(--transition-fast), background-color var(--transition-fast);
  }

  .band-state-btn.active {
    background: color-mix(in srgb, var(--eq-accent, #00E599) 14%, transparent);
    color: var(--eq-accent, #00E599);
    border-color: var(--eq-accent, #00E599);
  }

  .eq-graph-container {
    position: relative;
    width: 100%;
    height: 226px;
    background: var(--bg-app, #111317);
    border-radius: var(--radius-sm, 4px);
    overflow: hidden;
    border: 1px solid var(--border-subtle, #272B35);
  }

  canvas {
    width: 100%;
    height: 100%;
    display: block;
    cursor: crosshair;
    touch-action: none;
  }

  canvas.is-hovering {
    cursor: grab;
  }

  canvas.is-dragging {
    cursor: grabbing;
  }

  .eq-peak-bar-track {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 3px;
    background: rgba(39, 43, 53, 0.7);
    pointer-events: none;
    overflow: hidden;
  }

  .eq-peak-bar-fill {
    width: 100%;
    height: 100%;
    transform-origin: left center;
    transition: transform 60ms linear;
    opacity: 0.9;
  }
</style>
