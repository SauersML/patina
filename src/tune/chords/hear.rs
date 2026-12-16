// src/tune/chords/hear.rs
//
// Where the notes of a written chord are in the take.
//
// The song says which notes sound after a strum. Strums are found where the
// spectrum jumps up; after each, one long window gives the peaks, and every
// named note takes those that lie on its partials: its pitch, and its
// stiffness from the way the upper ones run sharp. A note rings on through
// later strums until its own partials drop or it is struck again.

use super::{partial, stroke, Voice};
use crate::spectral::fft;
use std::f64::consts::{PI, TAU};

/// Peaks are looked for up to here, Hz.
const TOP: f64 = 5000.0;
/// A note whose partials rose this much was struck again; one that fell this
/// much was damped (dB).
const RISE: f64 = 3.0;
const FALL: f64 = -14.0;

fn db(x: f64) -> f64 {
    20.0 * (x + 1e-9).log10()
}

fn hz(key: f64) -> f64 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

fn hann(k: f64, n: f64) -> f64 {
    0.5 - 0.5 * (TAU * k / n).cos()
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => f64::NAN,
        n if n % 2 == 1 => v[n / 2],
        n => 0.5 * (v[n / 2 - 1] + v[n / 2]),
    }
}

/// A line through points of weight `w`: its value at x = 0 and its slope,
/// which leans towards `slope` as much as a `lean` share of the weight.
fn line(x: &[f64], y: &[f64], w: &[f64], slope: f64, lean: f64) -> (f64, f64) {
    let sum: f64 = w.iter().sum();
    let mean = |v: &[f64]| v.iter().zip(w).map(|(v, w)| v * w).sum::<f64>() / sum;
    let (mx, my) = (mean(x), mean(y));
    let (mut sxx, mut sxy) = (lean * sum, lean * sum * slope);
    for ((x, y), w) in x.iter().zip(y).zip(w) {
        sxx += w * (x - mx) * (x - mx);
        sxy += w * (x - mx) * (y - my);
    }
    let s = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    (my - s * mx, s)
}

struct Peak {
    f: f64,
    /// how sure it is: dB over the noise, at most 30, plus 3
    worth: f64,
}

/// A note at some key: its pitch, and which peak is which of its partials.
#[derive(Clone)]
struct Guess {
    key: i32,
    score: f64,
    f0: f64,
    b: f64,
    own: Vec<(usize, usize)>,
}

/// f0 and b from partials: (f / h)^2 is a straight line in h^2.
fn pitch(points: &[(usize, f64, f64)], b: f64) -> (f64, f64) {
    let x: Vec<f64> = points.iter().map(|p| (p.0 * p.0) as f64).collect();
    let y: Vec<f64> = points.iter().map(|p| (p.1 / p.0 as f64).powi(2)).collect();
    let w: Vec<f64> = points.iter().map(|p| p.2).collect();
    if points.len() >= 4 && points.iter().any(|p| p.0 >= 5) {
        let (at0, slope) = line(&x, &y, &w, 0.0, 0.0);
        let at0 = at0.max(1.0);
        return (at0.sqrt(), (slope / at0).clamp(0.0, 2e-3));
    }
    let y: Vec<f64> = x.iter().zip(&y).map(|(x, y)| y / (1.0 + b * x)).collect();
    (line(&x, &y, &w, 0.0, 1e9).0.sqrt(), b)
}

struct Ear {
    peaks: Vec<Peak>,
    /// how far a peak may be from where it should be
    near: f64,
}

impl Ear {
    /// `x` at `rate`, about 11 kHz: the window that holds the chord.
    fn new(x: &[f32], rate: f64) -> Ear {
        const N: usize = 32768;
        let n = x.len().min(N);
        let (mut re, mut im) = (vec![0.0f32; N], vec![0.0f32; N]);
        for k in 0..n {
            re[k] = x[k] * hann(k as f64, n as f64) as f32 * 4.0 / n as f32;
        }
        fft(&mut re, &mut im, false);
        let df = rate / N as f64;
        let bins = ((TOP / df) as usize).min(N / 2 - 2) + 2;
        let level: Vec<f64> = (0..bins).map(|k| db(re[k].hypot(im[k]) as f64)).collect();
        let loudest = level.iter().copied().fold(f64::MIN, f64::max);
        // 13 dB over the middle of 120 Hz around, 55 under the loudest
        let half = (60.0 / df) as usize;
        let step = (half / 8).max(1);
        let coarse: Vec<f64> = (0..bins.div_ceil(step))
            .map(|k| {
                let k = k * step;
                median(&mut level[k.saturating_sub(half)..(k + half + 1).min(bins)].to_vec())
            })
            .collect();
        let floor: Vec<f64> = (0..bins)
            .map(|k| (coarse[k / step] + 13.0).max(loudest - 55.0))
            .collect();
        let most = |k: usize, r: f64| {
            let r = (r / df) as usize;
            let around = &level[k.saturating_sub(r)..(k + r + 1).min(bins)];
            around.iter().copied().fold(f64::MIN, f64::max)
        };
        let res = rate / n as f64;
        let mut peaks = Vec::new();
        for k in ((60.0 / df) as usize).max(1)..bins - 1 {
            let (a, b, c) = (level[k - 1], level[k], level[k + 1]);
            if b > a && b >= c && b > floor[k]
                // no side lobe of the window, no skirt of a loud partial
                && b > most(k, 3.0 * res) - 25.0
                && b > most(k, 35.0) - 35.0
            {
                let d = 0.5 * (a - c) / (a - 2.0 * b + c);
                let db = b - 0.25 * (a - c) * d;
                peaks.push(Peak {
                    f: (k as f64 + d) * df,
                    worth: (db - floor[k]).clamp(0.0, 30.0) + 3.0,
                });
            }
        }
        Ear {
            peaks,
            near: 1.2 * res,
        }
    }

    fn nearest(&self, f: f64) -> Option<usize> {
        let k = self.peaks.partition_point(|p| p.f < f);
        let far = |i: &usize| (self.peaks[*i].f - f).abs();
        (k.saturating_sub(1)..(k + 1).min(self.peaks.len()))
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The best note near a key.
    fn note(&self, key: i32) -> Option<Guess> {
        let mut best: Option<Guess> = None;
        for c in 0..10 {
            let (mut f0, mut b) = (hz(key as f64 - 0.45 + 0.1 * c as f64), 1e-4);
            let mut own = Vec::new();
            // from the lowest partials up, the stretch learned on the way
            for top in [2, 3, 5, 7, 9, 12, 16, 22, 30] {
                let share = match top {
                    2 => 0.010,
                    3..=8 => 0.006,
                    _ => 0.004,
                };
                own = (1..=top)
                    .map(|h| (h, partial(f0, b, h)))
                    .take_while(|p| p.1 < TOP - 100.0)
                    .filter_map(|(h, f)| {
                        let i = self.nearest(f)?;
                        ((self.peaks[i].f - f).abs() < self.near.max(share * f)).then_some((h, i))
                    })
                    .collect();
                if own.is_empty() {
                    break;
                }
                let points: Vec<(usize, f64, f64)> = own
                    .iter()
                    .map(|&(h, i)| (h, self.peaks[i].f, h.min(6) as f64 * self.peaks[i].worth))
                    .collect();
                (f0, b) = pitch(&points, b);
            }
            let off = 12.0 * (f0 / hz(key as f64)).log2();
            if own.is_empty() || off.abs() > 0.55 {
                continue;
            }
            let score: f64 = own
                .iter()
                .map(|&(h, i)| self.peaks[i].worth / (1.0 + 0.05 * h as f64))
                .sum();
            if best.as_ref().map_or(true, |b| score > b.score) {
                best = Some(Guess {
                    key,
                    score,
                    f0,
                    b,
                    own,
                });
            }
        }
        best
    }

    /// The named notes. Each one's pitch is measured on the partials that no
    /// other note of the chord lays claim to.
    fn find(&self, keys: &[i32]) -> Vec<Guess> {
        let plain = |key: i32| Guess {
            key,
            score: 0.0,
            f0: hz(key as f64),
            b: 1e-4,
            own: Vec::new(),
        };
        let mut notes: Vec<Guess> = keys
            .iter()
            .map(|&k| self.note(k).unwrap_or(plain(k)))
            .collect();
        let mut claims = vec![0; self.peaks.len()];
        for p in notes.iter().flat_map(|n| &n.own) {
            claims[p.1] += 1;
        }
        for n in &mut notes {
            let mut own: Vec<(usize, f64, f64)> = n
                .own
                .iter()
                .filter(|p| claims[p.1] == 1)
                .map(|&(h, i)| (h, self.peaks[i].f, h.min(8) as f64 * self.peaks[i].worth))
                .collect();
            for _ in 0..3 {
                if own.len() < 2 {
                    break;
                }
                let (f0, b) = pitch(&own, n.b);
                if (f0 / n.f0).log2().abs() < 0.02 {
                    (n.f0, n.b) = (f0, b);
                }
                let (f0, b) = (n.f0, n.b);
                let off = |p: &(usize, f64, f64)| 1200.0 * (p.1 / partial(f0, b, p.0)).log2().abs();
                let limit = (2.5 * median(&mut own.iter().map(off).collect::<Vec<_>>())).max(2.5);
                own.retain(|p| off(p) < limit);
            }
        }
        notes
    }
}

/// The take at about 11 kHz, which holds all that is looked at here.
struct Low {
    x: Vec<f32>,
    rate: f64,
    by: usize,
}

impl Low {
    fn new(x: &[f32], rate: f64) -> Low {
        let by = ((rate / 11_000.0) as usize).max(1);
        // a sinc under a Hann window, its corner a little under half the new rate
        let half = 32 * by as isize;
        let cut = 0.96 / by as f64;
        let tap = |k: isize| {
            let t = k as f64 * cut * PI;
            let sinc = if k == 0 { 1.0 } else { t.sin() / t };
            (cut * sinc * hann((k + half) as f64, (2 * half) as f64)) as f32
        };
        let taps: Vec<f32> = (-half..=half).map(tap).collect();
        let at = |t: isize| usize::try_from(t).ok().and_then(|t| x.get(t)).copied();
        let low = (0..x.len() / by).map(|m| {
            let from = (m * by) as isize - half;
            let part = |(k, c): (usize, &f32)| c * at(from + k as isize).unwrap_or(0.0);
            taps.iter().enumerate().map(part).sum::<f32>()
        });
        Low {
            x: low.collect(),
            rate: rate / by as f64,
            by,
        }
    }

    /// Seconds in samples.
    fn s(&self, t: f64) -> usize {
        (t * self.rate) as usize
    }

    /// Amplitude at `f` Hz under a Hann window from a to b.
    fn level(&self, f: f64, a: usize, b: usize) -> f64 {
        let x = &self.x[a.min(self.x.len())..b.min(self.x.len())];
        let (mut re, mut im, mut sum) = (0.0, 0.0, 1e-9);
        let (w, n) = (TAU * f / self.rate, x.len() as f64);
        for (k, x) in x.iter().enumerate() {
            let v = hann(k as f64 + 1.0, n + 1.0);
            let (s, c) = (w * k as f64).sin_cos();
            re += *x as f64 * v * c;
            im += *x as f64 * v * s;
            sum += v;
        }
        2.0 * re.hypot(im) / sum + 1e-9
    }

    /// How many dB a note's partials rose from the window before `a` to the
    /// one after `b`: the median over those no other note comes near.
    fn rise(&self, n: &Voice, others: &[Voice], a: usize, b: usize, w: usize) -> f64 {
        let near = 1.5 * self.rate / w as f64;
        let all: Vec<f64> = (1..=10)
            .map(|h| n.partial(h))
            .filter(|f| *f < TOP)
            .collect();
        let mut own = all.clone();
        own.retain(|f| clear(*f, others, near));
        let own = if own.len() >= 2 { own } else { all };
        let gap = self.s(0.0045);
        let v: Vec<(f64, f64)> = own
            .iter()
            .map(|&f| {
                (
                    self.level(f, b, b + w),
                    self.level(f, a.saturating_sub(w + gap), a.saturating_sub(gap)),
                )
            })
            .collect();
        // what is in the noise at both ends says nothing
        let top = v.iter().map(|v| v.0.max(v.1)).fold(0.0, f64::max);
        let mut v: Vec<f64> = v
            .iter()
            .filter(|v| v.0.max(v.1) > 0.02 * top)
            .map(|v| db(v.0 / v.1))
            .collect();
        median(&mut v)
    }

    /// The moment between a and b at which a note's own partials rise most.
    fn start(&self, n: &Voice, others: &[Voice], a: usize, b: usize) -> usize {
        let mut own: Vec<f64> = (1..=12)
            .map(|h| n.partial(h))
            .filter(|f| *f < TOP)
            .collect();
        let few = own[..own.len().min(3)].to_vec();
        own.retain(|f| clear(*f, others, 40.0));
        own.truncate(6);
        let own = if own.is_empty() { few } else { own };
        let (half, hop) = (self.s(0.005), self.s(0.001).max(1));
        let mut rise = vec![0.0; (b - a) / hop];
        let floor = self.x[a..b.min(self.x.len())]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        for f in own {
            let e: Vec<f64> = (0..rise.len())
                .map(|k| {
                    let t = a + k * hop;
                    (self.level(f, t.saturating_sub(half), t + half) + 2e-4 * floor as f64).ln()
                })
                .collect();
            for k in 3..e.len() {
                rise[k] += (e[k] - e[k - 3]).max(0.0);
            }
        }
        let k = (0..rise.len()).max_by(|&i, &j| rise[i].total_cmp(&rise[j]).then(j.cmp(&i)));
        (a + k.unwrap_or(0) * hop).saturating_sub(self.s(0.0015))
    }
}

/// Is `f` further than `near` from every partial of every other note?
fn clear(f: f64, others: &[Voice], near: f64) -> bool {
    others
        .iter()
        .all(|o| (1..60).all(|h| (o.partial(h) - f).abs() > near))
}

/// Where the spectrum jumps up, in samples; jumps closer than 60 ms are one
/// strum: (its first, its last).
fn strums(x: &[f32], rate: f64) -> Vec<(usize, usize)> {
    let n = if rate > 60_000.0 { 4096 } else { 2048 };
    let (hop, lag) = (n / 8, 4);
    let loudest = x.iter().fold(1e-9f32, |m, x| m.max(x.abs()));
    let scale = 3000.0 * 8.0 / (n as f32 * loudest);
    let window: Vec<f32> = (0..n).map(|k| hann(k as f64, n as f64) as f32).collect();
    let frames: Vec<Vec<f32>> = (0..x.len() / hop + 1)
        .map(|m| {
            let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
            for (k, w) in window.iter().enumerate() {
                let t = (m * hop + k).checked_sub(n / 2);
                re[k] = w * t.and_then(|t| x.get(t)).copied().unwrap_or(0.0);
            }
            fft(&mut re, &mut im, false);
            (3..n / 4 - 50)
                .map(|k| (scale * re[k].hypot(im[k])).ln_1p())
                .collect()
        })
        .collect();
    let jump: Vec<f64> = (0..frames.len())
        .map(|m| {
            if m < lag {
                return 0.0;
            }
            let (now, then) = (&frames[m][1..], &frames[m - lag]);
            let up = now
                .iter()
                .zip(then.windows(3))
                .map(|(x, r)| (x - r[0].max(r[1]).max(r[2])).max(0.0));
            up.sum::<f32>() as f64 / (then.len() - 2) as f64
        })
        .collect();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (m, &j) in jump.iter().enumerate() {
        let around = |r: usize| &jump[m.saturating_sub(r)..(m + r + 1).min(jump.len())];
        let mean = around(20).iter().sum::<f64>() / around(20).len() as f64;
        if j <= 1.5 * mean + 0.04 || around(4).iter().any(|o| *o > j) {
            continue;
        }
        let t = (m * hop).saturating_sub(lag * hop / 2);
        match out.last_mut() {
            Some(s) if ((t - s.1) as f64) < 0.06 * rate => s.1 = t,
            _ => out.push((t, t)),
        }
    }
    out
}

/// A chord as somebody wrote it down: `keys` (MIDI) are all the notes that
/// sound after a strum, and `at` (seconds) is a moment while they do.
#[derive(Clone, Debug, PartialEq)]
pub struct Chord {
    pub at: f64,
    pub keys: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct Heard {
    /// The written chords' notes, in order of their onsets.
    pub notes: Vec<Voice>,
    /// Where strums begin that nobody wrote down, seconds.
    pub unwritten: Vec<f64>,
    /// Chords written for a strum that a later line writes again: the moments
    /// of both lines. The later one counts.
    pub twice: Vec<(f64, f64)>,
}

/// Find the notes of `chords` in a take. `x`: the mean of its channels.
pub fn hear(x: &[f32], rate: f64, chords: &[Chord]) -> Heard {
    let low = Low::new(x, rate);
    let len = low.x.len();
    let mut strums: Vec<(usize, usize)> = strums(x, rate)
        .iter()
        .map(|s| (s.0 / low.by, s.1 / low.by))
        .collect();
    if strums.first().map_or(true, |s| s.0 > low.s(0.05)) {
        strums.insert(0, (0, 0));
    }
    // the strum that sounds at a chord's moment; one is found 20 ms early or late
    let sounding = |c: &Chord| strums.partition_point(|s| s.0 <= low.s(c.at + 0.02)).max(1) - 1;
    let of_strum: Vec<usize> = chords.iter().map(sounding).collect();
    let others = |notes: &[(i32, Voice)], key: i32| -> Vec<Voice> {
        notes
            .iter()
            .filter(|n| n.0 != key)
            .map(|n| n.1.clone())
            .collect()
    };
    let loudest = low.x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let mut out = Heard::default();
    for (i, strum) in of_strum.iter().enumerate() {
        if let Some(j) = (i + 1..chords.len()).rfind(|&j| of_strum[j] == *strum) {
            out.twice.push((chords[i].at, chords[j].at));
        }
    }
    // (key, note), in samples of `low` until the end
    let mut live: Vec<(i32, Voice)> = Vec::new();
    for (k, &(a, last)) in strums.iter().enumerate() {
        let end = strums.get(k + 1).map_or(len, |s| s.0);
        let from = last + low.s(0.015);
        let n = end.saturating_sub(from + low.s(0.0045)).min(low.s(0.8));
        let x = &low.x[from.min(len)..(from + n).min(len)];
        let power = x.iter().map(|x| x * x).sum::<f32>() / n.max(1) as f32;
        if n < low.s(0.05) || power.sqrt() < 1e-3 * loudest {
            continue;
        }
        let w = n.min(low.s(0.1));
        let chord = of_strum.iter().rposition(|s| *s == k).map(|i| &chords[i]);
        let found = chord.map_or(Vec::new(), |c| Ear::new(x, low.rate).find(&c.keys));
        if chord.is_none() {
            out.unwritten.push(a as f64 / low.rate);
        }
        let mut heard: Vec<(i32, Voice)> = found
            .iter()
            .map(|g| {
                let lowest = (1..=10).map(|h| partial(g.f0, g.b, h)).filter(|f| *f < TOP);
                let power: f64 = lowest.map(|f| low.level(f, from, from + w).powi(2)).sum();
                let voice = Voice {
                    on: a,
                    off: len,
                    f0: g.f0,
                    b: g.b,
                    level_db: 10.0 * (0.5 * power).log10(),
                };
                (g.key, voice)
            })
            .collect();
        // which of the notes that sounded ring on
        let mut keep: Vec<(i32, Voice)> = Vec::new();
        for (key, v) in &live {
            let again = heard.iter().any(|h| h.0 == *key);
            let near = [others(&heard, *key), others(&live, *key)].concat();
            let rise = low.rise(v, &near, a, from, w);
            if (FALL..=RISE).contains(&rise) && (again || chord.is_none()) {
                keep.push((*key, v.clone()));
            } else {
                let off = a + low.s(0.02);
                out.notes.push(Voice { off, ..v.clone() });
            }
        }
        heard.retain(|h| keep.iter().all(|v| v.0 != h.0));
        // and when each of the new ones was struck
        if a > 0 {
            let on = |(key, v): &(i32, Voice)| {
                let near = [others(&heard, *key), others(&keep, *key)].concat();
                low.start(v, &near, a.saturating_sub(low.s(0.014)), last + low.s(0.02))
            };
            let on: Vec<usize> = heard.iter().map(on).collect();
            heard.iter_mut().zip(on).for_each(|(v, on)| v.1.on = on);
        }
        live = [keep, heard].concat();
    }
    out.notes.extend(live.into_iter().map(|v| v.1));
    stroke::settle(&low.x, low.rate, &mut out.notes);
    for v in &mut out.notes {
        v.on *= low.by;
        v.off = if v.off >= len {
            x.len()
        } else {
            v.off * low.by
        };
    }
    out.notes
        .sort_by(|a, b| a.on.cmp(&b.on).then(a.f0.total_cmp(&b.f0)));
    out
}
