//! 3D Spatial Audio virtualization processor (clean M/S widening + distance-scaled
//! early-reflection width + subtle 2 kHz-filtered Haas ITD crossfeed).

/// Stereo 3D spatial soundstage processor.
#[derive(Debug, Clone)]
pub struct SpatialProcessor {
    sample_rate: f32,
    enabled: bool,
    distance: f32,
    immersion: f32,
    delay_l: Vec<f32>,
    delay_r: Vec<f32>,
    write_idx: usize,
    lp_state_l: f32,
    lp_state_r: f32,
    er_lp_state: f32,
}

impl SpatialProcessor {
    /// Creates a new spatial processor for the given sample rate, virtual speaker distance (`0.0..1.0`),
    /// and immersion factor (`0.0..1.0`).
    #[must_use]
    pub fn new(sample_rate: f32, distance: f32, immersion: f32) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        // Buffer accommodates both Haas ITD (up to 0.65 ms) and subtle early reflections (up to 3.2 ms)
        let max_delay = ((sr * 0.004).ceil() as usize).max(192);
        let safe_distance = if distance.is_finite() {
            distance.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let safe_immersion = if immersion.is_finite() {
            immersion.clamp(0.0, 1.0)
        } else {
            0.5
        };
        Self {
            sample_rate: sr,
            enabled: true,
            distance: safe_distance,
            immersion: safe_immersion,
            delay_l: vec![0.0; max_delay],
            delay_r: vec![0.0; max_delay],
            write_idx: 0,
            lp_state_l: 0.0,
            lp_state_r: 0.0,
            er_lp_state: 0.0,
        }
    }

    /// Updates spatial distance (`0.0..1.0`) and immersion (`0.0..1.0`) parameters.
    pub fn set_params(&mut self, distance: f32, immersion: f32) {
        if distance.is_finite() {
            self.distance = distance.clamp(0.0, 1.0);
        }
        if immersion.is_finite() {
            self.immersion = immersion.clamp(0.0, 1.0);
        }
    }

    /// Enables or disables spatial processing.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Returns whether spatial processing is active.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Clears internal delay lines and filter state.
    pub fn reset(&mut self) {
        self.delay_l.fill(0.0);
        self.delay_r.fill(0.0);
        self.write_idx = 0;
        self.lp_state_l = 0.0;
        self.lp_state_r = 0.0;
        self.er_lp_state = 0.0;
    }

    /// Processes stereo audio buffers in-place to expand directional soundstage cues
    /// without hollow comb-filtering artifacts.
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        if !self.enabled || self.immersion <= 0.001 || len == 0 {
            return;
        }
        let buf_len = self.delay_l.len();
        if buf_len < 4 {
            return;
        }

        // Distance-scaled Interaural Time Delay (ITD): 0.15 ms (close) -> 0.65 ms (far)
        let itd_samples = (((0.00015 + 0.00050 * self.distance) * self.sample_rate).round()
            as usize)
            .clamp(1, buf_len - 1);

        // Distance-scaled subtle early reflection tap: 1.2 ms (close) -> 3.2 ms (far)
        let er_samples = (((0.0012 + 0.0020 * self.distance) * self.sample_rate).round() as usize)
            .clamp(2, buf_len - 1);

        // Clean Mid/Side soundstage widening scaled by both immersion and distance
        let width = 1.0 + self.immersion * (0.35 + 0.35 * self.distance);

        // Subtle 2 kHz-filtered Haas ITD crossfeed strictly capped <= 0.12 to eliminate hollow comb phasing
        let crossfeed = ((0.04 + 0.08 * self.distance) * self.immersion).min(0.12);

        // Subtle side-only early-reflection width cue (leaves center mono dialogue completely untouched)
        let er_side_mix = 0.04 * self.distance * self.immersion;

        // One-pole 2.0 kHz head-shadowing low-pass coefficient
        let lp_coeff = (-2.0 * std::f32::consts::PI * 2000.0 / self.sample_rate).exp();
        let norm = 1.0 / (1.0 + 0.08 * self.immersion);

        for i in 0..len {
            let l_in = if left[i].is_finite() { left[i] } else { 0.0 };
            let r_in = if right[i].is_finite() { right[i] } else { 0.0 };

            self.delay_l[self.write_idx] = l_in;
            self.delay_r[self.write_idx] = r_in;

            let itd_idx = (self.write_idx + buf_len - itd_samples) % buf_len;
            let delayed_l = self.delay_l[itd_idx];
            let delayed_r = self.delay_r[itd_idx];

            self.lp_state_l = self.lp_state_l * lp_coeff + delayed_l * (1.0 - lp_coeff);
            self.lp_state_r = self.lp_state_r * lp_coeff + delayed_r * (1.0 - lp_coeff);
            if self.lp_state_l.abs() < 1e-25 {
                self.lp_state_l = 0.0;
            }
            if self.lp_state_r.abs() < 1e-25 {
                self.lp_state_r = 0.0;
            }

            let er_idx = (self.write_idx + buf_len - er_samples) % buf_len;
            let er_side_raw = 0.5 * (self.delay_l[er_idx] - self.delay_r[er_idx]);
            self.er_lp_state = self.er_lp_state * lp_coeff + er_side_raw * (1.0 - lp_coeff);
            if self.er_lp_state.abs() < 1e-25 {
                self.er_lp_state = 0.0;
            }

            let mid = 0.5 * (l_in + r_in);
            let side = 0.5 * (l_in - r_in) * width + er_side_mix * self.er_lp_state;

            left[i] = ((mid + side) - crossfeed * self.lp_state_r) * norm;
            right[i] = ((mid - side) - crossfeed * self.lp_state_l) * norm;

            self.write_idx = (self.write_idx + 1) % buf_len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_spatial_processor_widens_stereo() {
        let mut sp = SpatialProcessor::new(48000.0, 0.5, 0.8);
        let mut left = vec![0.5_f32; 128];
        let mut right = vec![-0.2_f32; 128];
        let orig_diff = (left[64] - right[64]).abs();

        sp.process_stereo(&mut left, &mut right);

        let new_diff = (left[64] - right[64]).abs();
        assert!(new_diff > orig_diff, "Expected wider stereo separation");
    }

    #[test]
    fn test_spatial_distance_scales_width_meaningfully() {
        let mut close_sp = SpatialProcessor::new(48000.0, 0.0, 0.8);
        let mut far_sp = SpatialProcessor::new(48000.0, 1.0, 0.8);

        let mut close_l = vec![0.4_f32; 256];
        let mut close_r = vec![-0.1_f32; 256];
        let mut far_l = close_l.clone();
        let mut far_r = close_r.clone();

        close_sp.process_stereo(&mut close_l, &mut close_r);
        far_sp.process_stereo(&mut far_l, &mut far_r);

        let close_sep = (close_l[200] - close_r[200]).abs();
        let far_sep = (far_l[200] - far_r[200]).abs();
        assert!(
            far_sep > close_sep + 0.05,
            "Higher distance must meaningfully expand stereo soundstage: close={close_sep}, far={far_sep}"
        );
    }

    #[test]
    fn test_spatial_nan_safety() {
        let mut sp = SpatialProcessor::new(48000.0, f32::NAN, 0.8);
        let mut l = vec![f32::NAN, 0.3, f32::INFINITY, -0.2];
        let mut r = vec![0.1, f32::NEG_INFINITY, 0.2, f32::NAN];
        sp.process_stereo(&mut l, &mut r);
        for (&a, &b) in l.iter().zip(r.iter()) {
            assert!(a.is_finite() && b.is_finite());
        }
    }
}
