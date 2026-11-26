//! 10-Band Parametric Equalizer processor with parameter smoothing.

use crate::biquad::{BiquadFilter, BiquadParams};
use voicegg_core::{EqConfig, FilterType};

const MAX_BANDS: usize = 10;

/// Cascaded 10-band parametric equalizer with input gain and macro tone shaping.
#[derive(Debug, Clone)]
pub struct ParametricEq {
    sample_rate: f32,
    filters: [BiquadFilter; MAX_BANDS],
    bass_filter: BiquadFilter,
    voice_filter: BiquadFilter,
    treble_filter: BiquadFilter,
    input_gain_lin: f32,
    enabled: bool,
}

impl ParametricEq {
    /// Creates a new parametric equalizer initialized with flat 10-band response.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        let filters = [BiquadFilter::default(); MAX_BANDS];
        let bass_filter = BiquadFilter::new(BiquadParams::compute(
            FilterType::LowShelf,
            sr,
            120.0,
            0.0,
            0.707,
        ));
        let voice_filter = BiquadFilter::new(BiquadParams::compute(
            FilterType::Peak,
            sr,
            1200.0,
            0.0,
            1.0,
        ));
        let treble_filter = BiquadFilter::new(BiquadParams::compute(
            FilterType::HighShelf,
            sr,
            6000.0,
            0.0,
            0.707,
        ));
        let mut eq = Self {
            sample_rate: sr,
            filters,
            bass_filter,
            voice_filter,
            treble_filter,
            input_gain_lin: 1.0,
            enabled: true,
        };
        let default_cfg = EqConfig::flat_10_band();
        eq.update_config(&default_cfg);
        eq
    }

    /// Sets the sample rate and recalculates filter coefficients.
    pub fn set_sample_rate(&mut self, sample_rate: f32, config: &EqConfig) {
        if sample_rate.is_finite() && sample_rate > 0.0 {
            self.sample_rate = sample_rate;
        }
        self.update_config(config);
    }

    /// Updates the quick macro tone shaping filters (Bass 120Hz LowShelf, Voice 1200Hz Peak, Treble 6000Hz HighShelf).
    pub fn set_macro_tones(&mut self, bass_db: f32, voice_db: f32, treble_db: f32) {
        let bass = if bass_db.is_finite() {
            bass_db.clamp(-18.0, 18.0)
        } else {
            0.0
        };
        let voice = if voice_db.is_finite() {
            voice_db.clamp(-18.0, 18.0)
        } else {
            0.0
        };
        let treble = if treble_db.is_finite() {
            treble_db.clamp(-18.0, 18.0)
        } else {
            0.0
        };
        self.bass_filter.set_params(BiquadParams::compute(
            FilterType::LowShelf,
            self.sample_rate,
            120.0,
            bass,
            0.707,
        ));
        self.voice_filter.set_params(BiquadParams::compute(
            FilterType::Peak,
            self.sample_rate,
            1200.0,
            voice,
            1.0,
        ));
        self.treble_filter.set_params(BiquadParams::compute(
            FilterType::HighShelf,
            self.sample_rate,
            6000.0,
            treble,
            0.707,
        ));
    }

    /// Sets the input preamp gain in decibels (`-24.0 ..= 24.0`).
    pub fn set_input_gain(&mut self, gain_db: f32) {
        let safe_db = if gain_db.is_finite() {
            gain_db.clamp(-24.0, 24.0)
        } else {
            0.0
        };
        self.input_gain_lin = 10.0_f32.powf(safe_db / 20.0);
    }

    /// Returns the current linear input preamp gain factor.
    #[must_use]
    pub fn input_gain_lin(&self) -> f32 {
        self.input_gain_lin
    }

    /// Updates the equalizer bands, macro tones, and input gain.
    ///
    /// Always recalculates filter targets and preamp gain even when `config.enabled` is false
    /// so re-enabling the EQ immediately reflects all edits.
    pub fn update_config(&mut self, config: &EqConfig) {
        self.enabled = config.enabled;

        let num_bands = config.bands.len().min(MAX_BANDS);
        for (i, band) in config.bands.iter().take(num_bands).enumerate() {
            if !band.enabled
                || !band.freq_hz.is_finite()
                || !band.gain_db.is_finite()
                || !band.q.is_finite()
            {
                self.filters[i].set_params(BiquadParams::identity());
                continue;
            }

            let effective_gain = band.gain_db.clamp(-24.0, 24.0);
            let params = BiquadParams::compute(
                band.filter_type,
                self.sample_rate,
                band.freq_hz,
                effective_gain,
                band.q,
            );

            self.filters[i].set_params(params);
        }

        // Reset any unused bands beyond config.bands.len() to identity passthrough
        for i in num_bands..MAX_BANDS {
            self.filters[i].set_params(BiquadParams::identity());
        }

        self.set_macro_tones(config.bass_db, config.voice_db, config.treble_db);
        self.set_input_gain(config.input_gain_db);
    }

    /// Resets filter delay registers to zero.
    pub fn reset(&mut self) {
        for filter in &mut self.filters {
            filter.reset();
        }
        self.bass_filter.reset();
        self.voice_filter.reset();
        self.treble_filter.reset();
    }

    /// Applies only the input preamp gain in-place (for preamp-first microphone routing).
    #[inline]
    pub fn apply_input_gain(&self, samples: &mut [f32]) {
        let gain = self.input_gain_lin;
        for sample in samples.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            } else {
                *sample *= gain;
            }
        }
    }

    /// Processes a single audio sample through the 10 EQ bands and macro tones ONLY (without `input_gain_lin`).
    #[inline(always)]
    pub fn process_sample_eq_only(&mut self, mut sample: f32) -> f32 {
        if !sample.is_finite() {
            return 0.0;
        }
        if !self.enabled {
            return sample;
        }
        for filter in &mut self.filters {
            sample = filter.process_sample(sample);
        }
        sample = self.bass_filter.process_sample(sample);
        sample = self.voice_filter.process_sample(sample);
        sample = self.treble_filter.process_sample(sample);
        if !sample.is_finite() {
            0.0
        } else {
            sample
        }
    }

    /// Processes an audio slice in-place through EQ bands and macro tones ONLY (without `input_gain_lin`).
    #[inline]
    pub fn process_eq_only(&mut self, samples: &mut [f32]) {
        if !self.enabled {
            for sample in samples.iter_mut() {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
            return;
        }
        for sample in samples.iter_mut() {
            *sample = self.process_sample_eq_only(*sample);
        }
    }

    /// Processes a single audio sample in-place through input gain, 10 cascaded bands, and macro tones.
    ///
    /// Always applies `input_gain_lin` even when the EQ bands are bypassed (`enabled == false`).
    #[inline(always)]
    pub fn process_sample(&mut self, mut sample: f32) -> f32 {
        if !sample.is_finite() {
            return 0.0;
        }
        sample *= self.input_gain_lin;
        if !self.enabled {
            return sample;
        }
        for filter in &mut self.filters {
            sample = filter.process_sample(sample);
        }
        sample = self.bass_filter.process_sample(sample);
        sample = self.voice_filter.process_sample(sample);
        sample = self.treble_filter.process_sample(sample);
        if !sample.is_finite() {
            0.0
        } else {
            sample
        }
    }

    /// Processes an audio slice in-place through input gain, 10 bands, and macro tones.
    ///
    /// Always applies `input_gain_lin` even when the EQ bands are bypassed (`enabled == false`).
    #[inline]
    pub fn process(&mut self, samples: &mut [f32]) {
        if !self.enabled {
            self.apply_input_gain(samples);
            return;
        }
        for sample in samples.iter_mut() {
            *sample = self.process_sample(*sample);
        }
    }

    /// Processes an audio slice in-place (alias for `process`).
    #[inline]
    pub fn process_slice(&mut self, buffer: &mut [f32]) {
        self.process(buffer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flat_eq_passthrough() {
        let mut eq = ParametricEq::new(48000.0);
        let mut buffer = vec![0.5_f32; 128];
        let original = buffer.clone();

        eq.process(&mut buffer);

        for (a, b) in buffer.iter().zip(original.iter()) {
            assert!((a - b).abs() < 1e-4);
        }
    }

    #[test]
    fn test_eq_disabled_bypass_still_applies_input_gain() {
        let mut eq = ParametricEq::new(48000.0);
        let mut cfg = EqConfig::flat_10_band();
        cfg.enabled = false;
        cfg.input_gain_db = 0.0;
        eq.update_config(&cfg);

        let mut buffer = vec![0.75_f32; 64];
        let original = buffer.clone();
        eq.process(&mut buffer);
        assert_eq!(buffer, original);

        // Now set +6 dB input preamp gain while EQ remains disabled
        cfg.input_gain_db = 6.0;
        eq.update_config(&cfg);
        let mut gained = vec![0.25_f32; 64];
        eq.process(&mut gained);
        let expected = 0.25 * 10.0_f32.powf(6.0 / 20.0);
        for &s in &gained {
            assert!((s - expected).abs() < 1e-4);
        }
    }

    #[test]
    fn test_update_config_while_disabled_applies_on_reenable() {
        let mut eq = ParametricEq::new(48000.0);
        let mut cfg = EqConfig::flat_10_band();
        cfg.enabled = false;
        cfg.bands[5].gain_db = 9.0; // Edit 1 kHz band while disabled
        eq.update_config(&cfg);

        // Band 5 target must already reflect the +9 dB edit
        assert_ne!(eq.filters[5].target_params(), BiquadParams::identity());
    }

    #[test]
    fn test_input_gain_and_eq_only_split() {
        let mut eq = ParametricEq::new(48000.0);
        eq.set_input_gain(6.0);
        assert!((eq.input_gain_lin() - 10.0_f32.powf(6.0 / 20.0)).abs() < 1e-4);

        let mut buf_split = vec![0.25_f32; 64];
        eq.apply_input_gain(&mut buf_split);
        eq.process_eq_only(&mut buf_split);

        let expected = 0.25 * 10.0_f32.powf(6.0 / 20.0);
        for &sample in &buf_split {
            assert!((sample - expected).abs() < 1e-3);
        }
    }

    #[test]
    fn test_macro_tones() {
        let mut eq = ParametricEq::new(48000.0);
        eq.set_macro_tones(3.0, -2.0, 4.0);

        let mut buffer = vec![0.2_f32; 256];
        eq.process(&mut buffer);
        for &sample in &buffer {
            assert!(!sample.is_nan());
        }
    }

    #[test]
    fn test_reset_unused_bands() {
        let mut eq = ParametricEq::new(48000.0);
        let mut cfg10 = EqConfig::flat_10_band();
        for band in &mut cfg10.bands {
            band.gain_db = 12.0;
        }
        eq.update_config(&cfg10);

        let cfg3 = EqConfig {
            enabled: true,
            bands: cfg10.bands[..3].to_vec(),
            bass_db: 0.0,
            voice_db: 0.0,
            treble_db: 0.0,
            input_gain_db: 0.0,
        };
        eq.update_config(&cfg3);

        for i in 3..MAX_BANDS {
            assert_eq!(eq.filters[i].target_params(), BiquadParams::identity());
        }
    }

    #[test]
    fn test_eq_nan_and_denormal_safety() {
        let mut eq = ParametricEq::new(48000.0);
        let mut buffer = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-38, -1e-38];
        eq.process(&mut buffer);
        for &s in &buffer {
            assert!(s.is_finite());
            assert!(!s.is_nan());
        }
    }
}
