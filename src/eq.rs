//! The 10-band graphic equalizer: one peaking biquad per band (RBJ cookbook), plus a preamp.

pub const BANDS: [f32; 10] = [60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0];
pub const MAX_DB: f32 = 12.0;

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    active: bool,
}

impl Biquad {
    fn peaking(rate: f32, freq: f32, db: f32, q: f32) -> Biquad {
        if freq >= rate * 0.45 || db.abs() < 0.01 {
            return Biquad { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, active: false };
        }
        let a = 10f32.powf(db / 40.0);
        let w = std::f32::consts::TAU * freq / rate;
        let alpha = w.sin() / (2.0 * q);
        let cw = w.cos();
        let a0 = 1.0 + alpha / a;
        Biquad {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cw) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cw) / a0,
            a2: (1.0 - alpha / a) / a0,
            active: true,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

pub struct EqProcessor {
    pub on: bool,
    pub pre_db: f32,
    pub gains_db: [f32; 10],
    rate: f32,
    filters: [Biquad; 10],
    state: [[State; 2]; 10],
}

impl EqProcessor {
    pub fn new(rate: f32) -> Self {
        let mut e = EqProcessor {
            on: false,
            pre_db: 0.0,
            gains_db: [0.0; 10],
            rate,
            filters: [Biquad::peaking(rate, 1000.0, 0.0, 1.0); 10],
            state: [[State::default(); 2]; 10],
        };
        e.update();
        e
    }

    fn update(&mut self) {
        for (i, f) in BANDS.iter().enumerate() {
            self.filters[i] = Biquad::peaking(self.rate, *f, self.gains_db[i], 1.2);
        }
    }

    pub fn set_rate(&mut self, rate: f32) {
        self.rate = rate;
        self.update();
        self.reset();
    }

    pub fn set(&mut self, on: bool, pre_db: f32, gains_db: [f32; 10]) {
        self.on = on;
        self.pre_db = pre_db.clamp(-MAX_DB, MAX_DB);
        self.gains_db = gains_db.map(|g| g.clamp(-MAX_DB, MAX_DB));
        self.update();
    }

    pub fn reset(&mut self) {
        self.state = [[State::default(); 2]; 10];
    }

    /// Filters interleaved stereo in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        if !self.on {
            return;
        }
        let pre = 10f32.powf(self.pre_db / 20.0);
        for fr in buf.chunks_exact_mut(2) {
            for (ch, s) in fr.iter_mut().enumerate() {
                let mut x = *s * pre;
                for (f, st) in self.filters.iter().zip(self.state.iter_mut()) {
                    if !f.active {
                        continue;
                    }
                    let st = &mut st[ch];
                    let y = f.b0 * x + f.b1 * st.x1 + f.b2 * st.x2 - f.a1 * st.y1 - f.a2 * st.y2;
                    st.x2 = st.x1;
                    st.x1 = x;
                    st.y2 = st.y1;
                    st.y1 = y;
                    x = y;
                }
                *s = x.clamp(-1.0, 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone_gain(eq: &mut EqProcessor, freq: f32) -> f32 {
        let rate = 44100.0;
        let n = 44100;
        let mut buf: Vec<f32> = (0..n).flat_map(|i| {
            let s = (i as f32 * freq * std::f32::consts::TAU / rate).sin() * 0.1;
            [s, s]
        }).collect();
        eq.process(&mut buf);
        let tail = &buf[buf.len() / 2..];
        let peak = tail.iter().fold(0f32, |m, s| m.max(s.abs()));
        20.0 * (peak / 0.1).log10()
    }

    #[test]
    fn flat_is_transparent_and_boost_boosts() {
        let mut eq = EqProcessor::new(44100.0);
        eq.set(true, 0.0, [0.0; 10]);
        assert!(tone_gain(&mut eq, 1000.0).abs() < 0.1);
        let mut g = [0.0; 10];
        g[4] = 12.0; // 1 kHz
        eq.set(true, 0.0, g);
        eq.reset();
        let db = tone_gain(&mut eq, 1000.0);
        assert!((db - 12.0).abs() < 1.0, "{db}");
        eq.reset();
        assert!(tone_gain(&mut eq, 60.0).abs() < 1.5);
    }

    #[test]
    fn off_does_nothing() {
        let mut eq = EqProcessor::new(44100.0);
        let mut g = [0.0; 10];
        g[0] = 12.0;
        eq.set(false, 6.0, g);
        let mut b = vec![0.25f32; 8];
        eq.process(&mut b);
        assert!(b.iter().all(|&s| s == 0.25));
    }
}
