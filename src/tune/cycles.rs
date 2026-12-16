// src/tune/cycles.rs
//
// A sung run, taken apart cycle by cycle and sung again.
//
// The tone. Each glottal cycle is read as its harmonics: a two-cycle Hann
// window on the voice's own phase (which runs through the marks), so every
// harmonic falls on a zero of the others' and vibrato does not blur them.
// What the cycles miss of the run is read again and added, twice, which
// keeps quick changes from one cycle to the next. A new pitch reads new
// harmonics from the same throat: levels on a straight line between the
// sung ones in decibels, phases as the minimum phase of those levels plus
// what the voice adds to it (as in shape-invariant sinusoidal models,
// Quatieri and McAulay 1992). Between cycles the picture turns smoothly,
// so a held note is slowed down and never loops.
//
// The air is what is no tone: breath, and everything outside the runs. It
// is never moved in pitch. A harmonic whose trembling is as wild from one
// cycle to the next as it is around its mean over eleven cycles is air
// too. That part is taken out of the tone where cycles are repeated or
// skipped, because breath that repeats once a cycle is heard as a buzz.
//
// Tone and air add up to the take, so where nothing is asked, nothing
// changes.

use super::resynth::{read, Controls, TimeMap};
use crate::spectral::{fft, FFT_MAX};
use std::f32::consts::PI;

/// Bins of the spectrum a throat is drawn on.
const THROAT: usize = 2048;
/// Cycles on either side over which a harmonic's mean is taken.
const FAR: usize = 5;
/// For white noise read this way: its squared distance from that mean, over
/// its squared second difference from cycle to cycle.
const NOISE: f32 = 0.1335;
/// Below this breath stays with the tone (Hz).
const AIR_FROM: f64 = 300.0;

/// One cycle's harmonics, `[re, im]`; the first entry is harmonic 1.
type Cycle = Vec<[f32; 2]>;

/// The stretch of a take under one row of marks.
pub struct Run {
    /// Take samples, one mark a cycle, on the pulse.
    marks: Vec<f64>,
    /// The phase in cycles at every sample from `from` on.
    from: usize,
    phase: Vec<f64>,
}

/// A stretch of sound and the sample it starts at.
pub struct Stretch {
    pub at: usize,
    pub y: Vec<f32>,
}

/// From 0 at 0 up to 1 at 1 and down to 0 at 2.
fn fade(x: f32) -> f32 {
    0.5 - 0.5 * (PI * x).cos()
}

/// The straight line through `v` at `x`, flat beyond the ends.
fn between(v: &[f32], x: f32) -> f32 {
    let x = x.clamp(0.0, (v.len() - 1) as f32);
    let i = x as usize;
    v[i] + (x - i as f32) * (v[(i + 1).min(v.len() - 1)] - v[i])
}

fn level(c: [f32; 2]) -> f32 {
    (c[0] * c[0] + c[1] * c[1]).sqrt()
}

/// Move a run's marks together onto the pulse, where the phases of the
/// harmonics are simplest. They may sit anywhere in their cycles, all at
/// the same place.
pub fn onto_the_pulse(x: &[f32], marks: &mut [f64], rate: f32) {
    let n = marks.len();
    if n < 4 {
        return;
    }
    let run = Run::through(marks.to_vec(), x.len());
    let early = run.pulse(&run.listen(x, 0, run.table()), rate);
    for m in 0..n {
        let (a, b) = (m.saturating_sub(4), (m + 4).min(n - 1));
        let period = (run.marks[b] - run.marks[a]) / (b - a) as f64;
        marks[m] = (run.marks[m] - early * period).clamp(0.0, (x.len() - 1) as f64);
        if m > 0 {
            marks[m] = marks[m].max(marks[m - 1] + 1.0);
        }
    }
}

impl Run {
    /// The phase through the marks: a cubic with the slope of the parabola
    /// through each mark and its neighbours, straight on beyond the ends.
    /// Needs two marks or more, in a take of `len` samples.
    pub fn through(marks: Vec<f64>, len: usize) -> Run {
        let n = marks.len();
        let gap = |i: usize| (marks[i + 1] - marks[i]).max(1.0);
        let slope: Vec<f64> = (0..n)
            .map(|i| match i {
                0 => 1.0 / gap(0),
                i if i == n - 1 => 1.0 / gap(n - 2),
                i => (gap(i - 1) / gap(i) + gap(i) / gap(i - 1)) / (gap(i - 1) + gap(i)),
            })
            .collect();
        let from = (marks[0] - 1.5 * gap(0)).max(0.0) as usize;
        let to = ((marks[n - 1] + 1.5 * gap(n - 2)) as usize + 2).min(len);
        let mut i = 0;
        let phase = (from..to)
            .map(|t| {
                let t = t as f64;
                while i + 2 < n && t >= marks[i + 1] {
                    i += 1;
                }
                if t < marks[0] {
                    return (t - marks[0]) * slope[0];
                }
                if t > marks[n - 1] {
                    return (n - 1) as f64 + (t - marks[n - 1]) * slope[n - 1];
                }
                let h = gap(i);
                let u = (t - marks[i]) / h;
                let (a, b) = (slope[i] * h, slope[i + 1] * h);
                i as f64 + u * (a + u * (3.0 - 2.0 * a - b + u * (a + b - 2.0)))
            })
            .collect();
        Run { marks, from, phase }
    }

    fn period(&self, m: usize) -> f64 {
        let n = self.marks.len();
        let (a, b) = (m.saturating_sub(1), (m + 1).min(n - 1));
        ((self.marks[b] - self.marks[a]) / (b - a) as f64).max(2.0)
    }

    fn phase_at(&self, take: f64) -> f64 {
        let x = (take - self.from as f64).clamp(0.0, (self.phase.len() - 1) as f64);
        let i = (x as usize).min(self.phase.len() - 2);
        self.phase[i] + (x - i as f64) * (self.phase[i + 1] - self.phase[i])
    }

    /// Points in one drawn cycle: eight or more to the highest harmonic's own.
    fn table(&self) -> usize {
        let longest = (0..self.marks.len()).map(|m| self.period(m)).fold(0.0, f64::max);
        ((4.0 * longest) as usize).next_power_of_two().clamp(256, 16384)
    }

    /// Every cycle's harmonics in `x`, which starts at take sample `x0`. The
    /// two cycles under a mark's window are read at `p` points each and
    /// folded onto one.
    fn listen(&self, x: &[f32], x0: usize, p: usize) -> Vec<Cycle> {
        let mut at = 0;
        // the sample where the phase is `want` (asked in rising order)
        let place = |at: &mut usize, want: f64| -> f64 {
            while *at + 2 < self.phase.len() && self.phase[*at + 1] < want {
                *at += 1;
            }
            let (a, b) = (self.phase[*at], self.phase[*at + 1]);
            (self.from + *at) as f64 - x0 as f64 + (want - a) / (b - a).max(1e-9)
        };
        let (mut re, mut im) = (vec![0.0f32; p], vec![0.0f32; p]);
        let window: Vec<f32> = (0..2 * p).map(|k| fade(k as f32 / p as f32)).collect();
        (0..self.marks.len())
            .map(|m| {
                let mut i = at;
                for k in 0..2 * p {
                    let u = k as f64 / p as f64 - 1.0;
                    let v = window[k] * read(x, place(&mut i, m as f64 + u));
                    if k < p {
                        re[k] = v;
                    } else {
                        re[k - p] += v;
                        if k == p {
                            at = i; // the next mark's window starts here
                        }
                    }
                }
                im.fill(0.0);
                fft(&mut re, &mut im, false);
                let top = ((self.period(m) / 2.0) as usize).min(p / 2 - 1);
                let g = 2.0 / p as f32;
                (1..=top).map(|k| [g * re[k], g * im[k]]).collect()
            })
            .collect()
    }

    /// How early the pulse comes in its cycle (in cycles, -0.5 to 0.5): the
    /// delay that brings the run's harmonics under 4 kHz closest to minimum
    /// phase.
    fn pulse(&self, cycles: &[Cycle], rate: f32) -> f64 {
        const P: usize = 512;
        let mut sum = vec![0.0f32; P];
        for (m, c) in cycles.iter().enumerate() {
            let f0 = (1.0 / self.period(m)) as f32;
            let throat = Throat::new(c, f0);
            let (mut re, mut im) = (vec![0.0f32; P], vec![0.0f32; P]);
            let top = ((4000.0 / rate / f0) as usize).min(c.len()).min(P / 2 - 1);
            let mut all = 1e-9;
            for k in 1..=top {
                let w = level(c[k - 1]).sqrt();
                re[k] = w * throat.own[k - 1][0];
                im[k] = w * throat.own[k - 1][1];
                all += w;
            }
            fft(&mut re, &mut im, false);
            for (s, r) in sum.iter_mut().zip(&re) {
                *s += r / all;
            }
        }
        let best = (0..P).max_by(|&a, &b| sum[a].abs().total_cmp(&sum[b].abs())).unwrap_or(0);
        let e = best as f64 / P as f64;
        if e >= 0.5 {
            e - 1.0
        } else {
            e
        }
    }

    /// One drawn cycle per mark, ready to be read at any phase.
    fn draw(cycles: &[Cycle], p: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(cycles.len() * p);
        let (mut re, mut im) = (vec![0.0f32; p], vec![0.0f32; p]);
        let half = 0.5 * p as f32;
        for c in cycles {
            re.fill(0.0);
            im.fill(0.0);
            for (k, h) in (1..p / 2).zip(c) {
                (re[k], im[k]) = (half * h[0], half * h[1]);
                (re[p - k], im[p - k]) = (re[k], -im[k]);
            }
            fft(&mut re, &mut im, true);
            out.extend_from_slice(&re);
        }
        out
    }

    /// The drawn cycles at `place` (in marks) and `phase` (in cycles).
    fn tone(drawn: &[f32], p: usize, place: f64, phase: f64) -> f32 {
        let last = drawn.len() / p - 1;
        let m = (place.max(0.0) as usize).min(last - 1);
        let new = fade((place - m as f64).clamp(0.0, 1.0) as f32);
        let x = (phase - phase.floor()) * p as f64;
        let (i, f) = (x as usize, x.fract() as f32);
        let at = |m: usize| {
            let c = &drawn[m * p..(m + 1) * p];
            let g = |j: usize| c[(i + j + p - 1) & (p - 1)];
            let (a, b, c, d) = (g(0), g(1), g(2), g(3));
            // cubic through four points
            b + 0.5 * f * (c - a + f * (2.0 * a - 5.0 * b + 4.0 * c - d + f * (3.0 * (b - c) + d - a)))
        };
        (1.0 - new) * at(m) + new * at(m + 1)
    }

    fn inside(&self) -> std::ops::Range<usize> {
        self.marks[0].ceil() as usize..self.marks[self.marks.len() - 1].ceil() as usize
    }

    /// The tone as it was sung, to be taken out of the take, and the tone as
    /// it is asked for, in output samples.
    pub fn sing(&self, x: &[f32], rate: f32, map: &TimeMap, out_len: usize, ctl: &Controls) -> (Stretch, Stretch) {
        let p = self.table();
        let inside = self.inside();
        let as_sung = |cycles: &[Cycle]| -> Vec<f32> {
            let drawn = Run::draw(cycles, p);
            inside
                .clone()
                .map(|t| {
                    let ph = self.phase[t - self.from];
                    Run::tone(&drawn, p, ph, ph)
                })
                .collect()
        };
        let mut cycles = self.listen(x, 0, p);
        for _ in 0..2 {
            let mut missed = as_sung(&cycles);
            for (y, x) in missed.iter_mut().zip(&x[inside.clone()]) {
                *y = x - *y;
            }
            for (c, d) in cycles.iter_mut().zip(self.listen(&missed, inside.start, p)) {
                for (a, b) in c.iter_mut().zip(d) {
                    *a = [a[0] + b[0], a[1] + b[1]];
                }
            }
        }
        let ratio: Vec<f64> = self.marks.iter().map(|&t| (ctl.ratio)(t).clamp(0.25, 4.0)).collect();
        // how far the cycles' own rate is from the one asked for, in cents
        let odd: Vec<f32> = (self.marks.iter().zip(&ratio))
            .map(|(&t, r)| {
                let o = map.to_out(t);
                let slope = (map.to_take(o + 1.0) - map.to_take(o)).max(1e-6);
                (1200.0 * (r / slope).log2().abs()) as f32
            })
            .collect();
        self.let_air_out(&mut cycles, &odd, rate);
        // the tone grows out of nothing and ends in nothing
        let last = cycles.len() - 1;
        for m in [0, last] {
            cycles[m].iter_mut().for_each(|h| *h = [0.0; 2]);
        }
        let sung = Stretch {
            at: inside.start,
            y: as_sung(&cycles),
        };
        for (m, c) in cycles.iter_mut().enumerate() {
            let formant = (ctl.formant)(self.marks[m]).clamp(0.25, 4.0);
            if ratio[m] != 1.0 || formant != 1.0 {
                let f0 = (1.0 / self.period(m)) as f32;
                *c = Throat::new(c, f0).sing(ratio[m] as f32, formant as f32);
            }
        }
        // lower notes have more harmonics
        let most = cycles.iter().map(|c| c.len()).max().unwrap_or(0);
        let p = p.max((8 * most).next_power_of_two()).min(FFT_MAX);
        let drawn = Run::draw(&cycles, p);
        let a = map.to_out(self.marks[0]).ceil().max(0.0) as usize;
        let b = (map.to_out(self.marks[last]).ceil().max(0.0) as usize).min(out_len).max(a);
        let mut take = map.to_take(a as f64);
        let mut place = self.phase_at(take);
        let mut phase = place;
        let y = (a..b)
            .map(|n| {
                let y = Run::tone(&drawn, p, place, phase);
                let next = map.to_take((n + 1) as f64);
                let ahead = self.phase_at(next);
                phase += (ahead - place) * (ctl.ratio)(take).clamp(0.25, 4.0) / (next - take).max(1e-6);
                (take, place) = (next, ahead);
                y
            })
            .collect();
        (sung, Stretch { at: a, y })
    }

    /// Replace each harmonic by its mean over the cycles around it as far as
    /// its trembling is noise, and as far as cycles repeat (`odd`, cents).
    fn let_air_out(&self, cycles: &mut [Cycle], odd: &[f32], rate: f32) {
        let share: Vec<f32> = odd.iter().map(|c| ((c - 50.0) / 250.0).clamp(0.0, 1.0)).collect();
        if share.iter().all(|&s| s == 0.0) {
            return;
        }
        let n = cycles.len();
        let wide = cycles.iter().map(|c| c.len()).max().unwrap_or(0);
        let at = |m: usize, k: usize| cycles[m].get(k).copied().unwrap_or([0.0; 2]);
        let mut mean = vec![[0.0f32; 2]; n * wide];
        let mut step = vec![0.0f32; n * wide];
        let mut away = vec![0.0f32; n * wide];
        for m in 0..n {
            let (a, b) = (m.saturating_sub(FAR), (m + FAR).min(n - 1));
            let mid = m.clamp(1, n - 2);
            for k in 0..wide {
                let (mut s, mut all) = ([0.0f32; 2], 0.0);
                for j in a..=b {
                    let w = (FAR + 1 - j.abs_diff(m)) as f32;
                    let c = at(j, k);
                    s = [s[0] + w * c[0], s[1] + w * c[1]];
                    all += w;
                }
                s = [s[0] / all, s[1] / all];
                let (c, l, o, r) = (at(m, k), at(mid - 1, k), at(mid, k), at(mid + 1, k));
                let i = m * wide + k;
                mean[i] = s;
                away[i] = (c[0] - s[0]).powi(2) + (c[1] - s[1]).powi(2);
                step[i] = (l[0] - 2.0 * o[0] + r[0]).powi(2) + (l[1] - 2.0 * o[1] + r[1]).powi(2);
            }
        }
        blur(&mut step, wide);
        blur(&mut away, wide);
        for m in 0..n {
            let f0 = rate as f64 / self.period(m);
            for (k, c) in cycles[m].iter_mut().enumerate() {
                let i = m * wide + k;
                let noise = (NOISE * step[i] / away[i].max(1e-20)).min(1.0).powi(2);
                let high = (((k + 1) as f64 * f0 - AIR_FROM) / 800.0).clamp(0.0, 1.0) as f32;
                let g = share[m] * noise * high;
                *c = [c[0] + g * (mean[i][0] - c[0]), c[1] + g * (mean[i][1] - c[1])];
            }
        }
    }
}

/// Smooth a table of rows over about seven rows and three columns.
fn blur(v: &mut [f32], wide: usize) {
    fn along(v: &mut [f32], from: usize, stride: usize, n: usize, reach: usize) {
        let old: Vec<f32> = (0..n).map(|i| v[from + i * stride]).collect();
        for i in 0..n {
            let (mut s, mut all) = (0.0, 0.0);
            for j in i.saturating_sub(reach)..=(i + reach).min(n - 1) {
                let w = (reach + 1 - i.abs_diff(j)) as f32;
                s += w * old[j];
                all += w;
            }
            v[from + i * stride] = s / all;
        }
    }
    let rows = v.len() / wide.max(1);
    for k in 0..wide {
        along(v, k, wide, rows, 6);
    }
    for m in 0..rows {
        along(v, m * wide, 1, wide, 3);
    }
}

/// The shape a cycle's harmonics are cut from.
struct Throat {
    f0: f32,
    /// Each harmonic's level, natural log.
    log: Vec<f32>,
    /// The minimum phase that goes with the line through them, on THROAT / 2
    /// + 1 bins up to half the sample rate.
    phase: Vec<f32>,
    /// What each harmonic's phase has beyond that, as a unit vector.
    own: Vec<[f32; 2]>,
}

impl Throat {
    /// `f0` in cycles per sample.
    fn new(c: &[[f32; 2]], f0: f32) -> Throat {
        let half = THROAT / 2;
        let log: Vec<f32> = c.iter().map(|&h| level(h).max(1e-7).ln()).collect();
        // minimum phase: fold the cepstrum of the levels onto positive time
        let line: Vec<f32> = (0..=half)
            .map(|b| between(&log, b as f32 / THROAT as f32 / f0 - 1.0))
            .collect();
        let mut re: Vec<f32> = (0..THROAT).map(|b| line[b.min(THROAT - b)]).collect();
        let mut im = vec![0.0f32; THROAT];
        fft(&mut re, &mut im, true);
        im.fill(0.0);
        for q in 1..half {
            re[q] *= 2.0;
            re[THROAT - q] = 0.0;
        }
        fft(&mut re, &mut im, false);
        im.truncate(half + 1);
        let mut t = Throat {
            f0,
            log,
            phase: im,
            own: Vec::new(),
        };
        t.own = (1..).zip(c).map(|(k, &h)| {
            let (s, co) = between(&t.phase, k as f32 * f0 * THROAT as f32).sin_cos();
            let l = level(h).max(1e-12);
            [(h[0] * co + h[1] * s) / l, (h[1] * co - h[0] * s) / l]
        }).collect();
        t
    }

    /// The harmonics of a note `ratio` times as high from this throat, made
    /// `formant` times as short. As loud as before: fewer harmonics are each
    /// a little stronger.
    fn sing(&self, ratio: f32, formant: f32) -> Cycle {
        let n = self.own.len();
        let f1 = self.f0 * ratio;
        let top = (((n as f32 + 0.5) * self.f0 * formant).min(0.49) / f1) as usize;
        let gain = ratio.sqrt();
        (1..=top)
            .map(|j| {
                let f = j as f32 * f1 / formant;
                let x = (f / self.f0 - 1.0).clamp(0.0, (n - 1) as f32);
                let i = x as usize;
                let (a, b, w) = (self.own[i], self.own[(i + 1).min(n - 1)], x - i as f32);
                let own = [a[0] + w * (b[0] - a[0]), a[1] + w * (b[1] - a[1])];
                let l = gain * between(&self.log, x).exp() / level(own).max(1e-6);
                let (s, co) = between(&self.phase, f * THROAT as f32).sin_cos();
                [l * (own[0] * co - own[1] * s), l * (own[0] * s + own[1] * co)]
            })
            .collect()
    }
}

/// The air by the clock: copied sample for sample while the clock keeps the
/// take's time, and in 5 ms pieces where it does not. Two pieces that fade
/// into each other keep their level, however alike or strange they are.
pub fn breathe(air: &[f32], rate: f32, map: &TimeMap, out_len: usize, ctl: &Controls) -> Vec<f32> {
    let hop = ((0.005 * rate) as usize).max(16);
    // where the piece around output sample `o` is read, and how fast
    let piece = |o: usize| {
        let take = map.to_take(o as f64).round();
        (take, (ctl.formant)(take).clamp(0.25, 4.0))
    };
    let fill = |o: usize, (take, k): (f64, f64), from: usize, out: &mut [f32]| {
        for (i, v) in out.iter_mut().enumerate() {
            *v = read(air, take + ((from + i) as f64 - o as f64) * k);
        }
    };
    let mut y = vec![0.0f32; out_len];
    let (mut a, mut b) = (vec![0.0f32; hop], vec![0.0f32; hop]);
    for (c, out) in y.chunks_mut(hop).enumerate() {
        let (o, n) = (c * hop, out.len());
        let (old, new) = (piece(o), piece(o + hop));
        fill(o, old, o, &mut a[..n]);
        if old.1 == new.1 && new.0 - old.0 == hop as f64 * old.1 {
            out.copy_from_slice(&a[..n]);
            continue;
        }
        fill(o + hop, new, o, &mut b[..n]);
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        let alike = dot(&a[..n], &b[..n]) / (dot(&a[..n], &a[..n]) * dot(&b[..n], &b[..n])).sqrt().max(1e-20);
        for i in 0..n {
            let w = fade((i as f32 + 0.5) / hop as f32);
            let v = 1.0 - w;
            let level = (v * v + w * w + 2.0 * alike.clamp(0.0, 1.0) * v * w).sqrt();
            out[i] = (v * a[i] + w * b[i]) / level;
        }
    }
    y
}
