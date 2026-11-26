//! Optimized broadcast dynamic range compressor with soft knee and stereo linking.

use voicegg_core::CompressorConfig;

/// Dynamic range compressor with feedforward peak detector, below-knee fast path, and makeup gain.
#[derive(Debug, Clone)]
pub struct Compressor {
    sample_rate: f32,
    enabled: bool,
    threshold_db: f32,
    ratio: f32,
    inv_ratio_complement: f32, // 1.0 - 1.0 / ratio
    attack_coeff: f32,
    release_coeff: f32,
    makeup_linear: f32,
    knee_db: f32,
    half_knee_db: f32,
    knee_start_linear: f32,
    envelope: f32,
    last_gain_reduction_db: f32,
}

impl Compressor {
    /// Creates a new compressor with the given sample rate and configuration.
    #[must_use]
    pub fn new(sample_rate: f32, config: &CompressorConfig) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        let mut comp = Self {
            sample_rate: sr,
            enabled: config.enabled,
            threshold_db: -18.0,
            ratio: 3.0,
            inv_ratio_complement: 1.0 - 1.0 / 3.0,
            attack_coeff: 0.0,
            release_coeff: 0.0,
            makeup_linear: 1.0,
            knee_db: 3.0,
            half_knee_db: 1.5,
            knee_start_linear: 0.1,
            envelope: 0.0,
            last_gain_reduction_db: 0.0,
        };
        comp.update_config(config);
        comp
    }

    /// Updates dynamic compressor parameters safely, guarding against invalid or non-finite values.
    pub fn update_config(&mut self, config: &CompressorConfig) {
        self.enabled = config.enabled;
        self.threshold_db = if config.threshold_db.is_finite() {
            config.threshold_db.clamp(-60.0, 0.0)
        } else {
            -18.0
        };
        self.ratio = if config.ratio.is_finite() {
            config.ratio.clamp(1.0, 20.0)
        } else {
            1.0
        };
        self.inv_ratio_complement = 1.0 - 1.0 / self.ratio;

        let attack_ms = if config.attack_ms.is_finite() {
            config.attack_ms.clamp(0.1, 250.0)
        } else {
            10.0
        };
        let release_ms = if config.release_ms.is_finite() {
            config.release_ms.clamp(5.0, 2000.0)
        } else {
            140.0
        };
        let makeup_db = if config.makeup_gain_db.is_finite() {
            config.makeup_gain_db.clamp(-12.0, 24.0)
        } else {
            0.0
        };
        self.knee_db = if config.knee_db.is_finite() {
            config.knee_db.clamp(0.0, 24.0)
        } else {
            3.0
        };
        self.half_knee_db = self.knee_db * 0.5;
        let knee_start_db = self.threshold_db - self.half_knee_db;
        self.knee_start_linear = 10.0_f32.powf(knee_start_db / 20.0);

        self.attack_coeff = (-1.0 / (attack_ms * 0.001 * self.sample_rate)).exp();
        self.release_coeff = (-1.0 / (release_ms * 0.001 * self.sample_rate)).exp();
        self.makeup_linear = 10.0_f32.powf(makeup_db / 20.0);
    }

    /// Resets the envelope detector and gain reduction meter.
    pub fn reset(&mut self) {
        self.envelope = 0.0;
        self.last_gain_reduction_db = 0.0;
    }

    /// Returns the current active gain reduction in decibels (positive value, `0.0` = no reduction).
    #[must_use]
    pub fn current_gain_reduction_db(&self) -> f32 {
        if !self.enabled {
            0.0
        } else {
            self.last_gain_reduction_db
        }
    }

    /// Returns the most recent gain reduction in decibels (alias for [`Self::current_gain_reduction_db`]).
    #[must_use]
    pub fn last_gain_reduction_db(&self) -> f32 {
        self.current_gain_reduction_db()
    }

    #[inline(always)]
    fn compute_gain_linear(&mut self, abs_in: f32) -> f32 {
        let coeff = if abs_in > self.envelope {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.envelope = self.envelope * coeff + abs_in * (1.0 - coeff);
        if self.envelope < 1e-25 || !self.envelope.is_finite() {
            self.envelope = 0.0;
        }

        // Fast path: when peak envelope is below the start of the compression knee,
        // skip both log10() and powf() completely.
        if self.envelope <= self.knee_start_linear || self.ratio <= 1.0001 {
            self.last_gain_reduction_db = 0.0;
            return self.makeup_linear;
        }

        let env_db = 20.0 * self.envelope.log10();
        let gain_db = if self.knee_db <= 0.01 {
            if env_db > self.threshold_db {
                (self.threshold_db - env_db) * self.inv_ratio_complement
            } else {
                0.0
            }
        } else if env_db >= self.threshold_db + self.half_knee_db {
            (self.threshold_db - env_db) * self.inv_ratio_complement
        } else {
            let dx = env_db - self.threshold_db + self.half_knee_db;
            (-self.inv_ratio_complement * dx * dx) / (2.0 * self.knee_db)
        };

        self.last_gain_reduction_db = (-gain_db).max(0.0);
        10.0_f32.powf(gain_db / 20.0) * self.makeup_linear
    }

    /// Processes a single audio sample.
    #[inline(always)]
    pub fn process_sample(&mut self, input: f32) -> f32 {
        let x = if input.is_finite() { input } else { 0.0 };
        if !self.enabled {
            self.last_gain_reduction_db = 0.0;
            return x;
        }
        let gain_linear = self.compute_gain_linear(x.abs());
        x * gain_linear
    }

    /// Processes a slice of audio in-place.
    #[inline]
    pub fn process_slice(&mut self, buffer: &mut [f32]) {
        if !self.enabled {
            self.last_gain_reduction_db = 0.0;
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

    /// Processes stereo audio in-place using a linked envelope detector.
    ///
    /// Computes `max(|L[i]|, |R[i]|)` per sample and applies identical gain reduction
    /// to both channels, preserving stereo soundstage and eliminating sequential-buffer modulation.
    #[inline]
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        if !self.enabled {
            self.last_gain_reduction_db = 0.0;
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
            let gain_linear = self.compute_gain_linear(l.abs().max(r.abs()));
            left[i] = l * gain_linear;
            right[i] = r * gain_linear;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compressor_reduces_gain() {
        let cfg = CompressorConfig {
            enabled: true,
            threshold_db: -10.0,
            ratio: 4.0,
            attack_ms: 0.5,
            ..Default::default()
        };

        let mut comp = Compressor::new(48000.0, &cfg);

        // Feed full scale 1.0 (0 dBFS) signal
        let mut buffer = vec![1.0_f32; 1000];
        comp.process_slice(&mut buffer);

        let final_sample = buffer.last().copied().unwrap();
        // Gain reduction = (10) * (1 - 1/4) = 7.5 dB -> output around -7.5 dBFS (~0.42)
        assert!(final_sample < 0.6);
        assert!(final_sample > 0.3);
        assert!((comp.current_gain_reduction_db() - 7.5).abs() < 0.5);
    }

    #[test]
    fn test_compressor_soft_knee_smoothness() {
        let hard_cfg = CompressorConfig {
            enabled: true,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 0.1,
            knee_db: 0.0,
            ..Default::default()
        };
        let soft_cfg = CompressorConfig {
            enabled: true,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 0.1,
            knee_db: 6.0, // knee spans -23 dBFS to -17 dBFS
            ..Default::default()
        };

        let mut hard_comp = Compressor::new(48000.0, &hard_cfg);
        let mut soft_comp = Compressor::new(48000.0, &soft_cfg);

        // Test at -21 dBFS (0.0891) - inside soft knee transition, below hard threshold
        let test_val = 0.0891_f32;
        let mut hard_buf = vec![test_val; 500];
        let mut soft_buf = vec![test_val; 500];

        hard_comp.process_slice(&mut hard_buf);
        soft_comp.process_slice(&mut soft_buf);

        let hard_out = hard_buf.last().copied().unwrap();
        let soft_out = soft_buf.last().copied().unwrap();

        // Hard knee must be untouched via below-knee fast path
        assert!((hard_out - test_val).abs() < 1e-4);
        assert_eq!(hard_comp.current_gain_reduction_db(), 0.0);
        // Soft knee must introduce subtle gentle attenuation smoothly
        assert!(soft_out < hard_out);
        assert!(soft_out > 0.08);
        assert!(soft_comp.current_gain_reduction_db() > 0.0);
    }

    #[test]
    fn test_compressor_stereo_linking() {
        let cfg = CompressorConfig {
            enabled: true,
            threshold_db: -12.0,
            ratio: 4.0,
            attack_ms: 0.1,
            ..Default::default()
        };

        let mut comp = Compressor::new(48000.0, &cfg);

        // L is loud (1.0 = 0 dBFS), R is quiet (0.1 = -20 dBFS)
        let mut left = vec![1.0_f32; 500];
        let mut right = vec![0.1_f32; 500];

        comp.process_stereo(&mut left, &mut right);

        let final_l = left.last().copied().unwrap();
        let final_r = right.last().copied().unwrap();

        let ratio_l = final_l / 1.0;
        let ratio_r = final_r / 0.1;
        assert!(
            (ratio_l - ratio_r).abs() < 1e-4,
            "Stereo-linked compressor must apply identical gain reduction: L ratio {ratio_l}, R ratio {ratio_r}"
        );
        assert!(comp.current_gain_reduction_db() > 5.0);
    }

    #[test]
    fn test_compressor_nan_and_param_guards() {
        let cfg = CompressorConfig {
            enabled: true,
            threshold_db: f32::NAN,
            ratio: 0.2,
            attack_ms: 0.0,
            release_ms: 0.0,
            makeup_gain_db: f32::INFINITY,
            knee_db: -4.0,
        };
        let mut comp = Compressor::new(-1.0, &cfg);
        let mut buffer = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.5];
        comp.process_slice(&mut buffer);
        for &s in &buffer {
            assert!(s.is_finite());
        }
        assert!(comp.current_gain_reduction_db().is_finite());
    }
}
