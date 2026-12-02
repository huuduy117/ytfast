use std::f32::consts::PI;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU32, Ordering};

pub const SPECTRUM_BARS: usize = 16;
pub const WAVE_SAMPLES: usize = 64;
const FFT_SIZE: usize = 128;

fn hann_window() -> &'static [f32; FFT_SIZE] {
    static WINDOW: OnceLock<[f32; FFT_SIZE]> = OnceLock::new();
    WINDOW.get_or_init(|| {
        std::array::from_fn(|i| {
            0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE as f32 - 1.0)).cos())
        })
    })
}

#[derive(Clone, Copy, Debug)]
pub struct VisSnapshot {
    pub bars: [f32; SPECTRUM_BARS],
    pub peaks: [f32; SPECTRUM_BARS],
    pub wave: [f32; WAVE_SAMPLES],
}

/// Lock-free post-EQ, pre-volume visualizer snapshot (spectrum + peak hold + oscilloscope).
pub struct SpectrumTap {
    bars: [AtomicU32; SPECTRUM_BARS],
    peaks: [AtomicU32; SPECTRUM_BARS],
    wave: [AtomicU32; WAVE_SAMPLES],
}

impl Default for SpectrumTap {
    fn default() -> Self {
        Self {
            bars: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            peaks: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            wave: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
        }
    }
}

impl SpectrumTap {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn clear(&self) {
        let zero = 0.0_f32.to_bits();
        for bar in &self.bars {
            bar.store(zero, Ordering::Relaxed);
        }
        for peak in &self.peaks {
            peak.store(zero, Ordering::Relaxed);
        }
        for sample in &self.wave {
            sample.store(zero, Ordering::Relaxed);
        }
    }

    pub fn snapshot(&self) -> VisSnapshot {
        VisSnapshot {
            bars: std::array::from_fn(|i| f32::from_bits(self.bars[i].load(Ordering::Relaxed))),
            peaks: std::array::from_fn(|i| f32::from_bits(self.peaks[i].load(Ordering::Relaxed))),
            wave: std::array::from_fn(|i| f32::from_bits(self.wave[i].load(Ordering::Relaxed))),
        }
    }

    /// Computes a lightweight 16-bar log-spaced spectrum, falling peak caps, and
    /// 64-point oscilloscope waveform from interleaved stereo PCM. Zero heap allocations.
    pub fn push_stereo(&self, interleaved: &[f32]) {
        if interleaved.len() < FFT_SIZE * 2 {
            return;
        }
        let mut re = [0.0_f32; FFT_SIZE];
        let mut im = [0.0_f32; FFT_SIZE];

        let window = hann_window();
        let start = interleaved.len() - FFT_SIZE * 2;
        for i in 0..FFT_SIZE {
            let l = interleaved[start + i * 2];
            let r = interleaved[start + i * 2 + 1];
            let mono = 0.5 * (l + r);
            if i % 2 == 0 {
                self.wave[i / 2].store(mono.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
            }
            re[i] = mono * window[i];
        }

        fft_radix2(&mut re, &mut im);

        const BIN_EDGES: [usize; SPECTRUM_BARS + 1] = [
            1, 2, 3, 4, 5, 6, 8, 10, 12, 15, 19, 24, 30, 38, 48, 56, 64,
        ];

        for bar in 0..SPECTRUM_BARS {
            let lo = BIN_EDGES[bar];
            let hi = BIN_EDGES[bar + 1];
            let mut sum = 0.0_f32;
            for k in lo..hi {
                sum += (re[k] * re[k] + im[k] * im[k]).sqrt();
            }
            let avg = sum / ((hi - lo) as f32 * (FFT_SIZE as f32 * 0.25));
            let level = (avg.mul_add(8.0, 1.0).ln() / 9.0_f32.ln()).clamp(0.0, 1.0);

            let prev = f32::from_bits(self.bars[bar].load(Ordering::Relaxed));
            let smoothed = if level > prev {
                level
            } else {
                (prev * 0.80 + level * 0.20).max(0.0)
            };
            self.bars[bar].store(smoothed.to_bits(), Ordering::Relaxed);

            // Classic Winamp slow-falling peak-hold cap.
            let prev_peak = f32::from_bits(self.peaks[bar].load(Ordering::Relaxed));
            let next_peak = if smoothed >= prev_peak {
                smoothed
            } else {
                (prev_peak - 0.018).max(smoothed)
            };
            self.peaks[bar].store(next_peak.to_bits(), Ordering::Relaxed);
        }
    }
}

fn fft_radix2(re: &mut [f32; FFT_SIZE], im: &mut [f32; FFT_SIZE]) {
    let n = FFT_SIZE;
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let half = len / 2;
        for i in (0..n).step_by(len) {
            let mut w_re = 1.0_f32;
            let mut w_im = 0.0_f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_peak_hold_and_oscilloscope_capture_and_clear() {
        let tap = SpectrumTap::new();
        let mut stereo = vec![0.0_f32; FFT_SIZE * 2];
        for i in 0..FFT_SIZE {
            let s = (2.0 * PI * 10.0 * i as f32 / FFT_SIZE as f32).sin();
            stereo[i * 2] = s;
            stereo[i * 2 + 1] = s;
        }
        tap.push_stereo(&stereo);
        let snap = tap.snapshot();
        assert!(snap.bars.iter().any(|&v| v > 0.1));
        assert!(snap.peaks.iter().zip(snap.bars.iter()).all(|(p, b)| p >= b));
        assert!(snap.wave.iter().any(|&v| v.abs() > 0.5));

        tap.clear();
        let cleared = tap.snapshot();
        assert!(cleared.bars.iter().all(|&v| v == 0.0));
        assert!(cleared.peaks.iter().all(|&v| v == 0.0));
        assert!(cleared.wave.iter().all(|&v| v == 0.0));
    }
}
