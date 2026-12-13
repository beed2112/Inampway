//! The main window's visualizer (76×16 at 24,43): a 19-bar spectrum analyzer with falling peaks,
//! or an oscilloscope, in the skin's viscolor.txt colours. Click it to switch modes.

use crate::gfx::Bitmap;

pub const X: i32 = 24;
pub const Y: i32 = 43;
pub const W: i32 = 76;
pub const H: i32 = 16;
const BARS: usize = 19;
const N: usize = 512;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Mode {
    Spectrum,
    Scope,
    Off,
}

pub struct Vis {
    pub mode: Mode,
    bars: [f32; BARS],
    peaks: [f32; BARS],
    peak_hold: [u8; BARS],
    scope: [f32; W as usize],
}

impl Default for Vis {
    fn default() -> Self {
        Vis { mode: Mode::Spectrum, bars: [0.0; BARS], peaks: [0.0; BARS], peak_hold: [0; BARS], scope: [0.0; W as usize] }
    }
}

/// In-place radix-2 FFT (n a power of two).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// The 24 visualizer colours: the skin's, or a classic green-to-red set.
pub fn colors(skin: &[u32]) -> Vec<u32> {
    if skin.len() >= 24 {
        return skin.to_vec();
    }
    let mut c = vec![0x000000, 0x181818];
    for i in 0..16 {
        let t = i as f32 / 15.0; // 0 = top (red) .. 1 = bottom (green)
        let r = (255.0 * (1.0 - t).min(1.0) * 1.0) as u32;
        let g = (255.0 * t.min(1.0).max(0.35)) as u32;
        c.push((r << 16) | (g << 8));
    }
    c.extend([0xffffff, 0xd6d6de, 0xb5b5bd, 0x949494, 0x737373, 0xc6c6c6]);
    c
}

impl Vis {
    pub fn cycle(&mut self) {
        self.mode = match self.mode {
            Mode::Spectrum => Mode::Scope,
            Mode::Scope => Mode::Off,
            Mode::Off => Mode::Spectrum,
        };
    }

    /// Takes the latest output (mono, newest last). `playing` false lets everything fall.
    pub fn update(&mut self, samples: &[f32], rate: u32, playing: bool) {
        if !playing || samples.len() < N {
            for b in self.bars.iter_mut() {
                *b = (*b - 1.5).max(0.0);
            }
            for p in self.peaks.iter_mut() {
                *p = (*p - 0.5).max(0.0);
            }
            self.scope = [0.0; W as usize];
            return;
        }
        let s = &samples[samples.len() - N..];
        // oscilloscope: the newest 76 points, spread over 2 samples each
        for (i, v) in self.scope.iter_mut().enumerate() {
            *v = s[N - 2 * W as usize + 2 * i];
        }
        // spectrum
        let mut re: Vec<f32> = s
            .iter()
            .enumerate()
            .map(|(i, v)| v * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (N - 1) as f32).cos()))
            .collect();
        let mut im = vec![0.0f32; N];
        fft(&mut re, &mut im);
        let bin_hz = rate.max(8000) as f32 / N as f32;
        let (lo, hi) = (60.0f32, 16000.0f32);
        for b in 0..BARS {
            let f0 = lo * (hi / lo).powf(b as f32 / BARS as f32);
            let f1 = lo * (hi / lo).powf((b + 1) as f32 / BARS as f32);
            let (k0, k1) = ((f0 / bin_hz) as usize, ((f1 / bin_hz) as usize).max((f0 / bin_hz) as usize + 1));
            let mag = (k0..k1.min(N / 2)).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt()).fold(0.0f32, f32::max);
            let db = 20.0 * (mag / (N as f32 / 4.0) + 1e-9).log10();
            let h = ((db + 50.0) / 50.0 * H as f32).clamp(0.0, H as f32);
            self.bars[b] = if h > self.bars[b] { h } else { (self.bars[b] - 1.2).max(h) };
            if self.bars[b] >= self.peaks[b] {
                self.peaks[b] = self.bars[b];
                self.peak_hold[b] = 8;
            } else if self.peak_hold[b] > 0 {
                self.peak_hold[b] -= 1;
            } else {
                self.peaks[b] = (self.peaks[b] - 0.4).max(0.0);
            }
        }
    }

    pub fn draw(&self, f: &mut Bitmap, colors: &[u32]) {
        match self.mode {
            Mode::Off => {}
            Mode::Spectrum => {
                for b in 0..BARS {
                    let x = X + b as i32 * 4;
                    let h = self.bars[b].round() as i32;
                    for row in 0..h {
                        let y = Y + H - 1 - row;
                        // colour by height: viscolor 2 is the top row, 17 the bottom
                        let c = colors[(2 + (H - 1 - row)) as usize];
                        f.fill(x, y, 3, 1, c);
                    }
                    let p = self.peaks[b].round() as i32;
                    if p > 0 {
                        f.fill(x, Y + H - p, 3, 1, colors[23]);
                    }
                }
            }
            Mode::Scope => {
                let mut last: Option<i32> = None;
                for (i, v) in self.scope.iter().enumerate() {
                    let y = (H / 2 - (v * H as f32).round() as i32).clamp(0, H - 1);
                    let (a, b) = match last {
                        Some(l) => (l.min(y), l.max(y)),
                        None => (y, y),
                    };
                    for yy in a..=b {
                        let dist = ((yy - H / 2).abs() / 2).min(4) as usize;
                        f.fill(X + i as i32, Y + yy, 1, 1, colors[18 + dist]);
                    }
                    last = Some(y);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_tone() {
        let n = 64;
        let mut re: Vec<f32> = (0..n).map(|i| (std::f32::consts::TAU * 5.0 * i as f32 / n as f32).sin()).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mags: Vec<f32> = (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt()).collect();
        let top = mags.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(top, 5);
    }

    #[test]
    fn a_1khz_tone_lights_the_middle() {
        let rate = 44100;
        let samples: Vec<f32> = (0..1024).map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / rate as f32).sin() * 0.8).collect();
        let mut v = Vis::default();
        v.update(&samples, rate, true);
        let top = v.bars.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert!((7..=11).contains(&top), "bar {top}");
        assert!(v.bars[0] < v.bars[top]);
    }
}
