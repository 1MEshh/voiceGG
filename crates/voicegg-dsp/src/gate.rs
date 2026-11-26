//! RMS-envelope sidechain noise gate processor with attack, hold, release, and hysteresis.
//!
//! Uses a 3-sample sidechain median spike guard, 150 Hz 1-pole sidechain high-pass filter,
//! and a fast 10 ms RMS envelope detector so zero-crossings never chatter the gate and
//! single-sample keyboard/click spikes cannot falsely open it.

use voicegg_core::NoiseGateConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateState {
    Closed,
    Opening,
    Open,
    Holding,
    Releasing,
}

/// Sidechain RMS noise gate processor to eliminate background microphone noise and hum when silent.
#[derive(Debug, Clone)]
pub struct NoiseGate {
    sample_rate: f32,
    enabled: bool,
    threshold_linear: f32,
    close_threshold_linear: f32,
    attack_coeff: f32,
    release_coeff: f32,
    hold_samples: usize,
    hold_counter: usize,
    state: GateState,
    current_gain: f32,
    // Sidechain 3-sample median spike guard + 150 Hz 1-pole HPF + 10 ms RMS envelope
    sc_med_z1: f32,
    sc_med_z2: f32,
    sc_hpf_alpha: f32,
    sc_hpf_prev_x: f32,
    sc_hpf_prev_y: f32,
    rms_coeff: f32,
    rms_sq: f32,
}

#[inline(always)]
fn median3(a: f32, b: f32, c: f32) -> f32 {
    a.max(b).min(c).max(a.min(b))
}

impl NoiseGate {
    /// Creates a new noise gate processor with RMS sidechain detection.
    #[must_use]
    pub fn new(sample_rate: f32, config: &NoiseGateConfig) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        let rc = 1.0 / (2.0 * std::f32::consts::PI * 150.0);
        let dt = 1.0 / sr;
        let sc_hpf_alpha = rc / (rc + dt);
        let rms_coeff = (-1.0 / (0.010 * sr)).exp();

        let mut gate = Self {
            sample_rate: sr,
            enabled: config.enabled,
            threshold_linear: 0.0,
            close_threshold_linear: 0.0,
            attack_coeff: 0.0,
            release_coeff: 0.0,
            hold_samples: 0,
            hold_counter: 0,
            state: GateState::Closed,
            current_gain: 0.0,
            sc_med_z1: 0.0,
            sc_med_z2: 0.0,
            sc_hpf_alpha,
            sc_hpf_prev_x: 0.0,
            sc_hpf_prev_y: 0.0,
            rms_coeff,
            rms_sq: 0.0,
        };
        gate.update_config(config);
        gate
    }

    /// Updates noise gate parameters safely, guarding against non-finite or zero durations.
    pub fn update_config(&mut self, config: &NoiseGateConfig) {
        self.enabled = config.enabled;
        let threshold_db = if config.threshold_db.is_finite() {
            config.threshold_db.clamp(-80.0, 0.0)
        } else {
            -42.0
        };
        let hysteresis_db = if config.hysteresis_db.is_finite() {
            config.hysteresis_db.clamp(0.0, 24.0)
        } else {
            6.0
        };
        let attack_ms = if config.attack_ms.is_finite() {
            config.attack_ms.clamp(0.1, 200.0)
        } else {
            4.0
        };
        let release_ms = if config.release_ms.is_finite() {
            config.release_ms.clamp(5.0, 2000.0)
        } else {
            200.0
        };
        let hold_ms = if config.hold_ms.is_finite() {
            config.hold_ms.clamp(0.0, 2000.0)
        } else {
            160.0
        };

        self.threshold_linear = 10.0_f32.powf(threshold_db / 20.0);
        let close_db = (threshold_db - hysteresis_db).max(-100.0);
        self.close_threshold_linear = 10.0_f32.powf(close_db / 20.0);
        self.attack_coeff = (-1.0 / (attack_ms * 0.001 * self.sample_rate)).exp();
        self.release_coeff = (-1.0 / (release_ms * 0.001 * self.sample_rate)).exp();
        self.hold_samples = (hold_ms * 0.001 * self.sample_rate).round() as usize;
    }

    /// Resets gate state and sidechain detector history.
    pub fn reset(&mut self) {
        self.state = GateState::Closed;
        self.current_gain = 0.0;
        self.hold_counter = 0;
        self.sc_med_z1 = 0.0;
        self.sc_med_z2 = 0.0;
        self.sc_hpf_prev_x = 0.0;
        self.sc_hpf_prev_y = 0.0;
        self.rms_sq = 0.0;
    }

    /// Returns true when the gate is passing audio (`Open`, `Opening`, `Holding`, or disabled).
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.enabled
            || matches!(
                self.state,
                GateState::Open | GateState::Opening | GateState::Holding
            )
    }

    #[inline(always)]
    fn update_sidechain_and_gain(&mut self, detector_input: f32) -> f32 {
        // 1. 3-sample median filter on sidechain only: eliminates 1-sample full-scale spikes
        let sc_med = median3(self.sc_med_z2, self.sc_med_z1, detector_input);
        self.sc_med_z2 = self.sc_med_z1;
        self.sc_med_z1 = detector_input;

        // 2. 150 Hz 1-pole sidechain HPF: ignores AC hum, DC offset, and desk thumps
        let sc_hp = self.sc_hpf_alpha * (self.sc_hpf_prev_y + sc_med - self.sc_hpf_prev_x);
        self.sc_hpf_prev_x = sc_med;
        self.sc_hpf_prev_y = if sc_hp.abs() < 1e-25 { 0.0 } else { sc_hp };

        // 3. 10 ms fast RMS envelope detector (zero-crossing chatter immunity)
        self.rms_sq = self.rms_sq * self.rms_coeff + (sc_hp * sc_hp) * (1.0 - self.rms_coeff);
        if self.rms_sq < 1e-25 || !self.rms_sq.is_finite() {
            self.rms_sq = 0.0;
        }
        let env = self.rms_sq.sqrt();

        match self.state {
            GateState::Closed => {
                if env > self.threshold_linear {
                    self.state = GateState::Opening;
                }
            }
            GateState::Opening => {
                self.current_gain =
                    self.current_gain * self.attack_coeff + (1.0 - self.attack_coeff);
                if self.current_gain >= 0.99 {
                    self.current_gain = 1.0;
                    self.state = GateState::Open;
                }
            }
            GateState::Open => {
                if env < self.close_threshold_linear {
                    self.state = GateState::Holding;
                    self.hold_counter = 0;
                }
            }
            GateState::Holding => {
                if env > self.threshold_linear {
                    self.state = GateState::Open;
                } else {
                    self.hold_counter += 1;
                    if self.hold_counter >= self.hold_samples {
                        self.state = GateState::Releasing;
                    }
                }
            }
            GateState::Releasing => {
                if env > self.threshold_linear {
                    self.state = GateState::Opening;
                } else {
                    self.current_gain *= self.release_coeff;
                    if self.current_gain <= 0.001 {
                        self.current_gain = 0.0;
                        self.state = GateState::Closed;
                    }
                }
            }
        }

        self.current_gain
    }

    /// Processes a single audio sample through the sidechain RMS noise gate.
    #[inline(always)]
    pub fn process_sample(&mut self, input: f32) -> f32 {
        let x = if input.is_finite() { input } else { 0.0 };
        if !self.enabled {
            return x;
        }
        let gain = self.update_sidechain_and_gain(x);
        x * gain
    }

    /// Processes an in-place mono audio slice.
    #[inline]
    pub fn process_slice(&mut self, buffer: &mut [f32]) {
        if !self.enabled {
            for sample in buffer.iter_mut() {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
            return;
        }
        for sample in buffer.iter_mut() {
            *sample = self.process_sample(*sample);
        }
    }

    /// Processes stereo audio in-place using a stereo-linked mono-summed sidechain detector.
    #[inline]
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        if !self.enabled {
            for i in 0..n {
                if !left[i].is_finite() {
                    left[i] = 0.0;
                }
                if !right[i].is_finite() {
                    right[i] = 0.0;
                }
            }
            return;
        }
        for i in 0..n {
            let l = if left[i].is_finite() { left[i] } else { 0.0 };
            let r = if right[i].is_finite() { right[i] } else { 0.0 };
            // Use the louder signed channel for sidechain detection so panned voices open cleanly
            let sc_in = if l.abs() >= r.abs() { l } else { r };
            let gain = self.update_sidechain_and_gain(sc_in);
            left[i] = l * gain;
            right[i] = r * gain;
        }
    }

    /// Returns the current gain reduction in decibels (`0.0` = fully open, `100.0` = fully closed).
    #[must_use]
    pub fn last_gain_reduction_db(&self) -> f32 {
        if !self.enabled || self.current_gain >= 0.999 {
            0.0
        } else if self.current_gain <= 1e-5 {
            100.0
        } else {
            -20.0 * self.current_gain.log10()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn sine_wave(freq_hz: f32, rms_level: f32, len: usize) -> Vec<f32> {
        let amp = rms_level * std::f32::consts::SQRT_2;
        (0..len)
            .map(|i| amp * (2.0 * PI * freq_hz * i as f32 / 48_000.0).sin())
            .collect()
    }

    #[test]
    fn test_gate_mutes_low_level_noise() {
        let cfg = NoiseGateConfig {
            enabled: true,
            threshold_db: -30.0, // ~0.0316
            attack_ms: 1.0,
            release_ms: 5.0,
            ..Default::default()
        };

        let mut gate = NoiseGate::new(48000.0, &cfg);
        assert!(!gate.is_open());

        let mut buffer = sine_wave(1000.0, 0.005, 480);
        gate.process_slice(&mut buffer);

        for sample in buffer {
            assert_eq!(sample, 0.0);
        }
        assert!(!gate.is_open());
    }

    #[test]
    fn test_gate_hysteresis_behavior() {
        let cfg = NoiseGateConfig {
            enabled: true,
            threshold_db: -20.0, // 0.100 linear RMS
            hysteresis_db: 6.0,  // close threshold is -26.0 dBFS (~0.0501 RMS)
            attack_ms: 1.0,
            hold_ms: 10.0,
            release_ms: 10.0,
        };

        let mut gate = NoiseGate::new(48000.0, &cfg);

        // 1. Open the gate with a 1 kHz vocal tone at RMS 0.20 (-14 dBFS)
        let mut open_buf = sine_wave(1000.0, 0.20, 1440);
        gate.process_slice(&mut open_buf);
        assert!(gate.is_open(), "Gate should be open");
        assert!(gate.current_gain > 0.95, "Gate gain should be near unity");

        // 2. Drop signal into the hysteresis zone: RMS 0.075 (~-22.5 dBFS, between -20 and -26 dBFS)
        // Must remain Open without chattering across sine zero-crossings!
        let mut hysteresis_buf = sine_wave(1000.0, 0.075, 1440);
        gate.process_slice(&mut hysteresis_buf);
        assert_eq!(
            gate.state,
            GateState::Open,
            "Gate must remain open within hysteresis zone across zero crossings"
        );
        assert!(gate.is_open());
        assert!(gate.current_gain > 0.95);
    }

    #[test]
    fn test_gate_single_sample_full_scale_click_does_not_open() {
        let cfg = NoiseGateConfig {
            enabled: true,
            threshold_db: -42.0, // Sensitive studio threshold
            hysteresis_db: 6.0,
            attack_ms: 1.0,
            hold_ms: 160.0,
            release_ms: 200.0,
        };

        let mut gate = NoiseGate::new(48000.0, &cfg);
        assert!(!gate.is_open());

        let mut buffer = vec![0.0_f32; 480];
        buffer[50] = 1.0; // Single-sample full-scale click spike!
        buffer[200] = -1.0; // Another single-sample full-scale click spike!
        gate.process_slice(&mut buffer);

        assert!(
            !gate.is_open(),
            "1-sample full-scale click spike must NOT open the RMS sidechain gate"
        );
        assert_eq!(gate.state, GateState::Closed);
        for &s in &buffer {
            assert_eq!(s, 0.0);
        }
    }

    #[test]
    fn test_gate_nan_and_zero_duration_guards() {
        let cfg = NoiseGateConfig {
            enabled: true,
            threshold_db: f32::NAN,
            attack_ms: 0.0,
            hold_ms: f32::INFINITY,
            release_ms: 0.0,
            hysteresis_db: -5.0,
        };
        let mut gate = NoiseGate::new(0.0, &cfg);
        let mut buffer = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.25];
        gate.process_slice(&mut buffer);
        for &s in &buffer {
            assert!(s.is_finite());
        }
    }
}
