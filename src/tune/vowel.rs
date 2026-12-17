// src/tune/vowel.rs
//
// What the grains lose of the vowel and its breath, given back.
//
// A grain is a windowed cycle: laid closer together or further apart, the
// harmonics of the new note come out weaker or stronger than the throat would
// have made them. So the output's harmonics are held against the take's, at
// the same place in the take, and a filter gives back the difference.
//
// - Breath doesn't fall with the number of cycles per second, a tone does. The
//   take is heard through two windows to tell them apart.
// - Below BELOW nothing is touched. The grains make the weaker harmonics there
//   uneven as well as quiet, and lifting them would bring that out.
// - Where no pitch and no throat is moved there is no filter at all.

use super::resynth::{Controls, Mark, TimeMap};
use crate::spectral::fft;
use std::f64::consts::PI;

/// Samples from one filter to the next, and the length of their transforms.
const HOP: usize = 256;
const SIZE: usize = 2048;
/// The longest filter that fits.
const MOST: usize = SIZE - 2 * HOP;
/// Filters to each side whose levels one averages: breath is uneven.
const AROUND: usize = 3;
/// Cycles after which a filter has ended.
const LASTS: f64 = 1.5;
/// Hz.
const BELOW: f64 = 1000.0;

/// Half a cosine, from 1 at 0 to 0 at 1.
fn fall(x: f64) -> f32 {
    (0.5 + 0.5 * (PI * x.clamp(0.0, 1.0)).cos()) as f32
}

/// The level of every harmonic around `p` in a voice of period `len`, in
/// nepers, heard for `half` samples to each side.
fn levels(x: &[f32], p: f64, len: f64, half: f64) -> Vec<f32> {
    let half = half as isize;
    let n = (2 * half as usize + 2).next_power_of_two().max(4096);
    let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mid = p.round() as isize;
    for (k, re) in (-half..=half).zip(&mut re) {
        let v = x.get((mid + k) as usize).copied().unwrap_or(0.0);
        *re = v * fall(k.unsigned_abs() as f64 / (half + 1) as f64);
    }
    fft(&mut re, &mut im, false);
    let power = |f: f64| {
        let i = (f as usize).min(n / 2 - 1);
        let d = (f - i as f64) as f32;
        let e = |i: usize| re[i] * re[i] + im[i] * im[i];
        e(i) * (1.0 - d) + e(i + 1) * d
    };
    (1..=(0.5 * len) as usize)
        .map(|k| {
            // the strongest place within a tenth of the way to the next one
            let near = (-2..=2).map(|d| power((k as f64 + 0.05 * d as f64) * n as f64 / len));
            0.5 * (near.fold(0.0, f32::max) + 1e-14).ln()
        })
        .collect()
}

/// A smooth line through `v`, whose first value belongs to 1 (Catmull-Rom),
/// level beyond its ends.
fn between(v: &[f32], at: f64) -> f32 {
    let Some(last) = v.len().checked_sub(1) else { return 0.0 };
    let at = (at - 1.0).clamp(0.0, last as f64);
    let i = at as usize;
    let d = (at - i as f64) as f32;
    let get = |j: usize| v[j.min(last)];
    let (a, b, c, e) = (get(i.saturating_sub(1)), get(i), get(i + 1), get(i + 2));
    b + 0.5 * d * (c - a + d * (2.0 * a - 5.0 * b + 4.0 * c - e + d * (3.0 * (b - c) + e - a)))
}

/// The spectrum, less 1, of the shortest filter (minimum phase) that raises
/// harmonic n of a voice of period `len` by `lacks[n - 1]` nepers. It is over
/// within LASTS cycles, so that it never rings into what follows the voice.
fn filter(lacks: &[f32], len: f64) -> (Vec<f32>, Vec<f32>) {
    let (mut re, mut im) = (vec![0.0f32; SIZE], vec![0.0f32; SIZE]);
    for k in 0..=SIZE / 2 {
        re[k] = between(lacks, k as f64 * len / SIZE as f64).clamp(-2.8, 2.8);
        re[(SIZE - k) % SIZE] = re[k];
    }
    fft(&mut re, &mut im, true);
    // the cepstrum on one side, without what is finer than the harmonics
    let c: Vec<f32> = (1..((2.0 * len) as usize).min(MOST))
        .map(|q| 2.0 * q as f32 * re[q] * fall(q as f64 / (2.0 * len)))
        .collect();
    let end = LASTS * len;
    let mut h = vec![re[0].exp()];
    for n in 1..(end as usize).min(MOST) {
        let sum: f32 = c.iter().zip(h.iter().rev()).map(|(c, h)| c * h).sum();
        h.push(sum / n as f32);
    }
    re.fill(0.0);
    im.fill(0.0);
    for (n, h) in h.iter().enumerate() {
        re[n] = h * fall(2.0 * n as f64 / end - 1.0);
    }
    re[0] -= 1.0;
    fft(&mut re, &mut im, false);
    (re, im)
}

/// Where one filter stands.
struct Place {
    /// In the take.
    at: f64,
    /// Which voiced run it is in; None between them.
    run: Option<usize>,
    /// The take's own period there.
    len: f64,
    /// How many times higher the voice comes out, and its throat.
    ratio: f64,
    throat: f64,
    gain: f64,
}

impl Place {
    fn moved(&self) -> bool {
        self.ratio != 1.0 || self.throat != 1.0
    }

    /// What each harmonic of the output `y` around `t` lacks, in nepers: the
    /// level the take has at its place, less its own, through the same window.
    fn lacks(&self, take: &[f32], y: &[f32], t: usize) -> Vec<f32> {
        let half = 1.5 * self.len * (1.0 / self.ratio).max(1.0);
        let sung = levels(take, self.at, self.len, half);
        let fewer = levels(take, self.at, self.len, half * self.ratio);
        let more = (self.gain.max(1e-3) / self.ratio).ln() as f32;
        let asked: Vec<f32> = sung.iter().zip(&fewer).map(|(s, f)| 2.0 * f - s + more).collect();
        levels(y, t as f64, self.len / self.ratio, half)
            .iter()
            .zip(1..)
            .map(|(own, n)| between(&asked, n as f64 * self.ratio / self.throat) - own)
            .collect()
    }
}

/// Lay the filters over the grains' output `outs` of the take `take` (one or
/// two channels, and the take's as one).
pub fn give_back(
    outs: &mut [Vec<f32>],
    take: &[f32],
    marks: &[Mark],
    map: &TimeMap,
    ctl: &Controls,
    rate: f64,
) {
    if marks.len() < 2 || outs.is_empty() {
        return;
    }
    let mut n = 0;
    let runs: Vec<Option<usize>> = (0..marks.len())
        .map(|i| {
            n += (marks[i].voiced && (i == 0 || !marks[i - 1].voiced)) as usize;
            marks[i].voiced.then_some(n)
        })
        .collect();
    let end = outs[0].len();
    let places: Vec<Place> = (0..=end.div_ceil(HOP))
        .map(|i| {
            let at = map.to_take((i * HOP).min(end.saturating_sub(1)) as f64);
            let mark = marks.partition_point(|m| m.pos <= at).saturating_sub(1);
            let next = mark.min(marks.len() - 2);
            let throat = (ctl.formant)(at).clamp(0.25, 4.0);
            Place {
                at,
                run: runs[mark],
                len: (marks[next + 1].pos - marks[next].pos).clamp(8.0, 2048.0),
                ratio: runs[mark].map_or(throat, |_| (ctl.ratio)(at).clamp(0.25, 4.0)),
                throat,
                gain: (ctl.gain)(at),
            }
        })
        .collect();
    let around = |i: usize| i.saturating_sub(AROUND)..=(i + AROUND).min(places.len() - 1);
    let mono: Vec<f32> = (0..end)
        .map(|t| outs.iter().map(|c| c[t]).sum::<f32>() / outs.len() as f32)
        .collect();
    let lacks: Vec<Vec<f32>> = (0..places.len())
        .map(|i| match around(i).any(|j| places[j].moved()) {
            true => places[i].lacks(take, &mono, i * HOP),
            false => Vec::new(),
        })
        .collect();
    let dry = outs.to_vec();
    for (i, place) in places.iter().enumerate().filter(|(_, p)| p.moved()) {
        let mut mean = vec![0.0f32; lacks[i].len()];
        let mut share = 0.0;
        for j in around(i).filter(|&j| places[j].run == place.run) {
            let w = 1.0 - i.abs_diff(j) as f32 / (AROUND + 1) as f32;
            mean.truncate(lacks[j].len());
            mean.iter_mut().zip(&lacks[j]).for_each(|(m, l)| *m += w * l);
            share += w;
        }
        mean.iter_mut().for_each(|m| *m /= share);
        let len = place.len / place.ratio;
        let low = ((BELOW * len / rate) as usize).min(mean.len());
        mean[..low].fill(0.0);
        lay(outs, &dry, i * HOP, &filter(&mean, len));
    }
}

/// Add what a filter changes in the 2 * HOP samples around `t`.
fn lay(outs: &mut [Vec<f32>], dry: &[Vec<f32>], t: usize, (hr, hi): &(Vec<f32>, Vec<f32>)) {
    let from = t as isize - HOP as isize;
    let piece = |c: &[f32]| -> Vec<f32> {
        let mut p: Vec<f32> = (0..2 * HOP)
            .map(|k| {
                let v = c.get((from + k as isize) as usize).copied().unwrap_or(0.0);
                v * fall(k.abs_diff(HOP) as f64 / HOP as f64)
            })
            .collect();
        p.resize(SIZE, 0.0);
        p
    };
    for (outs, dry) in outs.chunks_mut(2).zip(dry.chunks(2)) {
        // two real channels at once, as one complex signal
        let mut re = piece(&dry[0]);
        let mut im = dry.get(1).map_or_else(|| vec![0.0; SIZE], |c| piece(c));
        fft(&mut re, &mut im, false);
        for k in 0..SIZE {
            (re[k], im[k]) = (re[k] * hr[k] - im[k] * hi[k], re[k] * hi[k] + im[k] * hr[k]);
        }
        fft(&mut re, &mut im, true);
        for (y, add) in outs.iter_mut().zip([&re, &im]) {
            for (k, add) in add.iter().enumerate() {
                if let Some(y) = y.get_mut((from + k as isize) as usize) {
                    *y += add;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tune::resynth::{marks, render};

    const RATE: f64 = 48000.0;
    const F0: f64 = 200.0;

    /// Half a second of an even voice whose harmonics follow `throat`, dB at Hz.
    fn voice(f0: f64, throat: &dyn Fn(f64) -> f64) -> Vec<f32> {
        (0..24000)
            .map(|i| {
                (1..(8000.0 / f0) as usize)
                    .map(|k| {
                        let f = k as f64 * f0;
                        10f64.powf(throat(f) / 20.0) * (2.0 * PI * f * i as f64 / RATE).cos()
                    })
                    .sum::<f64>() as f32
                    * 0.05
            })
            .collect()
    }

    fn throat(f: f64) -> f64 {
        let hill = |at: f64, wide: f64| (-((f - at) / wide).powi(2)).exp();
        -30.0 + 24.0 * hill(600.0, 250.0) + 18.0 * hill(1500.0, 200.0) + 14.0 * hill(2700.0, 250.0)
    }

    fn moved(x: &[f32], ratio: f64, fill: bool) -> Vec<f32> {
        let m = marks(x, RATE as f32, &|_| F0, &[(0.0, x.len() as f64)]);
        let (one, up) = (|_: f64| 1.0, |_: f64| ratio);
        let ctl = Controls { ratio: &up, formant: &one, gain: &one };
        let map = TimeMap::identity();
        let mut y = render(&[x], &m, &map, x.len(), &ctl);
        if fill {
            give_back(&mut y, x, &m, &map, &ctl, RATE);
        }
        y.remove(0)
    }

    /// How far the harmonics above BELOW are from the throat's, in dB, without
    /// what they all share.
    fn off(y: &[f32], f0: f64) -> f64 {
        let l = levels(y, 12000.0, RATE / f0, 1200.0);
        let d: Vec<f64> = l
            .iter()
            .zip(1..)
            .map(|(l, k)| (k as f64 * f0, *l as f64 * 20.0 / 10f64.ln()))
            .filter(|(f, _)| (1.2 * BELOW..3500.0).contains(f))
            .map(|(f, l)| l - throat(f))
            .collect();
        let mean = d.iter().sum::<f64>() / d.len() as f64;
        d.iter().map(|d| (d - mean).abs()).sum::<f64>() / d.len() as f64
    }

    #[test]
    fn the_vowel_comes_back() {
        let x = voice(F0, &throat);
        for semitones in [-2.0, -1.0, 1.0, 2.0] {
            let ratio = 2f64.powf(semitones / 12.0);
            let (grains, filled) = (moved(&x, ratio, false), moved(&x, ratio, true));
            let (a, b) = (off(&grains, F0 * ratio), off(&filled, F0 * ratio));
            println!("{semitones:+} semitones: {a:.2} dB off, filled {b:.2}");
            assert!(b < 0.7 * a, "{semitones:+} semitones: {a:.2} dB off, filled {b:.2}");
        }
    }

    #[test]
    fn nothing_moved_nothing_touched() {
        let x = voice(F0, &throat);
        assert_eq!(moved(&x, 1.0, true), moved(&x, 1.0, false));
    }
}
