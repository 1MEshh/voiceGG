//! 1.5 ms true-lookahead safety limiter with smooth attack ramp and stereo linking.
//!
//! Uses a 72-sample (1.5 ms at 48 kHz) lookahead delay ring buffer combined with an `O(1)`
//! sliding-window minimum gain detector and matched boxcar-FIR attack smoother so incoming
//! transients ramp down cleanly across the entire lookahead window with zero hard clipping
//! and zero heap allocations on the audio thread.

use std::collections::VecDeque;

const LOOKAHEAD_SECONDS: f32 = 0.0015; // 1.5 ms -> 72 samples at 48 kHz
const SUM_RECALC_INTERVAL: u64 = 4096;

/// True-lookahead peak limiter with configurable ceiling, smooth 1.5 ms attack ramp,
/// and exponential release.
#[derive(Debug, Clone)]
pub struct Limiter {
    sample_rate: f32,
    lookahead_samples: usize,
    ceiling_linear: f32,
    release_coeff: f32,
    delay_l: Vec<f32>,
    delay_r: Vec<f32>,
    delay_idx: usize,
    // Monotonic queue tracking exact sliding-window minimum target gain over [t - L ..= t]
    min_deque: VecDeque<(u64, f32)>,
    sample_counter: u64,
    // Post-window release envelope (<= sliding min gain)
    env_gain: f32,
    // L-sample moving average (boxcar FIR) for clickless linear attack ramp over lookahead window
    boxcar: Vec<f32>,
    boxcar_idx: usize,
    boxcar_sum: f64,
}

impl Default for Limiter {
    fn default() -> Self {
        // Safe default: -0.5 dBFS ceiling at 48000 Hz sample rate
        Self::new(48_000.0, -0.5, 50.0)
    }
}

impl Limiter {
    /// Creates a new 1.5 ms true-lookahead limiter with the given sample rate, ceiling in dBFS,
    /// and release time in milliseconds.
    #[must_use]
    pub fn new(sample_rate: f32, ceiling_db: f32, release_ms: f32) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        let lookahead_samples = ((sr * LOOKAHEAD_SECONDS).round() as usize).clamp(1, 256);

        let mut limiter = Self {
            sample_rate: sr,
            lookahead_samples,
            ceiling_linear: 10.0_f32.powf(-0.5 / 20.0),
            release_coeff: (-1.0 / (0.050 * sr)).exp(),
            delay_l: vec![0.0; lookahead_samples],
            delay_r: vec![0.0; lookahead_samples],
            delay_idx: 0,
            min_deque: VecDeque::with_capacity(lookahead_samples + 4),
            sample_counter: 0,
            env_gain: 1.0,
            boxcar: vec![1.0; lookahead_samples],
            boxcar_idx: 0,
            boxcar_sum: lookahead_samples as f64,
        };
        limiter.update_params(ceiling_db, release_ms);
        limiter
    }

    /// Updates ceiling and release parameters smoothly without resetting delay or envelope state.
    pub fn update_params(&mut self, ceiling_db: f32, release_ms: f32) {
        let safe_ceiling_db = if ceiling_db.is_finite() {
            ceiling_db.clamp(-24.0, -0.1)
        } else {
            -0.5
        };
        let safe_release_ms = if release_ms.is_finite() {
            release_ms.clamp(1.0, 2000.0)
        } else {
            50.0
        };

        self.ceiling_linear = 10.0_f32.powf(safe_ceiling_db / 20.0);
        self.release_coeff = (-1.0 / (safe_release_ms * 0.001 * self.sample_rate)).exp();
    }

    /// Updates the sample rate and recomputes the lookahead buffers and release coefficient.
    pub fn set_sample_rate(&mut self, sample_rate: f32, release_ms: f32) {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        self.sample_rate = sr;
        let new_lookahead = ((sr * LOOKAHEAD_SECONDS).round() as usize).clamp(1, 256);
        if new_lookahead != self.lookahead_samples {
            self.lookahead_samples = new_lookahead;
            self.delay_l = vec![0.0; new_lookahead];
            self.delay_r = vec![0.0; new_lookahead];
            self.boxcar = vec![1.0; new_lookahead];
            self.min_deque = VecDeque::with_capacity(new_lookahead + 4);
            self.reset();
        }
        let safe_release_ms = if release_ms.is_finite() {
            release_ms.clamp(1.0, 2000.0)
        } else {
            50.0
        };
        self.release_coeff = (-1.0 / (safe_release_ms * 0.001 * self.sample_rate)).exp();
    }

    /// Returns the fixed lookahead latency in samples (72 samples = 1.5 ms at 48 kHz).
    #[must_use]
    pub const fn latency_samples(&self) -> usize {
        self.lookahead_samples
    }

    /// Resets the internal lookahead delay lines and gain envelope history.
    pub fn reset(&mut self) {
        self.delay_l.fill(0.0);
        self.delay_r.fill(0.0);
        self.delay_idx = 0;
        self.min_deque.clear();
        self.sample_counter = 0;
        self.env_gain = 1.0;
        self.boxcar.fill(1.0);
        self.boxcar_idx = 0;
        self.boxcar_sum = self.lookahead_samples as f64;
    }

    #[inline(always)]
    fn advance_gain(&mut self, peak_in: f32) -> f32 {
        let target_gain = if peak_in > self.ceiling_linear {
            (self.ceiling_linear / peak_in).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let now = self.sample_counter;
        let win_span = self.lookahead_samples as u64;

        // Evict entries that have exited the delay line (keep window [now - L ..= now])
        while let Some(&(idx, _)) = self.min_deque.front() {
            if idx + win_span < now {
                self.min_deque.pop_front();
            } else {
                break;
            }
        }

        // Maintain monotonically non-decreasing gain values in the lookahead window
        while let Some(&(_, back_gain)) = self.min_deque.back() {
            if back_gain >= target_gain {
                self.min_deque.pop_back();
            } else {
                break;
            }
        }
        self.min_deque.push_back((now, target_gain));

        let win_min_gain = self.min_deque.front().map_or(1.0, |&(_, g)| g);

        // Instant tracking downward; smooth exponential recovery upward
        if win_min_gain < self.env_gain {
            self.env_gain = win_min_gain;
        } else {
            self.env_gain =
                self.env_gain * self.release_coeff + win_min_gain * (1.0 - self.release_coeff);
        }
        if !self.env_gain.is_finite() {
            self.env_gain = 1.0;
        }

        // L-sample boxcar FIR over env_gain creates a smooth, zero-overshoot linear ramp
        // across the full 1.5 ms lookahead window before the peak exits the delay line.
        let old = self.boxcar[self.boxcar_idx];
        self.boxcar[self.boxcar_idx] = self.env_gain;
        self.boxcar_idx += 1;
        if self.boxcar_idx >= self.lookahead_samples {
            self.boxcar_idx = 0;
        }
        self.boxcar_sum += f64::from(self.env_gain) - f64::from(old);

        self.sample_counter = self.sample_counter.wrapping_add(1);
        if (self.sample_counter & (SUM_RECALC_INTERVAL - 1)) == 0 {
            self.boxcar_sum = self.boxcar.iter().map(|&v| f64::from(v)).sum();
        }

        ((self.boxcar_sum / self.lookahead_samples as f64) as f32).clamp(0.0, 1.0)
    }

    /// Processes a single mono sample through the 1.5 ms true-lookahead limiter.
    #[inline(always)]
    pub fn process_sample(&mut self, input: f32) -> f32 {
        let x = if input.is_finite() { input } else { 0.0 };
        let delayed = self.delay_l[self.delay_idx];
        self.delay_l[self.delay_idx] = x;
        self.delay_idx += 1;
        if self.delay_idx >= self.lookahead_samples {
            self.delay_idx = 0;
        }

        let gain = self.advance_gain(x.abs());
        (delayed * gain).clamp(-self.ceiling_linear, self.ceiling_linear)
    }

    /// Processes a mono audio buffer in-place.
    #[inline]
    pub fn process_slice(&mut self, buffer: &mut [f32]) {
        for sample in buffer.iter_mut() {
            *sample = self.process_sample(*sample);
        }
    }

    /// Processes stereo audio in-place using a stereo-linked 1.5 ms lookahead envelope detector.
    ///
    /// Computes `max(|L[i]|, |R[i]|)` per sample and applies identical gain reduction to both
    /// delayed channels, preventing stereo image collapse and eliminating hard clipping.
    #[inline]
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        for i in 0..n {
            let l_in = if left[i].is_finite() { left[i] } else { 0.0 };
            let r_in = if right[i].is_finite() { right[i] } else { 0.0 };

            let delayed_l = self.delay_l[self.delay_idx];
            let delayed_r = self.delay_r[self.delay_idx];
            self.delay_l[self.delay_idx] = l_in;
            self.delay_r[self.delay_idx] = r_in;
            self.delay_idx += 1;
            if self.delay_idx >= self.lookahead_samples {
                self.delay_idx = 0;
            }

            let gain = self.advance_gain(l_in.abs().max(r_in.abs()));
            left[i] = (delayed_l * gain).clamp(-self.ceiling_linear, self.ceiling_linear);
            right[i] = (delayed_r * gain).clamp(-self.ceiling_linear, self.ceiling_linear);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_limiter_lookahead_latency_is_72_samples_at_48k() {
        let limiter = Limiter::new(48_000.0, -0.5, 50.0);
        assert_eq!(limiter.latency_samples(), 72);
    }

    #[test]
    fn test_limiter_stereo_linking() {
        let mut limiter = Limiter::new(48000.0, -6.0, 50.0);
        let ceiling = 10.0_f32.powf(-6.0 / 20.0);

        // L is loud (10.0 = +20 dB), R is quiet (0.1)
        let mut left = vec![10.0_f32; 150];
        let mut right = vec![0.1_f32; 150];

        limiter.process_stereo(&mut left, &mut right);

        for sample in &left {
            assert!(sample.abs() <= ceiling + 1e-4);
        }
        let expected_gain = ceiling / 10.0;
        let last_r = right.last().copied().unwrap();
        assert!(
            (last_r - 0.1 * expected_gain).abs() < 1e-4,
            "Stereo-linked limiter must attenuate both channels equally: expected {}, got {}",
            0.1 * expected_gain,
            last_r
        );
    }

    #[test]
    fn test_limiter_clamps_loud_signal() {
        let mut limiter = Limiter::new(48000.0, -6.0, 50.0);
        let ceiling = 10.0_f32.powf(-6.0 / 20.0);

        let mut buffer = vec![10.0_f32; 200];
        limiter.process_slice(&mut buffer);

        for sample in buffer {
            assert!(sample.abs() <= ceiling + 1e-4);
        }
    }

    #[test]
    fn test_limiter_transparent_on_quiet_signal_after_lookahead() {
        let mut limiter = Limiter::new(48000.0, -6.0, 50.0);
        let latency = limiter.latency_samples();
        let mut buffer = vec![0.1_f32; 200];
        let original = buffer.clone();

        limiter.process_slice(&mut buffer);

        // After the 1.5 ms lookahead latency, quiet signals pass with 100% transparency
        for (a, b) in buffer[latency..].iter().zip(original.iter()) {
            assert!((a - b).abs() < 1e-5, "Expected {b}, got {a}");
        }
    }

    #[test]
    fn test_limiter_smooth_lookahead_prevents_hard_clip_step() {
        let mut limiter = Limiter::new(48000.0, -6.0, 50.0);
        let ceiling = 10.0_f32.powf(-6.0 / 20.0);

        // 150 samples of steady 0.2 followed by a sudden +6 dB transient (2.0)
        let mut buffer = vec![0.2_f32; 150];
        buffer.extend(std::iter::repeat(2.0_f32).take(150));

        limiter.process_slice(&mut buffer);

        // All samples strictly below ceiling
        for &s in &buffer {
            assert!(s.abs() <= ceiling + 1e-5, "Overshoot detected: {s} > {ceiling}");
        }
        // Before the 2.0 peak exits (at index 150 + 72 = 222), gain smoothly anticipates
        // the transient during the lookahead window (indices 150..222)
        assert!(
            buffer[200] < 0.18 && buffer[200] > 0.05,
            "Expected smooth pre-peak attenuation ramp during lookahead window, got {}",
            buffer[200]
        );
        // Peak itself exits right at ceiling
        assert!(
            (buffer[222] - ceiling).abs() < 1e-3,
            "Expected peak cleanly limited to ceiling {ceiling}, got {}",
            buffer[222]
        );
    }

    #[test]
    fn test_limiter_update_params_and_nan_safety() {
        let mut limiter = Limiter::new(48000.0, -3.0, 40.0);
        limiter.update_params(f32::NAN, 0.0); // Guards invalid params safely

        let mut buffer = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.2, 0.2];
        buffer.resize(200, 0.2);
        limiter.process_slice(&mut buffer);
        for &s in &buffer {
            assert!(s.is_finite());
        }
    }
}
