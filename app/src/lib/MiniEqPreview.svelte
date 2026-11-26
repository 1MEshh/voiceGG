<script context="module" lang="ts">
  let miniEqCounter = 0;
</script>

<script lang="ts">
  import type { EqConfig, EqBand } from '../types';
  import { t } from './i18n';

  export let eqConfig: EqConfig | undefined = undefined;
  export let accentColor: string = '#00E599';
  export let height: number = 36;

  const gradId = `mini-eq-grad-${++miniEqCounter}`;
  const WIDTH = 160;
  const HEIGHT = 42;
  const MID_Y = HEIGHT / 2;
  const DB_RANGE = 24; // -12 dB to +12 dB
  const PIXELS_PER_DB = (HEIGHT * 0.42) / (DB_RANGE / 2);

  function xToFreq(x: number): number {
    const minLog = Math.log10(20);
    const maxLog = Math.log10(20000);
    return Math.pow(10, minLog + (x / WIDTH) * (maxLog - minLog));
  }

  // Exact RBJ Audio EQ Cookbook biquad magnitude response at frequency f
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

  function getMacroGainAt(cfg: EqConfig, f: number): number {
    let total = 0;
    if (cfg.bass_db) {
      total += computeBiquadGainDb(
        { freq_hz: 120, gain_db: cfg.bass_db, q: 0.707, filter_type: 'low_shelf', enabled: true },
        f
      );
    }
    if (cfg.voice_db) {
      total += computeBiquadGainDb(
        { freq_hz: 1200, gain_db: cfg.voice_db, q: 1.0, filter_type: 'peak', enabled: true },
        f
      );
    }
    if (cfg.treble_db) {
      total += computeBiquadGainDb(
        { freq_hz: 6000, gain_db: cfg.treble_db, q: 0.707, filter_type: 'high_shelf', enabled: true },
        f
      );
    }
    return total;
  }

  $: pathData = (() => {
    if (!eqConfig || !eqConfig.enabled) {
      return {
        line: `M 0,${MID_Y} L ${WIDTH},${MID_Y}`,
        area: `M 0,${MID_Y} L ${WIDTH},${MID_Y} L ${WIDTH},${MID_Y} L 0,${MID_Y} Z`,
        isFlat: true,
      };
    }

    const bands = eqConfig.bands || [];
    const points: [number, number][] = [];
    const NUM_POINTS = 40;

    for (let i = 0; i <= NUM_POINTS; i++) {
      const x = (i / NUM_POINTS) * WIDTH;
      const freq = xToFreq(x);

      let totalGainDb = getMacroGainAt(eqConfig, freq);
      for (const band of bands) {
        totalGainDb += computeBiquadGainDb(band, freq);
      }

      const clampedDb = Math.max(-12, Math.min(12, totalGainDb));
      const y = Math.max(2, Math.min(HEIGHT - 2, MID_Y - clampedDb * PIXELS_PER_DB));
      points.push([x, y]);
    }

    let maxDev = 0;
    for (const [, y] of points) {
      const dev = Math.abs(y - MID_Y);
      if (dev > maxDev) maxDev = dev;
    }

    if (maxDev < 0.8) {
      return {
        line: `M 0,${MID_Y} L ${WIDTH},${MID_Y}`,
        area: `M 0,${MID_Y} L ${WIDTH},${MID_Y} L ${WIDTH},${MID_Y} L 0,${MID_Y} Z`,
        isFlat: true,
      };
    }

    let linePath = `M ${points[0][0].toFixed(1)},${points[0][1].toFixed(1)}`;
    for (let i = 1; i < points.length; i++) {
      linePath += ` L ${points[i][0].toFixed(1)},${points[i][1].toFixed(1)}`;
    }
    const areaPath = `${linePath} L ${WIDTH},${MID_Y} L 0,${MID_Y} Z`;

    return { line: linePath, area: areaPath, isFlat: false };
  })();
</script>

<div class="mini-eq-card" style="height: {height}px;">
  <svg viewBox="0 0 {WIDTH} {HEIGHT}" preserveAspectRatio="none" class="mini-eq-svg" aria-hidden="true">
    <defs>
      <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color={accentColor} stop-opacity="0.32" />
        <stop offset="100%" stop-color={accentColor} stop-opacity="0.02" />
      </linearGradient>
    </defs>

    <line x1="0" y1={MID_Y} x2={WIDTH} y2={MID_Y} class="grid-center-line" />

    {#if !pathData.isFlat}
      <path d={pathData.area} fill="url(#{gradId})" />
    {/if}

    <path
      d={pathData.line}
      fill="none"
      stroke={pathData.isFlat ? 'var(--border-strong, #363C4A)' : accentColor}
      stroke-width={pathData.isFlat ? '1.2' : '1.8'}
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  </svg>

  {#if pathData.isFlat}
    <span class="flat-badge">{$t('common.flat')}</span>
  {/if}
</div>

<style>
  .mini-eq-card {
    position: relative;
    width: 100%;
    background: var(--bg-app, #111317);
    border: 1px solid var(--border-subtle, #272B35);
    border-radius: var(--radius-sm, 4px);
    overflow: hidden;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .mini-eq-svg {
    width: 100%;
    height: 100%;
    display: block;
  }

  .grid-center-line {
    stroke: var(--border-subtle, #272B35);
    stroke-width: 1;
    stroke-dasharray: 2 3;
  }

  .flat-badge {
    position: absolute;
    font-size: 9px;
    font-weight: 700;
    color: var(--text-muted, #7C8594);
    letter-spacing: 0.06em;
    pointer-events: none;
    font-family: var(--font-mono);
    text-transform: uppercase;
  }
</style>
