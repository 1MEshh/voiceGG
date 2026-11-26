// TypeScript definitions mirroring VoiceGG Rust backend structures

export type { SelectOption } from './lib/CustomSelect.svelte';

export type ChannelId = 'master' | 'game' | 'chat' | 'media' | 'aux' | 'mic';

export type MicTestState = 'idle' | 'recording' | 'playing_loop';

export interface AudioDevice {
  id: number;
  name: string;
  description: string;
  device_type: 'sink' | 'source' | 'Sink' | 'Source';
  is_default: boolean;
}

export interface ActiveStream {
  id: number;
  app_name: string;
  binary_name: string;
  pid: number | null;
  current_channel: ChannelId | null;
}

export type FilterType =
  | 'peak'
  | 'low_shelf'
  | 'high_shelf'
  | 'low_pass'
  | 'high_pass'
  | 'notch';

export interface EqBand {
  freq_hz: number;
  gain_db: number;
  q: number;
  filter_type: FilterType;
  enabled: boolean;
}

export interface EqConfig {
  enabled: boolean;
  bands: EqBand[];
  bass_db: number;
  voice_db: number;
  treble_db: number;
  input_gain_db?: number;
}

export interface NoiseCancellerConfig {
  enabled: boolean;
  amount: number;
  vad_threshold: number;
  background_suppression?: boolean;
  impact_suppression?: boolean;
  ambient_reduction?: boolean;
}

export interface CompressorConfig {
  enabled: boolean;
  threshold_db: number;
  ratio: number;
  attack_ms: number;
  release_ms: number;
  makeup_gain_db: number;
  knee_db?: number;
}

export interface NoiseGateConfig {
  enabled: boolean;
  threshold_db: number;
  attack_ms: number;
  hold_ms: number;
  release_ms: number;
  hysteresis_db?: number;
}

export interface LimiterConfig {
  enabled: boolean;
  ceiling_db: number;
  release_ms: number;
}

export interface SpatialConfig {
  enabled: boolean;
  immersion_pct: number;
  distance_pct?: number;
}

export interface SmartVolumeConfig {
  enabled: boolean;
  mode: string;
}

export interface Preset {
  schema: number;
  id: string;
  name: string;
  description: string;
  category: 'game' | 'chat' | 'media' | 'aux' | 'mic' | 'custom';
  tags: string[];
  eq: EqConfig;
  noise_canceller?: NoiseCancellerConfig;
  compressor?: CompressorConfig;
  noise_gate?: NoiseGateConfig;
  limiter?: LimiterConfig;
  spatial?: SpatialConfig;
  smart_volume?: SmartVolumeConfig;
}

export interface AppRouteRule {
  binary_name: string;
  target_channel: ChannelId;
  volume: number;
}

export interface ChannelTheme {
  accent_hex: string;
  secondary_hex: string;
}

export interface ThemeConfig {
  name: string;
  background_hex: string;
  surface_hex: string;
  text_primary_hex: string;
  channels: Partial<Record<ChannelId, ChannelTheme>>;
  meter_style: string;
  follow_pywal: boolean;
}

export interface VoiceggConfig {
  language?: string;
  active_presets: Record<ChannelId, string>;
  volumes: Record<ChannelId, number>;
  muted: Record<ChannelId, boolean>;
  chatmix: number;
  routing_rules: AppRouteRule[];
  app_volumes?: Record<string, number>;
  app_muted?: Record<string, boolean>;
  auto_game_detection: boolean;
  close_to_tray?: boolean;
  preferred_output_device?: string | null;
  preferred_input_device?: string | null;
  streamer_mode?: boolean;
  personal_mix?: Partial<Record<ChannelId, boolean>>;
  stream_mix?: Partial<Record<ChannelId, boolean>>;
  favorite_presets?: Partial<Record<ChannelId, string[]>>;
  custom_presets?: Record<string, Preset>;
  theme?: ThemeConfig;
  buffer_quantum?: number;
  channel_colors?: Record<string, string>;
}

export interface PluginCapabilities {
  rnnoise: boolean;
  gate: boolean;
  compressor: boolean;
  biquad_eq: boolean;
}

export interface ChannelMeter {
  peak_dbfs: number;
  rms_dbfs: number;
  gate_open?: boolean;
  compressor_gr_db?: number;
  ai_lsnr_db?: number;
}

export interface SystemStatus {
  config: VoiceggConfig;
  devices: AudioDevice[];
  streams: ActiveStream[];
  active_game: string | null;
  capabilities: PluginCapabilities;
  mic_monitor_enabled: boolean;
  mic_monitor_volume: number;
  mic_test_state?: MicTestState;
}
