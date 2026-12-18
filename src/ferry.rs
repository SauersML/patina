// src/ferry.rs
//
// An engine on an output that runs at another sample rate. A song that moves
// from the speakers to the headphones keeps its engine, and with it its place
// and every note that rings; what the engine plays is read again at the
// output's rate, through a windowed sinc. At equal rates there is no ferry.

use crate::sampler::bessel_i0;

/// How far the sinc reaches to each side, in frames of the slower rate.
const REACH: usize = 32;
/// Table entries per such frame. Between two of them it's a straight line.
const FINE: usize = 512;
/// Kaiser window, 90 dB down.
const BETA: f32 = 9.0;
/// Where the treble ends, of the slower rate's half: flat up to 19 kHz between
/// 44.1 and 48 kHz, and what would fold back stays above 21 kHz.
const EDGE: f64 = 0.955;

pub struct Ferry {
    /// Engine frames per output frame, and the place between two of them.
    step: f64,
    at: f64,
    /// The last frames of the engine, twice in a row: so they always lie in
    /// one piece, the oldest at `next`.
    past: Vec<(f32, f32)>,
    next: usize,
    /// One side of the windowed sinc, and its entries per engine frame.
    sinc: Vec<f32>,
    fine: f32,
}

impl Ferry {
    /// None at equal rates. (Allocates; not for the audio thread.)
    pub fn new(engine: f32, output: f32) -> Option<Ferry> {
        if engine == output {
            return None;
        }
        let step = engine as f64 / output as f64;
        let wide = step.max(1.0);
        let edge = EDGE / wide;
        let fine = FINE as f64 / wide;
        let entry = |i: usize| {
            let x = (i as f64 / fine) * std::f64::consts::PI;
            let sinc = if i == 0 { edge } else { (edge * x).sin() / x };
            let t = (i as f32 / (REACH * FINE) as f32).min(1.0);
            sinc as f32 * bessel_i0(BETA * (1.0 - t * t).sqrt()) / bessel_i0(BETA)
        };
        let frames = 2 * (REACH as f64 * wide).ceil() as usize;
        Some(Ferry {
            step,
            at: 0.0,
            past: vec![(0.0, 0.0); 2 * frames],
            next: 0,
            sinc: (0..=REACH * FINE).map(entry).chain([0.0, 0.0]).collect(),
            fine: fine as f32,
        })
    }

    /// The output's next frame; asks the engine for as many as it takes.
    #[inline]
    pub fn next(&mut self, mut engine: impl FnMut() -> (f32, f32)) -> (f32, f32) {
        let frames = self.past.len() / 2;
        let middle = (frames / 2 - 1) as f32 + self.at as f32;
        let (mut left, mut right) = (0.0, 0.0);
        for (i, &(l, r)) in self.past[self.next..self.next + frames].iter().enumerate() {
            let x = ((i as f32 - middle).abs() * self.fine).min((REACH * FINE) as f32);
            let (entry, rest) = (x as usize, x.fract());
            let weight = self.sinc[entry] + rest * (self.sinc[entry + 1] - self.sinc[entry]);
            left += weight * l;
            right += weight * r;
        }
        self.at += self.step;
        while self.at >= 1.0 {
            self.at -= 1.0;
            let frame = engine();
            self.past[self.next] = frame;
            self.past[self.next + frames] = frame;
            self.next = (self.next + 1) % frames;
        }
        (left, right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sine on the ferry against the same sine at the output's rate:
    /// how loud the tone arrives and how loud everything else is, in dB. And
    /// how many frames the engine was asked for in a second.
    fn cross(engine: f32, output: f32, hz: f64) -> (f64, f64, usize) {
        let mut ferry = Ferry::new(engine, output).unwrap();
        let late = (ferry.past.len() / 4 + 1) as f64;
        let mut asked = 0;
        let (mut tone, mut rest) = (0.0, 0.0);
        let turn = |frame: f64| (std::f64::consts::TAU * hz * frame / engine as f64).sin();
        for m in 0..output as usize {
            let (left, right) = ferry.next(|| {
                asked += 1;
                let x = turn((asked - 1) as f64) as f32;
                (x, -x)
            });
            assert_eq!(left, -right);
            if m > 2000 {
                let ideal = turn(m as f64 * engine as f64 / output as f64 - late);
                tone += ideal * ideal;
                rest += (left as f64 - ideal) * (left as f64 - ideal);
            }
        }
        (10.0 * tone.log10(), 10.0 * rest.log10(), asked)
    }

    #[test]
    fn equal_rates_need_no_ferry() {
        assert!(Ferry::new(48_000.0, 48_000.0).is_none());
    }

    #[test]
    fn a_tone_crosses_unchanged_in_tune_and_in_time() {
        for (engine, output) in [(44_100.0, 48_000.0), (48_000.0, 44_100.0), (48_000.0, 96_000.0), (96_000.0, 44_100.0)] {
            for hz in [60.0, 1_000.0, 9_000.0, 18_000.0] {
                let (tone, rest, asked) = cross(engine, output, hz);
                assert!(rest < tone - 75.0, "{hz} Hz from {engine} to {output}: {:.1} dB", rest - tone);
                assert!((asked as i64 - engine as i64).abs() <= 1, "{asked} frames in a second at {engine}");
            }
        }
    }

    /// What the slower output has no room for is taken out, not folded back.
    #[test]
    fn nothing_folds_back() {
        for (engine, output, hz) in [(48_000.0, 44_100.0, 23_400.0), (48_000.0, 16_000.0, 12_000.0)] {
            let mut ferry = Ferry::new(engine, output).unwrap();
            let (mut n, mut loudest) = (0.0, 0.0f32);
            for m in 0..20_000 {
                let (left, _) = ferry.next(|| {
                    n += 1.0;
                    let x = (std::f64::consts::TAU * hz * n / engine as f64).sin() as f32;
                    (x, x)
                });
                if m > 2_000 {
                    loudest = loudest.max(left.abs());
                }
            }
            assert!(loudest < 3e-4, "{hz} Hz from {engine} to {output}: {loudest}");
        }
    }
}
