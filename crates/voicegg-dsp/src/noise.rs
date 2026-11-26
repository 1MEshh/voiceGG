//! Studio AI Noise Suppressor powered by DeepFilterNet3 (`dfn3_rs`).
//!
//! Implements a 3-stage allocation-free real-time vocal isolation pipeline at 48 kHz mono:
//! - **Stage 1**: Pre-inference 80 Hz 2nd-order Butterworth high-pass filter to eliminate sub-bass
//!   AC hum, desk thumps, and vocal plosives before neural feature extraction.
//! - **Stage 2**: DeepFilterNet3 full-band ERB + complex deep-filtering neural inference
//!   (`480`-sample / 10 ms frames) with smooth attenuation limit ramping (`0..=100%`).
//! - **Stage 3**: LSNR-guided neural speech-only smooth gate (active in the `70..=100%`
//!   Voice-Only Isolation Zone) with 2-frame (20 ms) transient impact rejection, 180 ms smooth
//!   hangover, and clickless 3 ms attack / 120 ms soft exponential release.

use crate::biquad::{BiquadFilter, BiquadParams};
use dfn3_rs::Denoiser;
use std::collections::VecDeque;
use std::time::Duration;
use voicegg_core::{FilterType, NoiseCancellerConfig};

/// Number of samples required per DeepFilterNet3 frame (10 ms @ 48 kHz).
pub const FRAME_SIZE: usize = dfn3_rs::FRAME_SIZE;

const SAMPLE_RATE: f32 = 48_000.0;
const HPF_FREQ_HZ: f32 = 80.0;
const HPF_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
const HANGOVER_FRAMES: u32 = 18; // 180 ms @ 10 ms/frame

// Per-sample smoothing coefficients at 48 kHz:
// 1.0 - exp(-1.0 / (tau_sec * 48000.0))
const ATTACK_COEFF: f32 = 0.006_920_42; // 3 ms attack
const RELEASE_COEFF: f32 = 0.000_173_596; // 120 ms soft exponential release
const SMOOTH_RAMP_DURATION: Duration = Duration::from_millis(20);

/// Studio 3-stage AI Noise Suppressor with DeepFilterNet3 neural filtering and LSNR voice gating.
pub struct NoiseSuppressor {
    denoiser: Denoiser,
    hpf: BiquadFilter,
    hpf_was_active: bool,
    enabled: bool,
    amount: f32, // 0.0 ..= 100.0
    vad_threshold: f32,
    background_suppression: bool,
    impact_suppression: bool,
    ambient_reduction: bool,
    last_lsnr_db: f32,
    gate_envelope: f32,
    speech_confirm_frames: u32,
    hangover_frames: u32,
    gate_is_open: bool,
    has_processed_frame: bool,
    in_fifo: VecDeque<f32>,
    out_fifo: VecDeque<f32>,
    frame_buf: [f32; FRAME_SIZE],
}

impl Default for NoiseSuppressor {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseSuppressor {
    /// Creates a new DeepFilterNet3 noise suppressor initialized in bypass mode.
    #[must_use]
    pub fn new() -> Self {
        let hpf = BiquadFilter::new(BiquadParams::compute(
            FilterType::HighPass,
            SAMPLE_RATE,
            HPF_FREQ_HZ,
            0.0,
            HPF_Q,
        ));
        let mut suppressor = Self {
            denoiser: Denoiser::new(),
            hpf,
            hpf_was_active: false,
            enabled: false,
            amount: 0.0,
            vad_threshold: 0.5,
            background_suppression: true,
            impact_suppression: true,
            ambient_reduction: true,
            last_lsnr_db: 0.0,
            gate_envelope: 1.0,
            speech_confirm_frames: 0,
            hangover_frames: 0,
            gate_is_open: true,
            has_processed_frame: false,
            in_fifo: VecDeque::with_capacity(FRAME_SIZE * 6),
            out_fifo: VecDeque::with_capacity(FRAME_SIZE * 6),
            frame_buf: [0.0; FRAME_SIZE],
        };
        suppressor.apply_denoiser_settings(false);
        suppressor
    }

    /// Resets internal model state, filter registers, and staging FIFOs without heap allocation.
    pub fn reset(&mut self) {
        self.denoiser.reset();
        self.hpf.reset();
        self.hpf_was_active = false;
        self.in_fifo.clear();
        self.out_fifo.clear();
        self.frame_buf.fill(0.0);
        self.last_lsnr_db = 0.0;
        self.speech_confirm_frames = 0;
        self.hangover_frames = 0;
        self.has_processed_frame = false;
        if self.amount > 70.0 {
            self.gate_is_open = false;
            self.gate_envelope = 0.001;
        } else {
            self.gate_is_open = true;
            self.gate_envelope = 1.0;
        }
        self.apply_denoiser_settings(false);
    }

    /// Enables or disables the AI noise suppressor.
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.reset();
            } else {
                self.apply_denoiser_settings(false);
            }
        }
    }

    /// Returns whether the AI noise suppressor is currently enabled.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Sets the noise reduction amount as a percentage (`0..=100`).
    ///
    /// Does not mutate `enabled` status so the toggle and slider remain decoupled.
    pub fn set_reduction_percent(&mut self, percent: u8) {
        self.set_amount_f32(f32::from(percent.min(100)));
    }

    /// Sets the Voice Activity Detection / speech gate sensitivity threshold (`0.05..=0.95`).
    pub fn set_vad_threshold(&mut self, threshold: f32) {
        self.vad_threshold = if threshold.is_finite() {
            threshold.clamp(0.05, 0.95)
        } else {
            0.5
        };
    }

    /// Configures individual AI noise suppression sub-modes.
    pub fn set_sub_modes(&mut self, background: bool, impact: bool, ambient: bool) {
        self.background_suppression = background;
        self.impact_suppression = impact;
        self.ambient_reduction = ambient;
        self.apply_denoiser_settings(self.has_processed_frame);
    }

    /// Applies a full [`NoiseCancellerConfig`] in a single atomic update.
    pub fn update_config(&mut self, config: &NoiseCancellerConfig) {
        self.background_suppression = config.background_suppression;
        self.impact_suppression = config.impact_suppression;
        self.ambient_reduction = config.ambient_reduction;
        self.set_vad_threshold(config.vad_threshold);
        let amt = if config.amount.is_finite() {
            config.amount.clamp(0.0, 100.0)
        } else {
            0.0
        };
        self.set_amount_f32(amt);
        self.set_enabled(config.enabled);
    }

    /// Returns the current Voice Activity Detection threshold.
    #[must_use]
    pub fn vad_threshold(&self) -> f32 {
        self.vad_threshold
    }

    /// Returns the current smoothed Stage-3 speech gate envelope (`0.0..=1.0`).
    #[must_use]
    pub fn gain_envelope(&self) -> f32 {
        self.gate_envelope
    }

    /// Returns the latest DeepFilterNet3 estimated Local Signal-to-Noise Ratio in dB.
    #[must_use]
    pub fn last_lsnr_db(&self) -> f32 {
        self.last_lsnr_db
    }

    /// Returns a normalized speech activity probability (`0.0..=1.0`) derived from `last_lsnr_db`.
    #[must_use]
    pub fn vad_probability(&self) -> f32 {
        if !self.enabled || self.amount <= 0.5 {
            0.0
        } else {
            1.0 / (1.0 + (-0.3 * self.last_lsnr_db).exp())
        }
    }

    fn set_amount_f32(&mut self, amount: f32) {
        let clamped = if amount.is_finite() {
            amount.clamp(0.0, 100.0)
        } else {
            0.0
        };
        self.amount = clamped;
        if !self.has_processed_frame {
            if self.amount > 70.0 {
                self.gate_is_open = false;
                self.gate_envelope = 0.001;
            } else {
                self.gate_is_open = true;
                self.gate_envelope = 1.0;
            }
        }
        self.apply_denoiser_settings(self.has_processed_frame);
    }

    fn apply_denoiser_settings(&mut self, smooth: bool) {
        if !self.enabled || self.amount <= 0.5 {
            if smooth {
                self.denoiser
                    .set_attenuation_limit_smooth(0.0, SMOOTH_RAMP_DURATION);
            } else {
                self.denoiser.set_attenuation_limit(0.0);
            }
            self.denoiser.set_thresholds(-10.0, 30.0, 20.0);
            return;
        }

        let (atten_db, min_lsnr) = if self.amount <= 65.0 {
            let t = ((self.amount - 1.0) / 64.0).clamp(0.0, 1.0);
            let mut atten = 8.0 + t * (45.0 - 8.0);
            if !self.background_suppression {
                atten = atten.min(18.0);
            }
            (atten, -10.0)
        } else if self.amount <= 70.0 {
            let atten = if self.background_suppression {
                100.0
            } else {
                24.0
            };
            (atten, -10.0)
        } else {
            let atten = if self.background_suppression {
                100.0
            } else {
                28.0
            };
            let zone_t = ((self.amount - 70.0) / 30.0).clamp(0.0, 1.0);
            let mut min_lsnr = -10.0 + zone_t * 8.0; // -10.0 dB at 70% -> -2.0 dB at 100%
            if self.ambient_reduction {
                min_lsnr += 1.5;
            }
            (atten, min_lsnr)
        };

        if smooth {
            self.denoiser
                .set_attenuation_limit_smooth(atten_db, SMOOTH_RAMP_DURATION);
        } else {
            self.denoiser.set_attenuation_limit(atten_db);
        }
        self.denoiser.set_thresholds(min_lsnr, 30.0, 20.0);
    }

    fn process_single_frame(&mut self) {
        // Stage 1: Pre-Inference 80 Hz 2nd-order Butterworth HPF
        let hpf_active = self.background_suppression || self.amount >= 40.0;
        if hpf_active {
            if !self.hpf_was_active {
                self.hpf.reset();
            }
            self.hpf.process_slice(&mut self.frame_buf);
        } else if self.hpf_was_active {
            self.hpf.reset();
        }
        self.hpf_was_active = hpf_active;

        // Stage 2: DeepFilterNet3 Neural Suppression (allocation-free)
        let lsnr = self.denoiser.process_frame(&mut self.frame_buf);
        self.has_processed_frame = true;
        self.last_lsnr_db = if lsnr.is_finite() {
            lsnr.clamp(-30.0, 40.0)
        } else {
            -15.0
        };

        // Stage 3: LSNR-Guided Neural Speech-Only Smooth Gate (70% .. 100% Voice-Only Zone)
        if self.amount > 70.0 {
            let mut sum_sq = 0.0_f32;
            for &s in &self.frame_buf {
                let v = if s.is_finite() { s } else { 0.0 };
                sum_sq += v * v;
            }
            let rms = (sum_sq / FRAME_SIZE as f32).sqrt();
            let rms_db = if rms <= 1e-6 {
                -120.0
            } else {
                20.0 * rms.log10()
            };

            let zone_t = ((self.amount - 70.0) / 30.0).clamp(0.0, 1.0);
            let speech_lsnr_thresh = -5.0 + zone_t * 9.5 + (self.vad_threshold - 0.5) * 6.0;
            let is_speech_frame = self.last_lsnr_db >= speech_lsnr_thresh && rms_db > -55.0;
            let required_confirm: u32 = if self.impact_suppression { 2 } else { 1 };

            if is_speech_frame {
                self.speech_confirm_frames = self.speech_confirm_frames.saturating_add(1);
                if self.gate_is_open || self.speech_confirm_frames >= required_confirm {
                    self.gate_is_open = true;
                    self.hangover_frames = HANGOVER_FRAMES;
                }
            } else {
                self.speech_confirm_frames = 0;
                if self.hangover_frames > 0 {
                    self.hangover_frames -= 1;
                } else {
                    self.gate_is_open = false;
                }
            }

            let floor_db = -55.0 - zone_t * 20.0; // -55 dB at 70% -> -75 dB at 100%
            let floor_lin = 10.0_f32.powf(floor_db / 20.0);
            let target_gain = if self.gate_is_open { 1.0 } else { floor_lin };

            for sample in &mut self.frame_buf {
                let v = if sample.is_finite() { *sample } else { 0.0 };
                let coeff = if target_gain > self.gate_envelope {
                    ATTACK_COEFF
                } else {
                    RELEASE_COEFF
                };
                self.gate_envelope += coeff * (target_gain - self.gate_envelope);
                *sample = (v * self.gate_envelope).clamp(-1.0, 1.0);
            }
        } else {
            self.gate_is_open = true;
            self.speech_confirm_frames = 0;
            self.hangover_frames = 0;
            for sample in &mut self.frame_buf {
                let v = if sample.is_finite() { *sample } else { 0.0 };
                if self.gate_envelope < 0.9999 {
                    self.gate_envelope += ATTACK_COEFF * (1.0 - self.gate_envelope);
                } else {
                    self.gate_envelope = 1.0;
                }
                *sample = (v * self.gate_envelope).clamp(-1.0, 1.0);
            }
        }
    }

    /// Processes a mono 48 kHz audio buffer of arbitrary size in-place with zero heap allocations.
    pub fn process(&mut self, samples: &mut [f32]) {
        if samples.is_empty() {
            return;
        }

        if !self.enabled || self.amount <= 0.5 {
            // Bypass cleanly while still preventing NaN/Inf propagation
            for sample in samples.iter_mut() {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
            return;
        }

        // Fast zero-copy path for exact 480-sample frames when FIFOs are empty (common PipeWire case)
        if samples.len() == FRAME_SIZE && self.in_fifo.is_empty() && self.out_fifo.is_empty() {
            for (dst, &src) in self.frame_buf.iter_mut().zip(samples.iter()) {
                *dst = if src.is_finite() {
                    src.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
            }
            self.process_single_frame();
            samples.copy_from_slice(&self.frame_buf);
            return;
        }

        // Process in bounded chunks so internal pre-allocated FIFOs never reallocate
        for chunk in samples.chunks_mut(FRAME_SIZE * 2) {
            let n = chunk.len();

            for &s in chunk.iter() {
                let clean = if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                self.in_fifo.push_back(clean);
            }

            while self.in_fifo.len() >= FRAME_SIZE {
                for dst in &mut self.frame_buf {
                    *dst = self.in_fifo.pop_front().unwrap_or(0.0);
                }
                self.process_single_frame();
                for &s in &self.frame_buf {
                    self.out_fifo.push_back(s);
                }
            }

            // For non-480-aligned buffer sizes, prime output FIFO once with exactly FRAME_SIZE
            // leading silence samples so in_fifo.len() + out_fifo.len() == FRAME_SIZE invariant
            // holds forever with zero phase drift or gaps.
            if self.out_fifo.len() < n {
                for _ in 0..FRAME_SIZE {
                    self.out_fifo.push_front(0.0);
                }
            }

            for dst in chunk.iter_mut() {
                *dst = self.out_fifo.pop_front().unwrap_or(0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn rms_db(samples: &[f32]) -> f32 {
        let mean_sq = samples.iter().map(|&s| s * s).sum::<f32>() / samples.len().max(1) as f32;
        let rms = mean_sq.sqrt();
        if rms <= 1e-8 {
            -160.0
        } else {
            20.0 * rms.log10()
        }
    }

    #[test]
    fn test_bypass_when_disabled_or_zero_amount() {
        let mut suppressor = NoiseSuppressor::new();
        suppressor.set_enabled(false);

        let mut samples = vec![0.5; 256];
        suppressor.process(&mut samples);
        for &s in &samples {
            assert_eq!(s, 0.5);
        }

        suppressor.set_enabled(true);
        suppressor.set_reduction_percent(0);
        let mut samples2 = vec![0.25; 480];
        suppressor.process(&mut samples2);
        for &s in &samples2 {
            assert_eq!(s, 0.25);
        }
    }

    #[test]
    fn test_silence_input_remains_silent() {
        let mut suppressor = NoiseSuppressor::new();
        suppressor.set_enabled(true);
        suppressor.set_reduction_percent(100);

        for _ in 0..20 {
            let mut samples = vec![0.0; 256];
            suppressor.process(&mut samples);
            for &s in &samples {
                assert!(s.abs() < 1e-5, "Expected silence, got {s}");
            }
        }
    }

    #[test]
    fn test_nan_and_inf_guard() {
        let mut suppressor = NoiseSuppressor::new();
        suppressor.set_enabled(true);
        suppressor.set_reduction_percent(80);

        let mut frame = vec![0.0_f32; FRAME_SIZE];
        frame[0] = f32::NAN;
        frame[10] = f32::INFINITY;
        frame[20] = f32::NEG_INFINITY;
        suppressor.process(&mut frame);

        for &s in &frame {
            assert!(s.is_finite(), "Non-finite output sample detected: {s}");
        }
        assert!(suppressor.last_lsnr_db().is_finite());
    }

    #[test]
    fn test_arbitrary_chunk_sizes_no_panic_or_drift() {
        let mut suppressor = NoiseSuppressor::new();
        suppressor.set_enabled(true);
        suppressor.set_reduction_percent(60);

        let chunk_sizes = [256, 128, 512, 333, 256, 1024, 64, 256, 480, 256];
        let mut phase = 0.0_f32;
        for &len in &chunk_sizes {
            let mut buf = vec![0.0_f32; len];
            for s in &mut buf {
                *s = 0.2 * (2.0 * PI * 440.0 * phase / SAMPLE_RATE).sin();
                phase += 1.0;
            }
            suppressor.process(&mut buf);
            for &s in &buf {
                assert!(s.is_finite());
            }
            // Invariant check: once sub-frame primed, total buffered samples remain bounded at FRAME_SIZE
            let total_buffered = suppressor.in_fifo.len() + suppressor.out_fifo.len();
            assert_eq!(
                total_buffered, FRAME_SIZE,
                "FIFO sample conservation violated: in={} out={}",
                suppressor.in_fifo.len(),
                suppressor.out_fifo.len()
            );
        }
    }

    #[test]
    fn test_vad_threshold_and_decoupled_enabled() {
        let mut suppressor = NoiseSuppressor::new();
        assert!(!suppressor.is_enabled());
        suppressor.set_reduction_percent(75);
        assert!(
            !suppressor.is_enabled(),
            "set_reduction_percent must not mutate enabled"
        );
        suppressor.set_enabled(true);
        assert!(suppressor.is_enabled());
        suppressor.set_reduction_percent(0);
        assert!(suppressor.is_enabled());

        suppressor.set_vad_threshold(0.01);
        assert!((suppressor.vad_threshold() - 0.05).abs() < 1e-4);
        suppressor.set_vad_threshold(0.99);
        assert!((suppressor.vad_threshold() - 0.95).abs() < 1e-4);
        suppressor.set_vad_threshold(f32::NAN);
        assert!((suppressor.vad_threshold() - 0.5).abs() < 1e-4);
    }

    #[test]
    fn test_dfn3_suppresses_ac_hum_fan_and_keyboard_clicks_while_passing_speech() {
        let mut suppressor = NoiseSuppressor::new();
        suppressor.update_config(&NoiseCancellerConfig {
            enabled: true,
            amount: 85.0,
            vad_threshold: 0.5,
            background_suppression: true,
            impact_suppression: true,
            ambient_reduction: true,
        });

        // Deterministic PRNG (xorshift32) for broadband fan noise
        let mut rng: u32 = 0x1234_5678;
        let mut next_white = || -> f32 {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
        };

        // Phase 1: 1.5 seconds (150 frames) of AC motor hum (60 Hz + 120 Hz) + broadband fan noise
        //          + sharp 8 ms mechanical keyboard impulse clicks every 25 frames!
        let mut noise_in_tail = Vec::new();
        let mut noise_out_tail = Vec::new();
        let mut t: usize = 0;

        for frame_idx in 0..150 {
            let mut frame = [0.0_f32; FRAME_SIZE];
            for (i, s) in frame.iter_mut().enumerate() {
                let sec = (t + i) as f32 / SAMPLE_RATE;
                let ac_hum = 0.08 * (2.0 * PI * 60.0 * sec).sin()
                    + 0.05 * (2.0 * PI * 120.0 * sec).sin();
                let fan = 0.045 * next_white();
                // Sharp 8ms mechanical keyboard click burst every 250ms
                let click = if frame_idx % 25 == 10 && i < 380 {
                    let decay = (-(i as f32) / 90.0).exp();
                    0.35 * decay * next_white()
                } else {
                    0.0
                };
                *s = (ac_hum + fan + click).clamp(-1.0, 1.0);
            }
            t += FRAME_SIZE;

            let raw_copy = frame;
            suppressor.process(&mut frame);

            // Measure steady-state suppression after DFN3 adaptation (frames 50..150)
            if frame_idx >= 50 {
                noise_in_tail.extend_from_slice(&raw_copy);
                noise_out_tail.extend_from_slice(&frame);
            }
        }

        let noise_in_db = rms_db(&noise_in_tail);
        let noise_out_db = rms_db(&noise_out_tail);
        let suppression_db = noise_in_db - noise_out_db;
        println!(
            "DFN3 noise suppression @ 85%: in={noise_in_db:.1} dBFS, out={noise_out_db:.1} dBFS, suppression={suppression_db:.1} dB"
        );
        assert!(
            suppression_db > 25.0,
            "Expected >25 dB suppression of AC hum + fan + keyboard clicks, got {suppression_db:.1} dB (in={noise_in_db:.1} dBFS, out={noise_out_db:.1} dBFS)"
        );

        // Phase 2: 1.0 second (100 frames) of sustained speech-like formant harmonic complex
        //          (180 Hz fundamental + 360 + 720 + 1440 Hz harmonics with 4 Hz syllabic modulation)
        let mut speech_in_tail = Vec::new();
        let mut speech_out_tail = Vec::new();
        for frame_idx in 0..100 {
            let mut frame = [0.0_f32; FRAME_SIZE];
            for (i, s) in frame.iter_mut().enumerate() {
                let sec = (t + i) as f32 / SAMPLE_RATE;
                // Natural pitch contour + syllabic envelope (speech-like modulation)
                let f0 = 180.0 + 15.0 * (2.0 * PI * 2.5 * sec).sin();
                let env = 0.65 + 0.35 * (2.0 * PI * 4.0 * sec).sin();
                let harmonic = 0.22 * (2.0 * PI * f0 * sec).sin()
                    + 0.16 * (2.0 * PI * 2.0 * f0 * sec).sin()
                    + 0.12 * (2.0 * PI * 4.0 * f0 * sec).sin()
                    + 0.08 * (2.0 * PI * 8.0 * f0 * sec).sin();
                *s = (env * harmonic).clamp(-1.0, 1.0);
            }
            t += FRAME_SIZE;

            let raw_copy = frame;
            suppressor.process(&mut frame);

            if frame_idx >= 25 {
                speech_in_tail.extend_from_slice(&raw_copy);
                speech_out_tail.extend_from_slice(&frame);
            }
        }

        let speech_in_db = rms_db(&speech_in_tail);
        let speech_out_db = rms_db(&speech_out_tail);
        assert!(
            speech_out_db > speech_in_db - 12.0 && speech_out_db > -28.0,
            "Speech-like harmonic complex must pass cleanly! in={speech_in_db:.1} dBFS, out={speech_out_db:.1} dBFS, lsnr={:.1} dB",
            suppressor.last_lsnr_db()
        );
    }

    #[test]
    fn test_dfn3_frame_benchmark_timing() {
        let mut suppressor = NoiseSuppressor::new();
        suppressor.set_enabled(true);
        suppressor.set_reduction_percent(85);

        // Build 20 distinct frames of modulated speech-like signal + light room noise
        // so DeepFilterNet3 runs full encoder + ERB decoder + DF complex decoder on every frame
        let mut frames = Vec::with_capacity(20);
        let mut rng: u32 = 0xCAFE_BABE;
        let mut next_white = || -> f32 {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
        };
        for f_idx in 0..20 {
            let mut frame = [0.0_f32; FRAME_SIZE];
            for (i, s) in frame.iter_mut().enumerate() {
                let sec = (f_idx * FRAME_SIZE + i) as f32 / SAMPLE_RATE;
                let f0 = 180.0 + 18.0 * (2.0 * PI * 3.0 * sec).sin();
                let env = 0.65 + 0.35 * (2.0 * PI * 4.0 * sec).sin();
                let voice = env
                    * (0.20 * (2.0 * PI * f0 * sec).sin()
                        + 0.14 * (2.0 * PI * 2.0 * f0 * sec).sin()
                        + 0.10 * (2.0 * PI * 4.0 * f0 * sec).sin()
                        + 0.06 * (2.0 * PI * 8.0 * f0 * sec).sin());
                *s = (voice + 0.015 * next_white()).clamp(-1.0, 1.0);
            }
            frames.push(frame);
        }

        // Warmup 20 frames
        for frame in &frames {
            let mut f = *frame;
            suppressor.process(&mut f);
        }

        let iters = 100;
        let start = std::time::Instant::now();
        for i in 0..iters {
            let mut f = frames[i % frames.len()];
            suppressor.process(&mut f);
        }
        let elapsed = start.elapsed();
        let avg_ms = elapsed.as_secs_f64() * 1000.0 / (iters as f64);
        println!(
            "DFN3 full-inference avg process() per 10ms frame: {avg_ms:.3} ms (lsnr={:.2} dB)",
            suppressor.last_lsnr_db()
        );
        assert!(avg_ms.is_finite());
        assert!(
            suppressor.last_lsnr_db() > -4.0,
            "Benchmark must exercise full ERB+DF inference, got lsnr={}",
            suppressor.last_lsnr_db()
        );
    }
}
