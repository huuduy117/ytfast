/// 8 ms lookahead stereo peak limiter.
///
/// Holds audio for 8 ms so the gain envelope ramps down smoothly *before* an
/// EQ-boosted transient reaches the output, preventing harsh clipping without
/// coloring quiet passages.
pub struct LookaheadLimiter {
    delay: Vec<[f32; 2]>,
    write_pos: usize,
    ceiling: f32,
    gain: f32,
    attack_coeff: f32,
    release_coeff: f32,
}

impl LookaheadLimiter {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000);
        let delay_frames = ((sr as usize) * 8 / 1000).max(1);
        let attack_coeff = 1.0 - (-1.0 / (delay_frames as f32 * 0.35).max(1.0)).exp();
        let release_frames = (sr as f32 * 0.08).max(1.0);
        let release_coeff = 1.0 - (-1.0 / release_frames).exp();

        Self {
            delay: vec![[0.0; 2]; delay_frames],
            write_pos: 0,
            ceiling: 0.98,
            gain: 1.0,
            attack_coeff,
            release_coeff,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000);
        let expected = ((sr as usize) * 8 / 1000).max(1);
        if self.delay.len() != expected {
            *self = Self::new(sr);
        }
    }

    /// Clears held lookahead audio on manual seek/skip so old track tails never leak.
    pub fn reset(&mut self) {
        self.delay.fill([0.0; 2]);
        self.write_pos = 0;
        self.gain = 1.0;
    }

    pub fn process_stereo(&mut self, samples: &mut [f32]) {
        let len = self.delay.len();
        for frame in samples.chunks_exact_mut(2) {
            let in_l = if frame[0].is_finite() { frame[0] } else { 0.0 };
            let in_r = if frame[1].is_finite() { frame[1] } else { 0.0 };

            let delayed = self.delay[self.write_pos];
            self.delay[self.write_pos] = [in_l, in_r];
            self.write_pos += 1;
            if self.write_pos == len {
                self.write_pos = 0;
            }

            // Detect peak on the incoming sample 8 ms ahead of what we output now.
            let peak = in_l.abs().max(in_r.abs());
            let target_gain = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };

            if target_gain < self.gain {
                self.gain += (target_gain - self.gain) * self.attack_coeff;
            } else {
                self.gain += (target_gain - self.gain) * self.release_coeff;
            }

            // Safety clamp in case an extreme instantaneous spike exceeds attack window.
            frame[0] = (delayed[0] * self.gain).clamp(-1.0, 1.0);
            frame[1] = (delayed[1] * self.gain).clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_hot_signal_and_preserves_quiet_signal() {
        let mut lim = LookaheadLimiter::new(48_000);
        let mut quiet = vec![0.2_f32; 4000];
        lim.process_stereo(&mut quiet);
        // After the 8 ms delay fills, quiet audio passes at unity gain.
        assert!((quiet[quiet.len() - 1] - 0.2).abs() < 1e-4);

        let mut hot = vec![3.5_f32; 4000];
        lim.process_stereo(&mut hot);
        assert!(hot.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(hot[hot.len() - 1] <= 0.99);

        lim.reset();
        let mut silence = vec![0.0_f32; 64];
        lim.process_stereo(&mut silence);
        assert!(silence.iter().all(|&s| s == 0.0));
    }
}
