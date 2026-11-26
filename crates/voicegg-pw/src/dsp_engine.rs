//! Real-time in-process DSP audio engine for VoiceGG.
//!
//! Provides dedicated per-channel processing workers with parametric equalizers,
//! volume meters, 3D spatial soundstage virtualization, smart volume normalization,
//! DeepFilterNet3 AI noise suppression (on both Mic and Chat), RMS sidechain noise gate,
//! optimized broadcast compressor, 1.5 ms true-lookahead safety limiter, zero-reload
//! real-time microphone sidetone monitoring, and a 10-second live Mic Test looper.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use voicegg_core::{
    validate_pw_node_name, ChannelId, CompressorConfig, MicTestState, NoiseGateConfig, Preset,
    SmartVolumeConfig,
};
use voicegg_dsp::{
    Compressor, Limiter, NoiseGate, NoiseSuppressor, ParametricEq, SpatialProcessor, VUMeter,
};

/// Maximum Mic Test recording capacity: 10 seconds at 48 kHz mono.
pub const MIC_TEST_MAX_SAMPLES: usize = 480_000;

/// Single-stage perceptual fader volume law.
///
/// - `0` => `0.0` (exact digital silence)
/// - `1..=100` => quadratic perceptual curve `(vol / 100.0)^2`
/// - `101..=150` => linear boost up to `2.0x` (`+6.02 dB`), guarded by the lookahead safety limiter
#[must_use]
pub fn fader_gain(vol: u8) -> f32 {
    match vol {
        0 => 0.0,
        1..=100 => {
            let x = f32::from(vol) / 100.0;
            x * x
        }
        _ => {
            let clamped = vol.min(150);
            1.0 + (f32::from(clamped - 100) / 50.0)
        }
    }
}

#[inline]
fn reap_child_stream(slot: &mut Option<(Child, ChildStdin)>) {
    if let Some((mut child, stdin)) = slot.take() {
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[inline]
fn reap_monitor_stream(slot: &mut Option<(Child, ChildStdin, String)>) {
    if let Some((mut child, stdin, _)) = slot.take() {
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[inline]
fn decode_le_f32_safe(chunk: &[u8]) -> f32 {
    if let Ok(bytes) = <[u8; 4]>::try_from(chunk) {
        let v = f32::from_le_bytes(bytes);
        if v.is_finite() {
            v
        } else {
            0.0
        }
    } else {
        0.0
    }
}

/// Peak, RMS, and real-time DSP telemetry levels for a channel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChannelMeter {
    /// Peak level in dBFS.
    pub peak_dbfs: f32,
    /// RMS level in dBFS.
    pub rms_dbfs: f32,
    /// Whether the noise gate is currently open (true = passing audio, false = muted).
    #[serde(default)]
    pub gate_open: bool,
    /// Active compressor gain reduction in dB (0.0 ..= 36.0).
    #[serde(default)]
    pub compressor_gr_db: f32,
    /// DeepFilterNet3 estimated local Signal-to-Noise Ratio (dB) on AI-filtered channels.
    #[serde(default)]
    pub ai_lsnr_db: f32,
}

impl Default for ChannelMeter {
    fn default() -> Self {
        Self {
            peak_dbfs: -100.0,
            rms_dbfs: -100.0,
            gate_open: true,
            compressor_gr_db: 0.0,
            ai_lsnr_db: 0.0,
        }
    }
}

/// Routing, volume fader, and dual-bus mix state for a channel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChannelRoutingState {
    /// Volume fader level (0 ..= 150, with 100 representing 0 dBFS unity gain).
    pub volume: u8,
    /// Whether channel is muted.
    pub muted: bool,
    /// Whether audio is routed to the headphone / personal monitoring mix.
    pub personal_mix: bool,
    /// Whether audio is routed to the stream audience mix.
    pub stream_mix: bool,
}

impl Default for ChannelRoutingState {
    fn default() -> Self {
        Self {
            volume: 100,
            muted: false,
            personal_mix: true,
            stream_mix: true,
        }
    }
}

fn smart_volume_to_compressor_config(sv: Option<&SmartVolumeConfig>) -> CompressorConfig {
    if let Some(cfg) = sv {
        let level = match cfg.mode.to_ascii_lowercase().as_str() {
            "quiet" => 0.4_f32,
            "loud" => 1.0_f32,
            _ => 0.7_f32, // "balanced"
        };
        CompressorConfig {
            enabled: cfg.enabled,
            threshold_db: -18.0 - (level * 12.0),
            ratio: 3.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            makeup_gain_db: level * 6.0,
            knee_db: 4.0,
        }
    } else {
        CompressorConfig::default()
    }
}

/// A dedicated real-time DSP worker managing audio processing and metering for an individual channel.
pub struct DspChannelWorker {
    /// Associated channel identifier.
    pub channel: ChannelId,
    /// Active audio preset wrapped in a thread-safe read-write lock.
    pub preset: Arc<RwLock<Preset>>,
    /// Current peak, RMS, and DSP telemetry reading.
    pub meter: Arc<RwLock<ChannelMeter>>,
    /// Active state flag.
    pub active: Arc<AtomicBool>,
    /// Instant when the last audio frame was processed.
    pub last_frame_instant: Arc<RwLock<Instant>>,
    sample_rate: f32,
    eq: ParametricEq,
    eq_r: ParametricEq,
    vu_meter: VUMeter,
    // Playback-specific DSP processors:
    spatial: Option<SpatialProcessor>,
    smart_volume: Option<Compressor>,
    // Voice AI & dynamics processors (Mic + incoming Chat denoiser):
    noise_suppressor: Option<NoiseSuppressor>,
    noise_suppressor_r: Option<NoiseSuppressor>,
    noise_gate: Option<NoiseGate>,
    compressor: Option<Compressor>,
    limiter: Option<Limiter>,
    limiter_enabled: bool,
}

impl DspChannelWorker {
    /// Creates a new channel worker for the specified channel and preset.
    #[must_use]
    pub fn new(channel: ChannelId, sample_rate: f32, preset: Preset) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        let preset_arc = Arc::new(RwLock::new(preset.clone()));
        let meter_arc = Arc::new(RwLock::new(ChannelMeter::default()));
        let active_arc = Arc::new(AtomicBool::new(true));
        let last_frame_instant = Arc::new(RwLock::new(Instant::now()));

        let mut eq = ParametricEq::new(sr);
        eq.update_config(&preset.eq);

        let mut eq_r = ParametricEq::new(sr);
        eq_r.update_config(&preset.eq);

        let vu_meter = VUMeter::new();

        let (
            spatial,
            smart_volume,
            noise_suppressor,
            noise_suppressor_r,
            noise_gate,
            compressor,
            limiter,
            limiter_enabled,
        ) = if channel == ChannelId::Mic {
            let mut ns = NoiseSuppressor::new();
            let mut ns_r = NoiseSuppressor::new();
            if let Some(ref nc) = preset.noise_canceller {
                ns.update_config(nc);
                ns_r.update_config(nc);
            }

            let gate_cfg = preset.noise_gate.clone().unwrap_or_default();
            let gate = NoiseGate::new(sr, &gate_cfg);

            let comp_cfg = preset.compressor.clone().unwrap_or_default();
            let comp = Compressor::new(sr, &comp_cfg);

            let lim_cfg = preset.limiter.clone().unwrap_or_default();
            let lim_en = match preset.limiter.as_ref() {
                Some(l) => l.enabled,
                None => true,
            };
            let lim = Limiter::new(sr, lim_cfg.ceiling_db, lim_cfg.release_ms);

            (
                None,
                None,
                Some(ns),
                Some(ns_r),
                Some(gate),
                Some(comp),
                Some(lim),
                lim_en,
            )
        } else if channel == ChannelId::Chat {
            let mut sp = SpatialProcessor::new(sr, 0.5, 0.5);
            if let Some(ref sp_cfg) = preset.spatial {
                sp.set_params(
                    f32::from(sp_cfg.distance_pct) / 100.0,
                    f32::from(sp_cfg.immersion_pct) / 100.0,
                );
                sp.set_enabled(sp_cfg.enabled);
            } else {
                sp.set_enabled(false);
            }

            let sv_cfg = smart_volume_to_compressor_config(preset.smart_volume.as_ref());
            let sv = Compressor::new(sr, &sv_cfg);

            // Dual-mono independent DeepFilterNet3 instances for stereo Chat so L/R STFT states never collide
            let mut ns = NoiseSuppressor::new();
            let mut ns_r = NoiseSuppressor::new();
            if let Some(ref nc) = preset.noise_canceller {
                ns.update_config(nc);
                ns_r.update_config(nc);
            }

            let gate_cfg = preset.noise_gate.clone().unwrap_or_default();
            let gate = NoiseGate::new(sr, &gate_cfg);

            let lim_cfg = preset.limiter.clone().unwrap_or_default();
            let lim_en = preset.limiter.as_ref().is_some_and(|l| l.enabled);
            let lim = Limiter::new(sr, lim_cfg.ceiling_db, lim_cfg.release_ms);

            (
                Some(sp),
                Some(sv),
                Some(ns),
                Some(ns_r),
                Some(gate),
                None,
                Some(lim),
                lim_en,
            )
        } else {
            let mut sp = SpatialProcessor::new(sr, 0.5, 0.5);
            if let Some(ref sp_cfg) = preset.spatial {
                sp.set_params(
                    f32::from(sp_cfg.distance_pct) / 100.0,
                    f32::from(sp_cfg.immersion_pct) / 100.0,
                );
                sp.set_enabled(sp_cfg.enabled);
            } else {
                sp.set_enabled(false);
            }

            let sv_cfg = smart_volume_to_compressor_config(preset.smart_volume.as_ref());
            let sv = Compressor::new(sr, &sv_cfg);

            let lim_cfg = preset.limiter.clone().unwrap_or_default();
            let lim_en = preset.limiter.as_ref().is_some_and(|l| l.enabled);
            let lim = Limiter::new(sr, lim_cfg.ceiling_db, lim_cfg.release_ms);

            (Some(sp), Some(sv), None, None, None, None, Some(lim), lim_en)
        };

        Self {
            channel,
            preset: preset_arc,
            meter: meter_arc,
            active: active_arc,
            last_frame_instant,
            sample_rate: sr,
            eq,
            eq_r,
            vu_meter,
            spatial,
            smart_volume,
            noise_suppressor,
            noise_suppressor_r,
            noise_gate,
            compressor,
            limiter,
            limiter_enabled,
        }
    }

    /// Updates the worker's active audio preset and recalculates DSP filter coefficients smoothly.
    pub fn update_preset(&mut self, preset: &Preset) {
        if let Ok(mut p) = self.preset.write() {
            *p = preset.clone();
        } else if let Err(p) = self.preset.write() {
            *p.into_inner() = preset.clone();
        }

        self.eq.update_config(&preset.eq);
        self.eq_r.update_config(&preset.eq);

        // Update AI Noise Suppressor & Gate on Mic and Chat
        if matches!(self.channel, ChannelId::Mic | ChannelId::Chat) {
            if let Some(ref mut ns) = self.noise_suppressor {
                if let Some(ref nc) = preset.noise_canceller {
                    ns.update_config(nc);
                } else {
                    ns.set_enabled(false);
                }
            }
            if let Some(ref mut ns_r) = self.noise_suppressor_r {
                if let Some(ref nc) = preset.noise_canceller {
                    ns_r.update_config(nc);
                } else {
                    ns_r.set_enabled(false);
                }
            }
            if let Some(ref mut gate) = self.noise_gate {
                if let Some(ref g) = preset.noise_gate {
                    gate.update_config(g);
                } else {
                    gate.update_config(&NoiseGateConfig::default());
                }
            }
        }

        if self.channel == ChannelId::Mic {
            if let Some(ref mut comp) = self.compressor {
                if let Some(ref c) = preset.compressor {
                    comp.update_config(c);
                } else {
                    comp.update_config(&CompressorConfig::default());
                }
            }
        } else {
            if let Some(ref mut sp) = self.spatial {
                if let Some(ref sp_cfg) = preset.spatial {
                    sp.set_params(
                        f32::from(sp_cfg.distance_pct) / 100.0,
                        f32::from(sp_cfg.immersion_pct) / 100.0,
                    );
                    sp.set_enabled(sp_cfg.enabled);
                } else {
                    sp.set_enabled(false);
                }
            } else if let Some(ref sp_cfg) = preset.spatial {
                let mut sp = SpatialProcessor::new(
                    self.sample_rate,
                    f32::from(sp_cfg.distance_pct) / 100.0,
                    f32::from(sp_cfg.immersion_pct) / 100.0,
                );
                sp.set_enabled(sp_cfg.enabled);
                self.spatial = Some(sp);
            }

            let sv_cfg = smart_volume_to_compressor_config(preset.smart_volume.as_ref());
            if let Some(ref mut sv) = self.smart_volume {
                sv.update_config(&sv_cfg);
            } else {
                self.smart_volume = Some(Compressor::new(self.sample_rate, &sv_cfg));
            }
        }

        // Smooth limiter update (never recreate lookahead ring buffer on preset drags!)
        if let Some(ref lim_cfg) = preset.limiter {
            self.limiter_enabled = lim_cfg.enabled;
            if let Some(ref mut existing) = self.limiter {
                existing.update_params(lim_cfg.ceiling_db, lim_cfg.release_ms);
            } else {
                self.limiter = Some(Limiter::new(
                    self.sample_rate,
                    lim_cfg.ceiling_db,
                    lim_cfg.release_ms,
                ));
            }
        } else {
            self.limiter_enabled = false;
        }
    }

    fn build_meter_snapshot(&self, peak: f32, rms: f32) -> ChannelMeter {
        let gate_open = match self.noise_gate.as_ref() {
            Some(gate) => gate.is_open(),
            None => true,
        };
        let compressor_gr_db = self
            .compressor
            .as_ref()
            .map(Compressor::current_gain_reduction_db)
            .or_else(|| {
                self.smart_volume
                    .as_ref()
                    .map(Compressor::current_gain_reduction_db)
            })
            .unwrap_or(0.0);
        let ai_lsnr_db = self
            .noise_suppressor
            .as_ref()
            .filter(|ns| ns.is_enabled())
            .map_or(0.0, NoiseSuppressor::last_lsnr_db);

        ChannelMeter {
            peak_dbfs: peak,
            rms_dbfs: rms,
            gate_open,
            compressor_gr_db: if compressor_gr_db.is_finite() {
                compressor_gr_db.clamp(0.0, 36.0)
            } else {
                0.0
            },
            ai_lsnr_db: if ai_lsnr_db.is_finite() {
                ai_lsnr_db
            } else {
                0.0
            },
        }
    }

    fn store_meter(&self, snapshot: ChannelMeter) {
        if let Ok(mut m) = self.meter.write() {
            *m = snapshot;
        } else if let Err(m) = self.meter.write() {
            *m.into_inner() = snapshot;
        }
    }

    /// Processes a buffer of mono audio samples in-place. Returns `(Peak dBFS, RMS dBFS)`.
    pub fn process_mono_frame(&mut self, buffer: &mut [f32]) -> (f32, f32) {
        if !self.active.load(Ordering::Relaxed) || buffer.is_empty() {
            return (-100.0, -100.0);
        }

        if let Ok(mut t) = self.last_frame_instant.write() {
            *t = Instant::now();
        }

        if self.channel == ChannelId::Mic {
            // Mic Studio Order: Preamp Input Gain -> AI Noise -> RMS Gate -> EQ Bands -> Comp -> Limiter
            self.eq.apply_input_gain(buffer);
            if let Some(ref mut ns) = self.noise_suppressor {
                ns.process(buffer);
            }
            if let Some(ref mut gate) = self.noise_gate {
                gate.process_slice(buffer);
            }
            self.eq.process_eq_only(buffer);
            if let Some(ref mut comp) = self.compressor {
                comp.process_slice(buffer);
            }
            if self.limiter_enabled {
                if let Some(ref mut lim) = self.limiter {
                    lim.process_slice(buffer);
                }
            }
        } else if self.channel == ChannelId::Chat {
            if let Some(ref mut ns) = self.noise_suppressor {
                ns.process(buffer);
            }
            if let Some(ref mut gate) = self.noise_gate {
                gate.process_slice(buffer);
            }
            self.eq.process(buffer);
            if let Some(ref mut sv) = self.smart_volume {
                sv.process_slice(buffer);
            }
            if self.limiter_enabled {
                if let Some(ref mut lim) = self.limiter {
                    lim.process_slice(buffer);
                }
            }
        } else {
            self.eq.process(buffer);
            if let Some(ref mut sv) = self.smart_volume {
                sv.process_slice(buffer);
            }
            if self.limiter_enabled {
                if let Some(ref mut lim) = self.limiter {
                    lim.process_slice(buffer);
                }
            }
        }

        self.vu_meter.reset();
        self.vu_meter.process(buffer);
        let peak = self.vu_meter.peak_dbfs();
        let rms = self.vu_meter.rms_dbfs();

        let snapshot = self.build_meter_snapshot(peak, rms);
        self.store_meter(snapshot);

        (peak, rms)
    }

    /// Processes stereo audio buffers (left and right channels) in-place using stereo-linked dynamics
    /// and independent dual-mono AI noise suppressors where enabled.
    ///
    /// Returns `(Peak dBFS, RMS dBFS)`.
    pub fn process_stereo_frame(&mut self, left: &mut [f32], right: &mut [f32]) -> (f32, f32) {
        if !self.active.load(Ordering::Relaxed) || (left.is_empty() && right.is_empty()) {
            return (-100.0, -100.0);
        }

        if let Ok(mut t) = self.last_frame_instant.write() {
            *t = Instant::now();
        }

        if self.channel == ChannelId::Mic {
            self.eq.apply_input_gain(left);
            self.eq_r.apply_input_gain(right);
            if let Some(ref mut ns) = self.noise_suppressor {
                ns.process(left);
            }
            if let Some(ref mut ns_r) = self.noise_suppressor_r {
                ns_r.process(right);
            }
            if let Some(ref mut gate) = self.noise_gate {
                gate.process_stereo(left, right);
            }
            self.eq.process_eq_only(left);
            self.eq_r.process_eq_only(right);
            if let Some(ref mut comp) = self.compressor {
                comp.process_stereo(left, right);
            }
            if self.limiter_enabled {
                if let Some(ref mut lim) = self.limiter {
                    lim.process_stereo(left, right);
                }
            }
        } else if self.channel == ChannelId::Chat {
            if let Some(ref mut ns) = self.noise_suppressor {
                ns.process(left);
            }
            if let Some(ref mut ns_r) = self.noise_suppressor_r {
                ns_r.process(right);
            }
            if let Some(ref mut gate) = self.noise_gate {
                gate.process_stereo(left, right);
            }
            self.eq.process(left);
            self.eq_r.process(right);
            if let Some(ref mut sp) = self.spatial {
                sp.process_stereo(left, right);
            }
            if let Some(ref mut sv) = self.smart_volume {
                sv.process_stereo(left, right);
            }
            if self.limiter_enabled {
                if let Some(ref mut lim) = self.limiter {
                    lim.process_stereo(left, right);
                }
            }
        } else {
            self.eq.process(left);
            self.eq_r.process(right);
            if let Some(ref mut sp) = self.spatial {
                sp.process_stereo(left, right);
            }
            if let Some(ref mut sv) = self.smart_volume {
                sv.process_stereo(left, right);
            }
            if self.limiter_enabled {
                if let Some(ref mut lim) = self.limiter {
                    lim.process_stereo(left, right);
                }
            }
        }

        self.vu_meter.reset();
        if !left.is_empty() {
            self.vu_meter.process(left);
        }
        if !right.is_empty() {
            self.vu_meter.process(right);
        }
        let peak = self.vu_meter.peak_dbfs();
        let rms = self.vu_meter.rms_dbfs();

        let snapshot = self.build_meter_snapshot(peak, rms);
        self.store_meter(snapshot);

        (peak, rms)
    }

    /// Returns a copy of the current meter reading in dBFS with real-time DSP telemetry.
    #[must_use]
    pub fn get_meter(&self) -> ChannelMeter {
        self.meter.read().map(|m| *m).unwrap_or_default()
    }

    /// Resets all internal DSP processor histories and meters.
    pub fn reset(&mut self) {
        self.eq.reset();
        self.eq_r.reset();
        self.vu_meter.reset();
        if let Some(ref mut sp) = self.spatial {
            sp.reset();
        }
        if let Some(ref mut sv) = self.smart_volume {
            sv.reset();
        }
        if let Some(ref mut ns) = self.noise_suppressor {
            ns.reset();
        }
        if let Some(ref mut ns_r) = self.noise_suppressor_r {
            ns_r.reset();
        }
        if let Some(ref mut gate) = self.noise_gate {
            gate.reset();
        }
        if let Some(ref mut comp) = self.compressor {
            comp.reset();
        }
        if let Some(ref mut lim) = self.limiter {
            lim.reset();
        }
    }

    /// Returns an immutable reference to the parametric equalizer.
    #[must_use]
    pub fn eq(&self) -> &ParametricEq {
        &self.eq
    }

    /// Returns a mutable reference to the parametric equalizer.
    pub fn eq_mut(&mut self) -> &mut ParametricEq {
        &mut self.eq
    }

    /// Returns a reference to the VU meter.
    #[must_use]
    pub fn vu_meter(&self) -> &VUMeter {
        &self.vu_meter
    }
}

struct StreamWorkerHandle {
    children: Arc<Mutex<Vec<Child>>>,
    thread: Option<JoinHandle<()>>,
}

/// Real-time in-process audio DSP engine coordinating all channel workers, streams,
/// zero-reload microphone sidetone, and the 10-second live Mic Test looper.
pub struct DspEngine {
    /// Active channel DSP workers mapped by channel ID.
    pub workers: HashMap<ChannelId, DspChannelWorker>,
    /// Per-channel routing and mix states.
    pub routing_state: Arc<RwLock<HashMap<ChannelId, ChannelRoutingState>>>,
    /// Whether streamer mode dual-bus is enabled.
    pub streamer_mode: Arc<AtomicBool>,
    // In-engine zero-reload real-time Mic sidetone state
    mic_monitor_enabled: Arc<AtomicBool>,
    mic_monitor_volume: Arc<AtomicU8>,
    mic_monitor_sink: Arc<RwLock<Option<String>>>,
    // 10-second Mic Test recorder & live DSP loop player state
    mic_test_state: Arc<RwLock<MicTestState>>,
    mic_test_buffer: Arc<Mutex<Vec<f32>>>,
    mic_test_cursor: Arc<AtomicUsize>,
    mic_worker_handle: Option<StreamWorkerHandle>,
    playback_worker_handles: HashMap<ChannelId, StreamWorkerHandle>,
}

impl Default for DspEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DspEngine {
    /// Creates a new DSP engine initialized with default channel workers and routing states.
    #[must_use]
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let mut workers = HashMap::new();

        let channels = [
            (
                ChannelId::Mic,
                Preset::get_preset_by_id("mic_broadcast_low").unwrap_or_default(),
            ),
            (
                ChannelId::Game,
                Preset::get_preset_by_id("game_flat").unwrap_or_default(),
            ),
            (
                ChannelId::Chat,
                Preset::get_preset_by_id("chat_flat").unwrap_or_default(),
            ),
            (
                ChannelId::Media,
                Preset::get_preset_by_id("media_flat").unwrap_or_default(),
            ),
            (
                ChannelId::Aux,
                Preset::get_preset_by_id("aux_flat").unwrap_or_default(),
            ),
            (
                ChannelId::Master,
                Preset::get_preset_by_id("game_flat").unwrap_or_default(),
            ),
        ];

        let mut routing = HashMap::new();
        for (channel, preset) in channels {
            workers.insert(
                channel,
                DspChannelWorker::new(channel, sample_rate, preset),
            );
            routing.insert(channel, ChannelRoutingState::default());
        }

        Self {
            workers,
            routing_state: Arc::new(RwLock::new(routing)),
            streamer_mode: Arc::new(AtomicBool::new(false)),
            mic_monitor_enabled: Arc::new(AtomicBool::new(false)),
            mic_monitor_volume: Arc::new(AtomicU8::new(100)),
            mic_monitor_sink: Arc::new(RwLock::new(None)),
            mic_test_state: Arc::new(RwLock::new(MicTestState::Idle)),
            mic_test_buffer: Arc::new(Mutex::new(Vec::with_capacity(MIC_TEST_MAX_SAMPLES))),
            mic_test_cursor: Arc::new(AtomicUsize::new(0)),
            mic_worker_handle: None,
            playback_worker_handles: HashMap::new(),
        }
    }

    /// Sets the full routing state for a specific channel.
    pub fn set_channel_routing(&self, channel: ChannelId, routing: ChannelRoutingState) {
        if let Ok(mut map) = self.routing_state.write() {
            map.insert(channel, routing);
        }
    }

    /// Sets the volume fader level (0 ..= 150) for a channel.
    pub fn set_channel_volume(&self, channel: ChannelId, volume: u8) {
        if let Ok(mut map) = self.routing_state.write() {
            let entry = map.entry(channel).or_default();
            entry.volume = volume.min(150);
        }
    }

    /// Sets the mute status for a channel.
    pub fn set_channel_mute(&self, channel: ChannelId, muted: bool) {
        if let Ok(mut map) = self.routing_state.write() {
            let entry = map.entry(channel).or_default();
            entry.muted = muted;
        }
    }

    /// Sets personal headphone mix routing for a channel.
    pub fn set_personal_mix(&self, channel: ChannelId, enabled: bool) {
        if let Ok(mut map) = self.routing_state.write() {
            let entry = map.entry(channel).or_default();
            entry.personal_mix = enabled;
        }
    }

    /// Sets stream audience mix routing for a channel.
    pub fn set_stream_mix(&self, channel: ChannelId, enabled: bool) {
        if let Ok(mut map) = self.routing_state.write() {
            let entry = map.entry(channel).or_default();
            entry.stream_mix = enabled;
        }
    }

    /// Sets dynamic streamer dual-bus mode.
    pub fn set_streamer_mode(&self, enabled: bool) {
        self.streamer_mode.store(enabled, Ordering::Relaxed);
    }

    /// Enables or disables zero-reload real-time microphone sidetone and sets its volume (`0..=150`).
    pub fn set_mic_monitor(&self, enabled: bool, volume: u8) {
        self.mic_monitor_volume
            .store(volume.min(150), Ordering::Relaxed);
        self.mic_monitor_enabled.store(enabled, Ordering::Relaxed);
    }

    /// Configures the target physical output sink name used for zero-reload mic sidetone and Mic Test playback.
    pub fn set_mic_monitor_sink(&self, sink_name: Option<String>) {
        let validated = sink_name.filter(|s| validate_pw_node_name(s).is_ok());
        if let Ok(mut guard) = self.mic_monitor_sink.write() {
            *guard = validated;
        }
    }

    /// Returns the current `(enabled, volume)` state of real-time microphone sidetone monitoring.
    #[must_use]
    pub fn get_mic_monitor_state(&self) -> (bool, u8) {
        (
            self.mic_monitor_enabled.load(Ordering::Relaxed),
            self.mic_monitor_volume.load(Ordering::Relaxed),
        )
    }

    /// Starts recording up to 10 seconds of raw pre-DSP microphone audio for live preset auditioning.
    pub fn start_mic_test_record(&self) {
        if let Ok(mut buf) = self.mic_test_buffer.lock() {
            buf.clear();
        }
        self.mic_test_cursor.store(0, Ordering::Relaxed);
        if let Ok(mut state) = self.mic_test_state.write() {
            *state = MicTestState::Recording;
        }
    }

    /// Stops Mic Test recording or loop playback and returns to [`MicTestState::Idle`].
    pub fn stop_mic_test(&self) {
        if let Ok(mut state) = self.mic_test_state.write() {
            *state = MicTestState::Idle;
        }
    }

    /// Plays back the recorded Mic Test buffer in a continuous loop through the live Mic DSP chain.
    ///
    /// Transitions to [`MicTestState::Idle`] if no audio has been recorded yet.
    pub fn play_mic_test_loop(&self) {
        let has_audio = self
            .mic_test_buffer
            .lock()
            .map(|b| !b.is_empty())
            .unwrap_or(false);
        self.mic_test_cursor.store(0, Ordering::Relaxed);
        if let Ok(mut state) = self.mic_test_state.write() {
            *state = if has_audio {
                MicTestState::PlayingLoop
            } else {
                MicTestState::Idle
            };
        }
    }

    /// Returns the current state of the 10-second Mic Test recorder/looper.
    #[must_use]
    pub fn mic_test_state(&self) -> MicTestState {
        self.mic_test_state
            .read()
            .map(|s| *s)
            .unwrap_or(MicTestState::Idle)
    }

    /// Returns an instantaneous snapshot of volume meters and DSP telemetry across all channels
    /// with smooth decay for genuinely idle channels.
    #[must_use]
    pub fn sample_meters(&self) -> HashMap<ChannelId, ChannelMeter> {
        let now = Instant::now();
        let routing_guard = self.routing_state.read().ok();
        let is_master_muted = routing_guard
            .as_ref()
            .and_then(|r| r.get(&ChannelId::Master))
            .map(|s| s.muted)
            .unwrap_or(false);

        let mut meters = HashMap::with_capacity(self.workers.len());
        let mut sum_lin_peak = 0.0_f32;
        let mut sum_lin_rms = 0.0_f32;

        for (&channel, worker) in &self.workers {
            let elapsed = worker
                .last_frame_instant
                .read()
                .map(|t| now.saturating_duration_since(*t))
                .unwrap_or(Duration::from_secs(1));

            let ch_routing = routing_guard
                .as_ref()
                .and_then(|r| r.get(&channel))
                .copied()
                .unwrap_or_default();

            let mut m = worker.get_meter();

            // If channel is idle (>80ms without frames), smoothly decay meters towards -100 dBFS
            if elapsed > Duration::from_millis(80) {
                let decay_step = 6.0_f32;
                m.peak_dbfs = (m.peak_dbfs - decay_step).max(-100.0);
                m.rms_dbfs = (m.rms_dbfs - decay_step).max(-100.0);
                m.compressor_gr_db = (m.compressor_gr_db - 2.0).max(0.0);
                if let Ok(mut guard) = worker.meter.write() {
                    *guard = m;
                }
            }

            // Mic mute forces mic meter to -100 dBFS (unless auditioning recorded Mic Test loop)
            let is_mic_test_loop =
                channel == ChannelId::Mic && self.mic_test_state() == MicTestState::PlayingLoop;
            if channel == ChannelId::Mic && ch_routing.muted && !is_mic_test_loop {
                m.peak_dbfs = -100.0;
                m.rms_dbfs = -100.0;
                m.gate_open = false;
                m.compressor_gr_db = 0.0;
            }

            meters.insert(channel, m);

            // Master meter: true acoustic energy sum of active personal-mix playback channels
            if matches!(
                channel,
                ChannelId::Game | ChannelId::Chat | ChannelId::Media | ChannelId::Aux
            ) && ch_routing.personal_mix
                && !ch_routing.muted
                && !is_master_muted
            {
                if m.peak_dbfs > -99.0 {
                    sum_lin_peak += 10.0_f32.powf(m.peak_dbfs / 10.0);
                }
                if m.rms_dbfs > -99.0 {
                    sum_lin_rms += 10.0_f32.powf(m.rms_dbfs / 10.0);
                }
            }
        }

        let master_peak = if sum_lin_peak > 0.0 {
            (10.0 * sum_lin_peak.log10()).clamp(-100.0, 0.0)
        } else {
            -100.0
        };
        let master_rms = if sum_lin_rms > 0.0 {
            (10.0 * sum_lin_rms.log10()).clamp(-100.0, 0.0)
        } else {
            -100.0
        };

        meters.insert(
            ChannelId::Master,
            ChannelMeter {
                peak_dbfs: master_peak,
                rms_dbfs: master_rms,
                ..ChannelMeter::default()
            },
        );

        meters
    }

    /// Updates the active audio preset for a specific channel.
    pub fn update_channel_preset(&mut self, channel: ChannelId, preset: &Preset) {
        if let Some(worker) = self.workers.get_mut(&channel) {
            worker.update_preset(preset);
        }
    }

    /// Spawns stereo audio capture & playback workers for a playback channel (`Game`, `Chat`, `Media`, `Aux`)
    /// with supervisor auto-restart, single-stage perceptual fader curve, lookahead safety limiter,
    /// personal mix, and zombie-free dynamic stream mix.
    pub fn spawn_playback_worker(
        &mut self,
        channel: ChannelId,
        monitor_source: &str,
        target_sink: &str,
    ) {
        self.stop_playback_worker(channel);

        if let Err(err) = validate_pw_node_name(monitor_source) {
            tracing::error!("Rejected unsafe monitor_source for {channel}: {err}");
            return;
        }
        if let Err(err) = validate_pw_node_name(target_sink) {
            tracing::error!("Rejected unsafe target_sink for {channel}: {err}");
            return;
        }

        let worker = match self.workers.get(&channel) {
            Some(w) => w,
            None => return,
        };

        let active = worker.active.clone();
        let preset_arc = worker.preset.clone();
        let meter_arc = worker.meter.clone();
        let last_frame_instant = worker.last_frame_instant.clone();
        let routing_state_arc = self.routing_state.clone();
        let streamer_mode_arc = self.streamer_mode.clone();
        active.store(true, Ordering::Relaxed);

        let children_holder = Arc::new(Mutex::new(Vec::new()));
        let children_for_thread = children_holder.clone();

        let monitor_source_arg = format!("--device={monitor_source}");
        let target_sink_arg = format!("--device={target_sink}");

        let thread = std::thread::Builder::new()
            .name(format!("voicegg-{channel}-worker"))
            .spawn(move || {
                let initial_preset = preset_arc.read().map(|p| p.clone()).unwrap_or_default();
                let mut last_preset = initial_preset.clone();
                let mut dsp = DspChannelWorker::new(channel, 48_000.0, initial_preset);
                let mut master_limiter = Limiter::new(48_000.0, -0.5, 25.0);

                // 480 stereo frames (10 ms at 48 kHz) = 960 f32 samples = 3840 bytes
                let mut buf_bytes = [0u8; 960 * 4];
                let silence_bytes = [0u8; 960 * 4];
                let mut left = [0.0f32; 480];
                let mut right = [0.0f32; 480];

                while active.load(Ordering::Relaxed) {
                    let mut cap_cmd = Command::new("parec");
                    cap_cmd.args([
                        "--format=float32le",
                        "--rate=48000",
                        "--channels=2",
                        "--raw",
                        "--latency-msec=5",
                        &monitor_source_arg,
                        "--property=media.role=filter",
                        &format!("--property=application.name=VoiceGG {channel} Capture"),
                        "--property=node.passive=true",
                    ]);
                    cap_cmd.stdout(Stdio::piped()).stderr(Stdio::null());

                    let mut play_cmd = Command::new("pacat");
                    play_cmd.args([
                        "--playback",
                        "--format=float32le",
                        "--rate=48000",
                        "--channels=2",
                        "--raw",
                        "--latency-msec=5",
                        &target_sink_arg,
                        "--property=media.role=filter",
                        &format!("--property=application.name=VoiceGG {channel} DSP"),
                    ]);
                    play_cmd.stdin(Stdio::piped()).stderr(Stdio::null());

                    let cap_res = cap_cmd.spawn();
                    let play_res = play_cmd.spawn();

                    let (mut cap_child, mut play_child) = match (cap_res, play_res) {
                        (Ok(c), Ok(p)) => (c, p),
                        (cap_r, play_r) => {
                            if let Ok(mut c) = cap_r {
                                let _ = c.kill();
                                let _ = c.wait();
                            }
                            if let Ok(mut p) = play_r {
                                let _ = p.kill();
                                let _ = p.wait();
                            }
                            tracing::warn!(
                                "parec/pacat unavailable or failed for playback channel {channel}; backing off"
                            );
                            std::thread::sleep(Duration::from_millis(250));
                            continue;
                        }
                    };

                    let mut cap_stdout = cap_child.stdout.take();
                    let mut play_stdin = play_child.stdin.take();

                    {
                        if let Ok(mut guard) = children_for_thread.lock() {
                            guard.clear();
                            guard.push(cap_child);
                            guard.push(play_child);
                        }
                    }

                    // Tracked stream-mix child so it is killed & reaped cleanly on toggle/disconnect
                    let mut stream_child: Option<(Child, ChildStdin)> = None;

                    // Inner I/O stream processing loop
                    while active.load(Ordering::Relaxed) {
                        if let Ok(p) = preset_arc.try_read() {
                            if *p != last_preset {
                                dsp.update_preset(&p);
                                last_preset = p.clone();
                            }
                        }

                        if let Some(ref mut reader) = cap_stdout {
                            if reader.read_exact(&mut buf_bytes).is_err() {
                                break;
                            }
                        } else {
                            break;
                        }

                        // MSRV 1.80-compatible chunk decoding
                        for (i, pair) in buf_bytes.chunks_exact(8).enumerate() {
                            left[i] = decode_le_f32_safe(&pair[0..4]);
                            right[i] = decode_le_f32_safe(&pair[4..8]);
                        }

                        // 1. Process stereo DSP and publish telemetry + shared timestamp
                        dsp.process_stereo_frame(&mut left, &mut right);
                        let snapshot = dsp.get_meter();
                        if let Ok(mut m) = meter_arc.write() {
                            *m = snapshot;
                        }
                        if let Ok(mut t) = last_frame_instant.write() {
                            *t = Instant::now();
                        }

                        // 2. Query channel routing state
                        let routing = routing_state_arc
                            .read()
                            .ok()
                            .and_then(|m| m.get(&channel).copied())
                            .unwrap_or_default();

                        // 3. Single-stage perceptual fader curve & 1.5 ms lookahead safety limiter
                        let gain = if routing.muted {
                            0.0
                        } else {
                            fader_gain(routing.volume)
                        };
                        for i in 0..480 {
                            left[i] *= gain;
                            right[i] *= gain;
                        }
                        master_limiter.process_stereo(&mut left, &mut right);

                        // 4. Encode fader-scaled stereo PCM
                        for i in 0..480 {
                            let bl = left[i].to_le_bytes();
                            let br = right[i].to_le_bytes();
                            let base = i * 8;
                            buf_bytes[base..base + 4].copy_from_slice(&bl);
                            buf_bytes[base + 4..base + 8].copy_from_slice(&br);
                        }

                        // 5. Personal mix output (to voicegg_sink_master)
                        let personal_buf = if routing.personal_mix && !routing.muted {
                            &buf_bytes
                        } else {
                            &silence_bytes
                        };

                        if let Some(ref mut writer) = play_stdin {
                            if writer.write_all(personal_buf).is_err() {
                                break;
                            }
                            let _ = writer.flush();
                        } else {
                            break;
                        }

                        // 6. Stream mix output (zombie-free lifecycle)
                        let is_streamer = streamer_mode_arc.load(Ordering::Relaxed);
                        if is_streamer {
                            if stream_child.is_none() {
                                let mut stream_cmd = Command::new("pacat");
                                stream_cmd.args([
                                    "--playback",
                                    "--format=float32le",
                                    "--rate=48000",
                                    "--channels=2",
                                    "--raw",
                                    "--latency-msec=5",
                                    "--device=voicegg_stream_mix_sink",
                                    "--property=media.role=filter",
                                    &format!("--property=application.name=VoiceGG {channel} StreamMix"),
                                ]);
                                stream_cmd.stdin(Stdio::piped()).stderr(Stdio::null());
                                if let Ok(mut s_child) = stream_cmd.spawn() {
                                    if let Some(s_stdin) = s_child.stdin.take() {
                                        stream_child = Some((s_child, s_stdin));
                                    } else {
                                        let _ = s_child.kill();
                                        let _ = s_child.wait();
                                    }
                                }
                            }

                            let mut write_failed = false;
                            if let Some((_, ref mut sw)) = stream_child {
                                let stream_buf = if routing.stream_mix && !routing.muted {
                                    &buf_bytes
                                } else {
                                    &silence_bytes
                                };
                                if sw.write_all(stream_buf).is_err() {
                                    write_failed = true;
                                } else {
                                    let _ = sw.flush();
                                }
                            }
                            if write_failed {
                                reap_child_stream(&mut stream_child);
                            }
                        } else if stream_child.is_some() {
                            reap_child_stream(&mut stream_child);
                        }
                    }

                    // Clean up dynamic stream child and core children on EOF or shutdown
                    reap_child_stream(&mut stream_child);
                    if let Ok(mut guard) = children_for_thread.lock() {
                        for child in guard.iter_mut() {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                        guard.clear();
                    }

                    if !active.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            })
            .ok();

        self.playback_worker_handles.insert(
            channel,
            StreamWorkerHandle {
                children: children_holder,
                thread,
            },
        );
    }

    /// Stops a single playback channel worker and terminates its child processes.
    pub fn stop_playback_worker(&mut self, channel: ChannelId) {
        if let Some(mut handle) = self.playback_worker_handles.remove(&channel) {
            if let Some(worker) = self.workers.get(&channel) {
                worker.active.store(false, Ordering::Relaxed);
            }
            if let Ok(mut guard) = handle.children.lock() {
                for child in guard.iter_mut() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                guard.clear();
            }
            if let Some(th) = handle.thread.take() {
                let _ = th.join();
            }
        }
    }

    /// Stops all active playback channel workers (`Game`, `Chat`, `Media`, `Aux`).
    pub fn stop_playback_workers(&mut self) {
        let channels: Vec<ChannelId> = self.playback_worker_handles.keys().copied().collect();
        for ch in channels {
            self.stop_playback_worker(ch);
        }
    }

    /// Spawns audio capture & playback workers for Mic using `parec` and `pacat` float32 streams
    /// with supervisor auto-retry recovery, zero-reload real-time sidetone, 10-second live Mic Test
    /// recording/loopback, mute silence guard, and zombie-free stream mix.
    pub fn spawn_mic_worker(&mut self, source_device: Option<&str>, target_sink: Option<&str>) {
        self.stop_mic_worker();

        let target_sink_str = target_sink.unwrap_or("voicegg_mic_sink");
        if let Err(err) = validate_pw_node_name(target_sink_str) {
            tracing::error!("Rejected unsafe target_sink for Mic: {err}");
            return;
        }

        let validated_source_arg = match source_device {
            Some(src) if !src.is_empty() && src != "default" => {
                if let Err(err) = validate_pw_node_name(src) {
                    tracing::error!("Rejected unsafe source_device for Mic: {err}");
                    return;
                }
                Some(format!("--device={src}"))
            }
            _ => None,
        };
        let target_sink_arg = format!("--device={target_sink_str}");

        let mic_worker = match self.workers.get(&ChannelId::Mic) {
            Some(w) => w,
            None => return,
        };

        let active = mic_worker.active.clone();
        let preset_arc = mic_worker.preset.clone();
        let meter_arc = mic_worker.meter.clone();
        let last_frame_instant = mic_worker.last_frame_instant.clone();
        let routing_state_arc = self.routing_state.clone();
        let streamer_mode_arc = self.streamer_mode.clone();
        let monitor_enabled_arc = self.mic_monitor_enabled.clone();
        let monitor_volume_arc = self.mic_monitor_volume.clone();
        let monitor_sink_arc = self.mic_monitor_sink.clone();
        let test_state_arc = self.mic_test_state.clone();
        let test_buffer_arc = self.mic_test_buffer.clone();
        let test_cursor_arc = self.mic_test_cursor.clone();
        active.store(true, Ordering::Relaxed);

        let children_holder = Arc::new(Mutex::new(Vec::new()));
        let children_for_thread = children_holder.clone();

        let thread = std::thread::Builder::new()
            .name("voicegg-mic-worker".to_string())
            .spawn(move || {
                let initial_preset = preset_arc.read().map(|p| p.clone()).unwrap_or_default();
                let mut last_preset = initial_preset.clone();
                let mut dsp = DspChannelWorker::new(ChannelId::Mic, 48_000.0, initial_preset);
                let mut mic_safety_limiter = Limiter::new(48_000.0, -0.5, 25.0);

                let mut buf_bytes = [0u8; 480 * 4];
                let silence_bytes = [0u8; 480 * 4];
                let mut samples = [0.0f32; 480];
                let mut mic_stereo_bytes = [0u8; 480 * 2 * 4];
                let mut monitor_stereo_bytes = [0u8; 480 * 2 * 4];
                let silence_stereo_bytes = [0u8; 480 * 2 * 4];

                while active.load(Ordering::Relaxed) {
                    let mut cap_cmd = Command::new("parec");
                    cap_cmd.args([
                        "--format=float32le",
                        "--rate=48000",
                        "--channels=1",
                        "--raw",
                        "--latency-msec=5",
                        "--property=media.role=filter",
                        "--property=application.name=VoiceGG Mic Capture",
                    ]);
                    if let Some(ref src_arg) = validated_source_arg {
                        cap_cmd.arg(src_arg);
                    }
                    cap_cmd.stdout(Stdio::piped()).stderr(Stdio::null());

                    let mut play_cmd = Command::new("pacat");
                    play_cmd.args([
                        "--playback",
                        "--format=float32le",
                        "--rate=48000",
                        "--channels=1",
                        "--raw",
                        "--latency-msec=5",
                        &target_sink_arg,
                        "--property=media.role=filter",
                        "--property=application.name=VoiceGG Mic DSP",
                    ]);
                    play_cmd.stdin(Stdio::piped()).stderr(Stdio::null());

                    let cap_res = cap_cmd.spawn();
                    let play_res = play_cmd.spawn();

                    let (mut cap_child, mut play_child) = match (cap_res, play_res) {
                        (Ok(c), Ok(p)) => (c, p),
                        (cap_r, play_r) => {
                            if let Ok(mut c) = cap_r {
                                let _ = c.kill();
                                let _ = c.wait();
                            }
                            if let Ok(mut p) = play_r {
                                let _ = p.kill();
                                let _ = p.wait();
                            }
                            tracing::warn!(
                                "parec/pacat unavailable or failed for Mic; backing off 250ms and retrying"
                            );
                            std::thread::sleep(Duration::from_millis(250));
                            continue;
                        }
                    };

                    let mut cap_stdout = cap_child.stdout.take();
                    let mut play_stdin = play_child.stdin.take();

                    {
                        if let Ok(mut guard) = children_for_thread.lock() {
                            guard.clear();
                            guard.push(cap_child);
                            guard.push(play_child);
                        }
                    }

                    let mut stream_child: Option<(Child, ChildStdin)> = None;
                    let mut monitor_child: Option<(Child, ChildStdin, String)> = None;

                    while active.load(Ordering::Relaxed) {
                        if let Ok(p) = preset_arc.try_read() {
                            if *p != last_preset {
                                dsp.update_preset(&p);
                                last_preset = p.clone();
                            }
                        }

                        if let Some(ref mut reader) = cap_stdout {
                            if reader.read_exact(&mut buf_bytes).is_err() {
                                break;
                            }
                        } else {
                            break;
                        }

                        // MSRV 1.80-compatible PCM decoding
                        for (i, chunk) in buf_bytes.chunks_exact(4).enumerate() {
                            samples[i] = decode_le_f32_safe(chunk);
                        }

                        // 0. 10-second Mic Test Recorder & Live DSP Loop Player
                        let mut current_test_state = test_state_arc
                            .read()
                            .map(|s| *s)
                            .unwrap_or(MicTestState::Idle);

                        match current_test_state {
                            MicTestState::Recording => {
                                let mut finished = false;
                                if let Ok(mut rec_buf) = test_buffer_arc.lock() {
                                    let remaining = MIC_TEST_MAX_SAMPLES.saturating_sub(rec_buf.len());
                                    let to_copy = remaining.min(samples.len());
                                    rec_buf.extend_from_slice(&samples[..to_copy]);
                                    if rec_buf.len() >= MIC_TEST_MAX_SAMPLES {
                                        finished = true;
                                    }
                                }
                                if finished {
                                    test_cursor_arc.store(0, Ordering::Relaxed);
                                    if let Ok(mut st) = test_state_arc.write() {
                                        *st = MicTestState::PlayingLoop;
                                    }
                                    current_test_state = MicTestState::PlayingLoop;
                                }
                            }
                            MicTestState::PlayingLoop => {
                                let mut has_loop_data = false;
                                if let Ok(rec_buf) = test_buffer_arc.lock() {
                                    if !rec_buf.is_empty() {
                                        let len = rec_buf.len();
                                        let mut cursor =
                                            test_cursor_arc.load(Ordering::Relaxed) % len;
                                        for s in samples.iter_mut() {
                                            *s = rec_buf[cursor];
                                            cursor += 1;
                                            if cursor >= len {
                                                cursor = 0;
                                            }
                                        }
                                        test_cursor_arc.store(cursor, Ordering::Relaxed);
                                        has_loop_data = true;
                                    }
                                }
                                if !has_loop_data {
                                    if let Ok(mut st) = test_state_arc.write() {
                                        *st = MicTestState::Idle;
                                    }
                                    current_test_state = MicTestState::Idle;
                                }
                            }
                            MicTestState::Idle => {}
                        }

                        // 1. Process Mic DSP chain (Preamp -> DFN3 AI -> RMS Gate -> EQ -> Comp -> Limiter)
                        dsp.process_mono_frame(&mut samples);
                        let snapshot = dsp.get_meter();
                        if let Ok(mut m) = meter_arc.write() {
                            *m = snapshot;
                        }
                        if let Ok(mut t) = last_frame_instant.write() {
                            *t = Instant::now();
                        }

                        // 2. Query routing state
                        let routing = routing_state_arc
                            .read()
                            .ok()
                            .and_then(|m| m.get(&ChannelId::Mic).copied())
                            .unwrap_or_default();

                        let is_playing_test_loop =
                            current_test_state == MicTestState::PlayingLoop;

                        // 3. Single-stage perceptual fader & 1.5 ms lookahead safety limiter
                        let gain = if routing.muted && !is_playing_test_loop {
                            0.0
                        } else {
                            fader_gain(routing.volume)
                        };
                        for s in samples.iter_mut() {
                            *s *= gain;
                        }
                        mic_safety_limiter.process_slice(&mut samples);

                        // 4. Encode mono samples
                        for (i, &s) in samples.iter().enumerate() {
                            let b = s.to_le_bytes();
                            buf_bytes[i * 4..i * 4 + 4].copy_from_slice(&b);
                        }

                        // 5. Write to voicegg_mic_sink (muted when user muted OR during Mic Test loop
                        //    so Discord/chat apps never hear the audition loop)
                        let play_buf = if routing.muted || is_playing_test_loop {
                            &silence_bytes
                        } else {
                            &buf_bytes
                        };
                        if let Some(ref mut writer) = play_stdin {
                            if writer.write_all(play_buf).is_err() {
                                break;
                            }
                            let _ = writer.flush();
                        } else {
                            break;
                        }

                        // 6. Zero-reload real-time Mic Sidetone / Mic Test Playback to physical sink
                        let mon_enabled = monitor_enabled_arc.load(Ordering::Relaxed);
                        let need_monitor = mon_enabled || is_playing_test_loop;
                        let target_mon_sink = if need_monitor {
                            monitor_sink_arc.read().ok().and_then(|s| s.clone())
                        } else {
                            None
                        };

                        if let Some(phys_sink) =
                            target_mon_sink.filter(|s| validate_pw_node_name(s).is_ok())
                        {
                            // Reap and respawn only if the physical output sink changed
                            let sink_changed = monitor_child
                                .as_ref()
                                .is_some_and(|(_, _, active_sink)| active_sink != &phys_sink);
                            if sink_changed {
                                reap_monitor_stream(&mut monitor_child);
                            }

                            if monitor_child.is_none() {
                                let dev_arg = format!("--device={phys_sink}");
                                let mut mon_cmd = Command::new("pacat");
                                mon_cmd.args([
                                    "--playback",
                                    "--format=float32le",
                                    "--rate=48000",
                                    "--channels=2",
                                    "--raw",
                                    "--latency-msec=5",
                                    &dev_arg,
                                    "--property=media.role=filter",
                                    "--property=application.name=VoiceGG Mic Monitor",
                                ]);
                                mon_cmd.stdin(Stdio::piped()).stderr(Stdio::null());
                                if let Ok(mut m_child) = mon_cmd.spawn() {
                                    if let Some(m_stdin) = m_child.stdin.take() {
                                        monitor_child = Some((m_child, m_stdin, phys_sink));
                                    } else {
                                        let _ = m_child.kill();
                                        let _ = m_child.wait();
                                    }
                                }
                            }

                            let mut mon_write_failed = false;
                            if let Some((_, ref mut mw, _)) = monitor_child {
                                let mon_buf = if routing.muted && !is_playing_test_loop {
                                    &silence_stereo_bytes
                                } else {
                                    let vol_raw = monitor_volume_arc.load(Ordering::Relaxed).min(150);
                                    let mon_gain = if is_playing_test_loop && vol_raw == 0 {
                                        1.0
                                    } else {
                                        f32::from(vol_raw) / 100.0
                                    };
                                    for (i, &s) in samples.iter().enumerate() {
                                        let scaled = (s * mon_gain).clamp(-0.98, 0.98);
                                        let b = scaled.to_le_bytes();
                                        let base = i * 8;
                                        monitor_stereo_bytes[base..base + 4].copy_from_slice(&b);
                                        monitor_stereo_bytes[base + 4..base + 8]
                                            .copy_from_slice(&b);
                                    }
                                    &monitor_stereo_bytes
                                };
                                if mw.write_all(mon_buf).is_err() {
                                    mon_write_failed = true;
                                } else {
                                    let _ = mw.flush();
                                }
                            }
                            if mon_write_failed {
                                reap_monitor_stream(&mut monitor_child);
                            }
                        } else if monitor_child.is_some() {
                            reap_monitor_stream(&mut monitor_child);
                        }

                        // 7. Stream mix output (zombie-free lifecycle; muted during Mic Test loop)
                        let is_streamer = streamer_mode_arc.load(Ordering::Relaxed);
                        if is_streamer {
                            if stream_child.is_none() {
                                let mut stream_cmd = Command::new("pacat");
                                stream_cmd.args([
                                    "--playback",
                                    "--format=float32le",
                                    "--rate=48000",
                                    "--channels=2",
                                    "--raw",
                                    "--latency-msec=5",
                                    "--device=voicegg_stream_mix_sink",
                                    "--property=media.role=filter",
                                    "--property=application.name=VoiceGG Mic StreamMix",
                                ]);
                                stream_cmd.stdin(Stdio::piped()).stderr(Stdio::null());
                                if let Ok(mut s_child) = stream_cmd.spawn() {
                                    if let Some(s_stdin) = s_child.stdin.take() {
                                        stream_child = Some((s_child, s_stdin));
                                    } else {
                                        let _ = s_child.kill();
                                        let _ = s_child.wait();
                                    }
                                }
                            }

                            let mut write_failed = false;
                            if let Some((_, ref mut sw)) = stream_child {
                                let mic_stream_buf = if routing.stream_mix
                                    && !routing.muted
                                    && !is_playing_test_loop
                                {
                                    for (i, &s) in samples.iter().enumerate() {
                                        let b = s.to_le_bytes();
                                        let base = i * 8;
                                        mic_stereo_bytes[base..base + 4].copy_from_slice(&b);
                                        mic_stereo_bytes[base + 4..base + 8].copy_from_slice(&b);
                                    }
                                    &mic_stereo_bytes
                                } else {
                                    &silence_stereo_bytes
                                };
                                if sw.write_all(mic_stream_buf).is_err() {
                                    write_failed = true;
                                } else {
                                    let _ = sw.flush();
                                }
                            }
                            if write_failed {
                                reap_child_stream(&mut stream_child);
                            }
                        } else if stream_child.is_some() {
                            reap_child_stream(&mut stream_child);
                        }
                    }

                    reap_monitor_stream(&mut monitor_child);
                    reap_child_stream(&mut stream_child);
                    if let Ok(mut guard) = children_for_thread.lock() {
                        for child in guard.iter_mut() {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                        guard.clear();
                    }

                    if !active.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            })
            .ok();

        self.mic_worker_handle = Some(StreamWorkerHandle {
            children: children_holder,
            thread,
        });
    }

    /// Stops the microphone background capture and playback worker.
    pub fn stop_mic_worker(&mut self) {
        if let Some(mut handle) = self.mic_worker_handle.take() {
            if let Some(worker) = self.workers.get(&ChannelId::Mic) {
                worker.active.store(false, Ordering::Relaxed);
            }
            if let Ok(mut guard) = handle.children.lock() {
                for child in guard.iter_mut() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                guard.clear();
            }
            if let Some(th) = handle.thread.take() {
                let _ = th.join();
            }
        }
    }

    /// Stops all channel workers, active processes, and background threads gracefully.
    pub fn stop_all(&mut self) {
        self.stop_mic_worker();
        self.stop_playback_workers();
        for worker in self.workers.values() {
            worker.active.store(false, Ordering::Relaxed);
        }
    }
}

impl Drop for DspEngine {
    fn drop(&mut self) {
        self.stop_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;
    use voicegg_core::{SmartVolumeConfig, SpatialConfig};

    #[test]
    fn test_fader_gain_perceptual_curve() {
        assert_eq!(fader_gain(0), 0.0);
        assert!((fader_gain(50) - 0.25).abs() < 1e-5);
        assert!((fader_gain(100) - 1.0).abs() < 1e-5);
        assert!((fader_gain(125) - 1.5).abs() < 1e-5);
        assert!((fader_gain(150) - 2.0).abs() < 1e-5);
        assert!((fader_gain(200) - 2.0).abs() < 1e-5); // clamped at 150%
    }

    #[test]
    fn test_channel_worker_creation_and_mono_processing() {
        let preset = Preset::get_preset_by_id("mic_broadcast").unwrap_or_default();
        assert_eq!(preset.id, "mic_broadcast_low");
        let mut worker = DspChannelWorker::new(ChannelId::Mic, 48_000.0, preset);

        // Feed 30 frames (300 ms) of speech-like modulated formant harmonic complex
        // (natural pitch contour + syllabic envelope so DFN3 recognizes active human voice
        // instead of stationary motor hum, clears the 30 ms ALGORITHM_DELAY, and opens the RMS gate)
        let mut t = 0usize;
        let mut last_peak = -100.0_f32;
        let mut last_rms = -100.0_f32;
        for _ in 0..30 {
            let mut buffer = [0.0_f32; 480];
            for (i, s) in buffer.iter_mut().enumerate() {
                let sec = (t + i) as f32 / 48_000.0;
                let f0 = 180.0 + 18.0 * (2.0 * PI * 3.0 * sec).sin();
                let env = 0.65 + 0.35 * (2.0 * PI * 4.5 * sec).sin();
                *s = env
                    * (0.22 * (2.0 * PI * f0 * sec).sin()
                        + 0.16 * (2.0 * PI * 2.0 * f0 * sec).sin()
                        + 0.12 * (2.0 * PI * 4.0 * f0 * sec).sin()
                        + 0.08 * (2.0 * PI * 8.0 * f0 * sec).sin());
            }
            t += 480;
            let (p, r) = worker.process_mono_frame(&mut buffer);
            last_peak = p;
            last_rms = r;
        }

        let meter = worker.get_meter();
        println!(
            "Mic worker speech test: peak={last_peak:.1} dBFS, rms={last_rms:.1} dBFS, gate_open={}, gr={:.2} dB, lsnr={:.2} dB",
            meter.gate_open, meter.compressor_gr_db, meter.ai_lsnr_db
        );

        assert!(last_peak > -40.0, "Expected peak > -40 dBFS, got {last_peak}");
        assert!(last_rms > -45.0, "Expected rms > -45 dBFS, got {last_rms}");

        assert_eq!(meter.peak_dbfs, last_peak);
        assert_eq!(meter.rms_dbfs, last_rms);
        assert!(meter.gate_open, "Expected Mic gate to be open on active voice");
        assert!(meter.ai_lsnr_db.is_finite());
        assert!(meter.compressor_gr_db >= 0.0);
    }

    #[test]
    fn test_channel_worker_chat_dual_mono_dfn3_processing() {
        let preset = Preset::get_preset_by_id("chat_clear_voice").unwrap_or_default();
        let mut worker = DspChannelWorker::new(ChannelId::Chat, 48_000.0, preset);

        let mut t = 0usize;
        let mut peak = -100.0_f32;
        for _ in 0..10 {
            let mut left = [0.0_f32; 480];
            let mut right = [0.0_f32; 480];
            for i in 0..480 {
                let sec = (t + i) as f32 / 48_000.0;
                let voice = 0.18 * (2.0 * PI * 220.0 * sec).sin()
                    + 0.12 * (2.0 * PI * 440.0 * sec).sin()
                    + 0.08 * (2.0 * PI * 880.0 * sec).sin();
                left[i] = voice;
                right[i] = voice * 0.7;
            }
            t += 480;
            let (p, _) = worker.process_stereo_frame(&mut left, &mut right);
            peak = p;
            for (&l, &r) in left.iter().zip(right.iter()) {
                assert!(l.is_finite() && r.is_finite());
            }
        }
        assert!(peak > -60.0, "Expected Chat stereo voice signal to pass, got {peak}");
        assert!(worker.get_meter().ai_lsnr_db.is_finite());
    }

    #[test]
    fn test_channel_worker_stereo_processing_with_spatial_and_smart_volume() {
        let mut preset = Preset::get_preset_by_id("game_flat").unwrap_or_default();
        preset.spatial = Some(SpatialConfig {
            enabled: true,
            immersion_pct: 75,
            distance_pct: 60,
        });
        preset.smart_volume = Some(SmartVolumeConfig {
            enabled: true,
            mode: "loud".to_string(),
        });
        let mut worker = DspChannelWorker::new(ChannelId::Game, 48_000.0, preset);

        let mut left = vec![0.2_f32; 256];
        let mut right = vec![-0.1_f32; 256];
        let (peak, rms) = worker.process_stereo_frame(&mut left, &mut right);

        assert!(peak > -100.0);
        assert!(rms > -100.0);
    }

    #[test]
    fn test_dsp_engine_lifecycle_and_presets() {
        let mut engine = DspEngine::new();

        assert!(engine.workers.contains_key(&ChannelId::Mic));
        assert!(engine.workers.contains_key(&ChannelId::Game));
        assert!(engine.workers.contains_key(&ChannelId::Chat));
        assert!(engine.workers.contains_key(&ChannelId::Media));
        assert!(engine.workers.contains_key(&ChannelId::Aux));

        let meters = engine.sample_meters();
        assert!(meters.contains_key(&ChannelId::Mic));

        let new_preset = Preset::get_preset_by_id("game_cs2").unwrap_or_default();
        engine.update_channel_preset(ChannelId::Game, &new_preset);

        let p = engine
            .workers
            .get(&ChannelId::Game)
            .unwrap()
            .preset
            .read()
            .unwrap();
        assert_eq!(p.id, "game_cs2");
    }

    #[test]
    fn test_dsp_engine_mic_monitor_and_mic_test_state_machine() {
        let engine = DspEngine::new();

        assert_eq!(engine.get_mic_monitor_state(), (false, 100));
        engine.set_mic_monitor_sink(Some("alsa_output.pci-0000_00_1f.3.analog-stereo".to_string()));
        engine.set_mic_monitor(true, 85);
        assert_eq!(engine.get_mic_monitor_state(), (true, 85));

        // Reject unsafe sink name
        engine.set_mic_monitor_sink(Some("--bad;rm -rf /".to_string()));
        assert!(engine.mic_monitor_sink.read().unwrap().is_none());

        // Mic test state machine
        assert_eq!(engine.mic_test_state(), MicTestState::Idle);
        // Playing empty buffer stays Idle
        engine.play_mic_test_loop();
        assert_eq!(engine.mic_test_state(), MicTestState::Idle);

        engine.start_mic_test_record();
        assert_eq!(engine.mic_test_state(), MicTestState::Recording);
        {
            let mut buf = engine.mic_test_buffer.lock().unwrap();
            buf.extend_from_slice(&[0.1_f32; 480]);
        }
        engine.play_mic_test_loop();
        assert_eq!(engine.mic_test_state(), MicTestState::PlayingLoop);

        engine.stop_mic_test();
        assert_eq!(engine.mic_test_state(), MicTestState::Idle);
    }

    #[test]
    fn test_dsp_engine_spawn_and_stop_all() {
        let mut engine = DspEngine::new();
        engine.spawn_mic_worker(None, None);

        std::thread::sleep(Duration::from_millis(30));

        engine.stop_all();
        assert!(!engine
            .workers
            .get(&ChannelId::Mic)
            .unwrap()
            .active
            .load(Ordering::Relaxed));
    }

    #[test]
    fn test_dsp_engine_rejects_unsafe_device_args() {
        let mut engine = DspEngine::new();
        engine.spawn_playback_worker(ChannelId::Game, "--bad-flag", "voicegg_sink_master");
        assert!(!engine.playback_worker_handles.contains_key(&ChannelId::Game));

        engine.spawn_mic_worker(Some("alsa;evil"), Some("voicegg_mic_sink"));
        assert!(engine.mic_worker_handle.is_none());
    }

    #[test]
    fn test_dsp_engine_routing_state_and_faders() {
        let engine = DspEngine::new();

        engine.set_channel_volume(ChannelId::Game, 120);
        engine.set_channel_mute(ChannelId::Chat, true);
        engine.set_personal_mix(ChannelId::Media, false);
        engine.set_stream_mix(ChannelId::Aux, false);
        engine.set_streamer_mode(true);

        assert!(engine.streamer_mode.load(Ordering::Relaxed));

        let r = engine.routing_state.read().unwrap();
        assert_eq!(r.get(&ChannelId::Game).unwrap().volume, 120);
        assert!(r.get(&ChannelId::Chat).unwrap().muted);
        assert!(!r.get(&ChannelId::Media).unwrap().personal_mix);
        assert!(!r.get(&ChannelId::Aux).unwrap().stream_mix);
    }

    #[test]
    fn test_dsp_engine_sample_meters_idle_decay_and_mute() {
        let engine = DspEngine::new();

        {
            let mic_worker = engine.workers.get(&ChannelId::Mic).unwrap();
            let mut m = mic_worker.meter.write().unwrap();
            m.peak_dbfs = -12.0;
            m.rms_dbfs = -16.0;
            m.gate_open = true;
        }

        let meters = engine.sample_meters();
        assert_eq!(meters.get(&ChannelId::Mic).unwrap().peak_dbfs, -12.0);

        engine.set_channel_mute(ChannelId::Mic, true);
        let meters_muted = engine.sample_meters();
        assert_eq!(meters_muted.get(&ChannelId::Mic).unwrap().peak_dbfs, -100.0);
        assert_eq!(meters_muted.get(&ChannelId::Mic).unwrap().rms_dbfs, -100.0);
        assert!(!meters_muted.get(&ChannelId::Mic).unwrap().gate_open);

        {
            let game_worker = engine.workers.get(&ChannelId::Game).unwrap();
            let mut m = game_worker.meter.write().unwrap();
            m.peak_dbfs = -10.0;
            m.rms_dbfs = -14.0;
            let mut t = game_worker.last_frame_instant.write().unwrap();
            *t = Instant::now() - Duration::from_millis(200);
        }

        let meters_decayed = engine.sample_meters();
        let game_meter = meters_decayed.get(&ChannelId::Game).unwrap();
        assert!(
            game_meter.peak_dbfs < -10.0,
            "Expected meter decay on idle, got {}",
            game_meter.peak_dbfs
        );
    }

    #[test]
    fn test_dsp_engine_master_acoustic_energy_sum() {
        let engine = DspEngine::new();

        {
            let game = engine.workers.get(&ChannelId::Game).unwrap();
            let mut m = game.meter.write().unwrap();
            m.peak_dbfs = -6.0;
            m.rms_dbfs = -9.0;
            *game.last_frame_instant.write().unwrap() = Instant::now();
        }

        let meters = engine.sample_meters();
        let master = meters.get(&ChannelId::Master).unwrap();
        assert!((master.peak_dbfs - (-6.0)).abs() < 0.1);

        {
            let chat = engine.workers.get(&ChannelId::Chat).unwrap();
            let mut m = chat.meter.write().unwrap();
            m.peak_dbfs = -6.0;
            m.rms_dbfs = -9.0;
            *chat.last_frame_instant.write().unwrap() = Instant::now();
        }

        let meters_combined = engine.sample_meters();
        let master_combined = meters_combined.get(&ChannelId::Master).unwrap();
        assert!(
            (master_combined.peak_dbfs - (-3.0)).abs() < 0.1,
            "Expected acoustic sum ~ -3.0 dBFS, got {}",
            master_combined.peak_dbfs
        );

        engine.set_personal_mix(ChannelId::Chat, false);
        let meters_filtered = engine.sample_meters();
        let master_filtered = meters_filtered.get(&ChannelId::Master).unwrap();
        assert!((master_filtered.peak_dbfs - (-6.0)).abs() < 0.1);
    }
}
