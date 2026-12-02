use std::f64::consts::PI;

use ytfast_core::{EQ_BANDS_HZ, EqSettings};

const FLAT_THRESHOLD_DB: f32 = 0.05;
const PEAKING_Q: f64 = 1.41;

#[derive(Clone, Copy, Default)]
struct Biquad {
    active: bool,
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    // Left and right delay lines (Direct Form II Transposed).
    z1: [f64; 2],
    z2: [f64; 2],
}

impl Biquad {
    fn peaking(sample_rate: f64, freq_hz: f64, gain_db: f64, q: f64) -> Self {
        if gain_db.abs() < f64::from(FLAT_THRESHOLD_DB) || freq_hz >= sample_rate * 0.45 {
            return Self::default();
        }
        let a = 10_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq_hz / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        Self {
            active: true,
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }

    #[inline]
    fn process_sample(&mut self, ch: usize, x: f64) -> f64 {
        let y = self.b0 * x + self.z1[ch];
        self.z1[ch] = self.b1 * x - self.a1 * y + self.z2[ch];
        self.z2[ch] = self.b2 * x - self.a2 * y;
        y
    }

    fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }
}

/// 10-band Winamp-style peaking EQ with preamp, stereo balance, and mono downmix.
///
/// Output headroom is handled downstream by `LookaheadLimiter`.
pub struct EqProcessor {
    sample_rate: f64,
    settings: EqSettings,
    preamp_gain: f64,
    has_preamp: bool,
    left_gain: f32,
    right_gain: f32,
    filters: [Biquad; 10],
    active_bands: [usize; 10],
    active_count: usize,
}

impl EqProcessor {
    pub fn new(sample_rate: u32, settings: EqSettings) -> Self {
        let mut proc = Self {
            sample_rate: f64::from(sample_rate.max(8_000)),
            settings: EqSettings::default(),
            preamp_gain: 1.0,
            has_preamp: false,
            left_gain: 1.0,
            right_gain: 1.0,
            filters: [Biquad::default(); 10],
            active_bands: [0; 10],
            active_count: 0,
        };
        proc.update(settings);
        proc
    }

    pub fn update(&mut self, settings: EqSettings) {
        let clamped = settings.clamped();
        if self.settings == clamped {
            return;
        }
        self.settings = clamped;
        self.has_preamp = clamped.preamp_db.abs() >= FLAT_THRESHOLD_DB;
        self.preamp_gain = if self.has_preamp {
            10_f64.powf(f64::from(clamped.preamp_db) / 20.0)
        } else {
            1.0
        };
        // Attenuate the opposite channel for clean stereo balance without boosting above 0 dB.
        self.left_gain = (1.0 - clamped.balance.max(0.0)).clamp(0.0, 1.0);
        self.right_gain = (1.0 + clamped.balance.min(0.0)).clamp(0.0, 1.0);

        self.active_count = 0;
        for (idx, &freq) in EQ_BANDS_HZ.iter().enumerate() {
            let mut next = Biquad::peaking(
                self.sample_rate,
                f64::from(freq),
                f64::from(clamped.bands_db[idx]),
                PEAKING_Q,
            );
            // Preserve filter state across small slider moves to avoid clicks.
            next.z1 = self.filters[idx].z1;
            next.z2 = self.filters[idx].z2;
            if next.active {
                self.active_bands[self.active_count] = idx;
                self.active_count += 1;
            }
            self.filters[idx] = next;
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = f64::from(sample_rate.max(8_000));
        if (self.sample_rate - sr).abs() < 1.0 {
            return;
        }
        self.sample_rate = sr;
        let current = self.settings;
        self.settings = EqSettings {
            enabled: !current.enabled,
            ..current
        };
        self.update(current);
        self.reset();
    }

    pub fn reset(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
    }

    /// Processes interleaved stereo samples in place.
    /// Balance and mono still apply even when the 10-band EQ is bypassed.
    pub fn process_stereo(&mut self, samples: &mut [f32]) {
        if self.settings.enabled && (self.active_count > 0 || self.has_preamp) {
            let preamp = self.preamp_gain;
            let has_preamp = self.has_preamp;
            let active = &self.active_bands[..self.active_count];
            for frame in samples.chunks_exact_mut(2) {
                for (ch, sample) in frame.iter_mut().enumerate() {
                    let mut x = f64::from(*sample);
                    if has_preamp {
                        x *= preamp;
                    }
                    for &band_idx in active {
                        x = self.filters[band_idx].process_sample(ch, x);
                    }
                    *sample = x as f32;
                }
            }
        }

        if self.settings.mono {
            for frame in samples.chunks_exact_mut(2) {
                let m = 0.5 * (frame[0] + frame[1]);
                frame[0] = m;
                frame[1] = m;
            }
        }

        if self.settings.balance.abs() > 1e-4 {
            let lg = self.left_gain;
            let rg = self.right_gain;
            for frame in samples.chunks_exact_mut(2) {
                frame[0] *= lg;
                frame[1] *= rg;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_eq_is_exact_passthrough() {
        let mut eq = EqProcessor::new(48_000, EqSettings::default());
        let mut buf = [0.25_f32, -0.5, 0.75, -0.1];
        let orig = buf;
        eq.process_stereo(&mut buf);
        assert_eq!(buf, orig);
    }

    #[test]
    fn enabled_but_flat_eq_is_exact_passthrough() {
        let settings = EqSettings {
            enabled: true,
            ..Default::default()
        };
        let mut eq = EqProcessor::new(48_000, settings);
        let mut buf = [0.25_f32, -0.5, 0.75, -0.1];
        let orig = buf;
        eq.process_stereo(&mut buf);
        assert_eq!(buf, orig);
    }

    #[test]
    fn mono_and_balance_apply_even_when_eq_bypassed() {
        let settings = EqSettings {
            enabled: false,
            mono: true,
            balance: -1.0,
            ..Default::default()
        };
        let mut eq = EqProcessor::new(48_000, settings);
        let mut buf = [0.8_f32, 0.2];
        eq.process_stereo(&mut buf);
        assert!((buf[0] - 0.5).abs() < 1e-5);
        assert!(buf[1].abs() < 1e-5);
    }
}
