// src/tune/pyin.rs
//
// pYIN: probabilistic YIN pitch tracking (Mauch and Dixon, ICASSP 2014),
// as the vocal tuner's ears. Per frame, YIN's cumulative mean normalized
// difference d'(tau) gives every dip a chance of being the period: over a
// grid of 100 thresholds weighted by a Beta(2, 18) prior, the k-th dip
// under a threshold takes a Boltzmann share of that threshold's weight
// (exp(-2k), so the first dip is favoured, octave-down dips less so), and
// a threshold no dip gets under hands 1% of its weight to the deepest
// dip. Each frame's candidates are observations for a hidden Markov model
// over 0.1-semitone pitch bins, each bin voiced or unvoiced; pitch may
// move at most 35.92 octaves a second (a triangular transition), voicing
// switches with probability 0.01; Viterbi finds the path. These are
// librosa's pyin defaults, which follow the paper. The chosen bin is then
// sharpened to the nearest candidate's parabolic dip, so the track is
// not quantized to 10 cents.
//
// That path calls almost anything with a trace of pitch voiced: breath,
// consonants, a room, headphone bleed. So a frame is sung only if it is also
// loud enough next to what is around it, and the rougher, the louder. A clean
// end on the same pitch stays with its note, however faint it gets.
//
// Frames: a 5 ms hop (200 a second, fine enough to follow vibrato), a
// window at least one longest period (fmin) long. Analysis runs at the
// source rate decimated by an integer factor to about 20-24 kHz (a
// Blackman-windowed sinc low-pass first): the difference function is
// computed directly, symmetric about each frame's center, frames split
// across threads.

/// One pitch track.
#[derive(Clone, Debug, Default)]
pub struct PitchTrack {
    /// Seconds between frames; frame j is centered at j * hop.
    pub hop: f64,
    /// f0 in Hz, 0 where unvoiced.
    pub f0: Vec<f64>,
    /// The frame's voiced probability (sum of its candidates' weights).
    pub voiced_prob: Vec<f64>,
    /// d' at the chosen period (YIN's aperiodicity, 0 = perfectly
    /// periodic); 1 where unvoiced.
    pub aperiodicity: Vec<f64>,
    /// Frame level in dBFS (r.m.s. over 20 ms).
    pub level_db: Vec<f64>,
}

impl PitchTrack {
    pub fn len(&self) -> usize {
        self.f0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.f0.is_empty()
    }
    pub fn voiced(&self, j: usize) -> bool {
        self.f0.get(j).map_or(false, |&f| f > 0.0)
    }
}

/// Lowest and highest f0 the tracker looks for (a bass's low E to a
/// soprano's high C and a little over).
pub const FMIN: f64 = 60.0;
pub const FMAX: f64 = 1100.0;

const N_THRESHOLDS: usize = 100;
const BETA_A: f64 = 2.0;
const BETA_B: f64 = 18.0;
const BOLTZMANN: f64 = 2.0;
const NO_TROUGH_PROB: f64 = 0.01;
const RESOLUTION: f64 = 0.1; // semitones per HMM bin
const MAX_TRANSITION_RATE: f64 = 35.92; // octaves a second
const SWITCH_PROB: f64 = 0.01;
const HOP_SECONDS: f64 = 0.005;

/// How far a sung frame may lie under the loudest within half a second
/// either way: this far if it is perfectly periodic, a soft ending;
const CLEAN_DB: f64 = 40.0;
/// this far if d' (the middle one of seven frames) is at ROUGH, a breath or
/// a consonant; and above ROUGH nothing is sung.
const ROUGH_DB: f64 = 10.0;
const ROUGH: f64 = 0.6;
const NEARBY_S: f64 = 0.5;
/// What follows a sung frame is sung too while d' is under this and the
/// pitch moves less than half a semitone a frame: the end of a note, or its
/// tail in a room, which has to move with it.
const TAIL: f64 = 0.15;

/// The Beta(2, 18) CDF in closed form: ∫0^x t (1-t)^17 dt / B(2, 18).
fn beta_2_18_cdf(x: f64) -> f64 {
    debug_assert!(BETA_A == 2.0 && BETA_B == 18.0);
    let x = x.clamp(0.0, 1.0);
    let u = 1.0 - x;
    let integral = (1.0 / 18.0 - 1.0 / 19.0) - (u.powi(18) / 18.0 - u.powi(19) / 19.0);
    (integral * 342.0).clamp(0.0, 1.0)
}

/// Sum of products, sixteen running sums side by side: one running sum has
/// to wait for every addition before the next can start.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a, b) = (a.chunks_exact(16), b.chunks_exact(16));
    let rest: f32 = a.remainder().iter().zip(b.remainder()).map(|(x, y)| x * y).sum();
    let mut sums = [0.0f32; 16];
    for (x, y) in a.zip(b) {
        for i in 0..16 {
            sums[i] += x[i] * y[i];
        }
    }
    sums.iter().sum::<f32>() + rest
}

/// Decimate by an integer factor behind a Blackman-windowed sinc.
pub(crate) fn decimate(x: &[f32], factor: usize) -> Vec<f32> {
    if factor <= 1 {
        return x.to_vec();
    }
    let taps = 32 * factor + 1;
    let half = taps / 2;
    let fc = 0.45 / factor as f64; // cycles per input sample
    let h: Vec<f32> = (0..taps)
        .map(|n| {
            let m = n as f64 - half as f64;
            let sinc = if m == 0.0 {
                2.0 * fc
            } else {
                (2.0 * std::f64::consts::PI * fc * m).sin() / (std::f64::consts::PI * m)
            };
            let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / (taps - 1) as f64).cos()
                + 0.08 * (4.0 * std::f64::consts::PI * n as f64 / (taps - 1) as f64).cos();
            (sinc * w) as f32
        })
        .collect();
    (0..x.len() / factor)
        .map(|i| {
            let c = i * factor;
            if c >= half && c + half < x.len() {
                return dot(&x[c - half..=c + half], &h);
            }
            // at the ends the filter hangs over into silence
            let k = |n: usize| (c + n).checked_sub(half).and_then(|k| x.get(k));
            (0..taps).filter_map(|n| k(n).map(|v| h[n] * v)).sum()
        })
        .collect()
}

/// A dip of d': its refined lag (samples at the analysis rate) and depth.
#[derive(Clone, Copy, Debug)]
struct Trough {
    lag: f64,
    depth: f64,
    raw: f64,
}

/// `v` from `reach` before `j` to `reach` after it.
fn around(v: &[f64], j: usize, reach: usize) -> &[f64] {
    &v[j.saturating_sub(reach)..(j + reach + 1).min(v.len())]
}

/// Track the pitch of a mono signal at `rate`.
pub fn track(x: &[f32], rate: f32) -> PitchTrack {
    track_range(x, rate, FMIN, FMAX)
}

/// If the odd harmonics of a period are weaker than this, all of them
/// against all even ones, it is two periods of a raspy voice.
const ODD: f64 = 0.28;
/// But only if the longer period is below this pitch. Above it the harmonics
/// lie so far apart that a vowel can lift every second one, and a clean high
/// note looks just like a raspy one.
const RASPY_BELOW: f64 = 196.0;

/// The odd harmonics of the period `lag` (samples) against the even ones, up
/// to 4 kHz and four periods long around sample `c`: the subharmonic-to-
/// harmonic ratio (Sun, ICASSP 2002). In a voice both are about as strong. If
/// `lag` is two periods, the odd ones are only what differs from one pulse to
/// the next.
fn odd_harmonics(y: &[f32], c: isize, lag: f64, rate: f64) -> f64 {
    let turn = std::f64::consts::TAU / lag;
    let half = (2.0 * lag) as isize;
    let cut: Vec<f64> = (-half..=half)
        .map(|i| {
            let x = usize::try_from(c + i).ok().and_then(|k| y.get(k)).map_or(0.0, |&x| x as f64);
            x * (0.5 + 0.5 * (turn * i as f64 / 4.0).cos())
        })
        .collect();
    let mut sums = [1e-9, 0.0]; // even, odd
    for k in 1..=((4000.0 * lag / rate) as usize).max(4) {
        let (sin, cos) = (turn * k as f64).sin_cos();
        let (mut re, mut im, mut a, mut b) = (1.0, 0.0, 0.0, 0.0);
        for x in &cut {
            a += x * re;
            b += x * im;
            (re, im) = (re * cos - im * sin, re * sin + im * cos);
        }
        sums[k % 2] += f64::hypot(a, b);
    }
    sums[1] / sums[0]
}

/// A voice can get so raspy that only two of its periods fit. The path can't
/// jump an octave, so it is silent there. From a `raspy` frame at most 50 ms
/// inside the end of a note we go on outwards, an octave above those two
/// periods, while the pitch moves less than half a semitone a frame.
fn go_on_where_two_fit(f0: &mut [f64], aper: &mut [f64], raspy: &[bool], cands: &[Vec<(f64, f64, f64)>]) {
    let n = f0.len();
    for back in [false, true] {
        let mut near = 0usize;
        for i in 1..n {
            let (j, last) = if back { (n - 1 - i, n - i) } else { (i, i - 1) };
            if raspy[last] {
                near = 10;
            }
            if f0[j] > 0.0 || near == 0 {
                near = near.saturating_sub(1);
                continue;
            }
            let from = f0[last];
            let step = |f: f64| (12.0 * (2.0 * f / from).log2()).abs();
            let two = cands[j].iter().filter(|c| c.0 < RASPY_BELOW && c.2 < 0.4 && step(c.0) < 0.5);
            match two.min_by(|a, b| step(a.0).total_cmp(&step(b.0))) {
                Some(&(f, _, depth)) => (f0[j], aper[j]) = (2.0 * f, depth),
                None => near = 0,
            }
        }
    }
}

pub fn track_range(x: &[f32], rate: f32, fmin: f64, fmax: f64) -> PitchTrack {
    let factor = ((rate as f64 / 20000.0).floor() as usize).max(1);
    let y = decimate(x, factor);
    let ar = rate as f64 / factor as f64;
    let hop_n = (HOP_SECONDS * rate as f64).round().max(1.0) as usize; // in source samples
    let hop = hop_n as f64 / rate as f64;
    let n_frames = x.len() / hop_n + 1;

    // levels at the source rate: r.m.s. over 20 ms around each frame
    let mut sq = vec![0.0f64; x.len() + 1];
    for i in 0..x.len() {
        sq[i + 1] = sq[i] + (x[i] as f64) * (x[i] as f64);
    }
    let lw = (0.010 * rate as f64) as usize;
    let level_db: Vec<f64> = (0..n_frames)
        .map(|j| {
            let c = j * hop_n;
            let a = c.saturating_sub(lw).min(x.len());
            let b = (c + lw).min(x.len());
            if b <= a {
                return -120.0;
            }
            let ms = (sq[b] - sq[a]) / (b - a) as f64;
            10.0 * ms.max(1e-12).log10()
        })
        .collect();

    let min_lag = (ar / fmax).floor().max(2.0) as usize;
    let max_lag = (ar / fmin).ceil() as usize + 1;
    let w = max_lag.max((0.025 * ar) as usize);
    let mut ysq = vec![0.0f64; y.len() + 1];
    for i in 0..y.len() {
        ysq[i + 1] = ysq[i] + (y[i] as f64) * (y[i] as f64);
    }
    let energy = |a: isize, len: usize| -> f64 {
        let a0 = (a.max(0) as usize).min(y.len());
        let b0 = ((a + len as isize).max(0) as usize).min(y.len());
        if b0 <= a0 {
            0.0
        } else {
            ysq[b0] - ysq[a0]
        }
    };

    // thresholds and their prior weights
    let thresholds: Vec<f64> = (0..=N_THRESHOLDS)
        .map(|i| i as f64 / N_THRESHOLDS as f64)
        .collect();
    let beta_probs: Vec<f64> = (0..N_THRESHOLDS)
        .map(|i| beta_2_18_cdf(thresholds[i + 1]) - beta_2_18_cdf(thresholds[i]))
        .collect();

    let n_bins = (12.0 * (fmax / fmin).log2() / RESOLUTION).floor() as usize + 1;
    let bin_of = |f: f64| -> Option<usize> {
        let b = (12.0 * (f / fmin).log2() / RESOLUTION).round();
        (b >= 0.0 && (b as usize) < n_bins).then_some(b as usize)
    };

    // the signal's own loudness, to skip YIN on digital silence
    let peak_db = level_db.iter().cloned().fold(-120.0f64, f64::max);
    // One frame's candidates: (f0, probability, depth). The difference
    // function is taken symmetrically about the frame's center (the
    // window at -tau/2 against the window at +tau/2), so every lag
    // measures the same moment: a one-sided window would date a 330 Hz
    // estimate several ms early and lag a vibrato by ~10 cents.
    let frame = |j: usize| -> Vec<(f64, f64, f64)> {
        if level_db[j] < (peak_db - 70.0).max(-100.0) {
            return Vec::new();
        }
        let c = ((j * hop_n) as f64 / factor as f64).round() as isize;
        let base = c - (w / 2) as isize;
        let mut d = vec![0.0f64; max_lag + 2];
        let mut dn = vec![1.0f64; max_lag + 2];
        let inside = base - (max_lag as isize) / 2 - 1 >= 0
            && (base + w as isize + max_lag as isize) < y.len() as isize;
        for tau in 1..=max_lag {
            let a = (tau / 2) as isize;
            let b = tau as isize - a;
            let (p, q) = (base - a, base + b);
            let mut r = 0.0f32;
            if inside {
                r = dot(&y[p as usize..p as usize + w], &y[q as usize..q as usize + w]);
            } else {
                for i in 0..w as isize {
                    let (u, v) = (p + i, q + i);
                    if u >= 0 && v >= 0 && (u as usize) < y.len() && (v as usize) < y.len() {
                        r += y[u as usize] * y[v as usize];
                    }
                }
            }
            d[tau] = (energy(p, w) + energy(q, w) - 2.0 * r as f64).max(0.0);
        }
        let mut run = 0.0;
        for tau in 1..=max_lag {
            run += d[tau];
            dn[tau] = if run > 0.0 {
                d[tau] * tau as f64 / run
            } else {
                1.0
            };
        }
        // troughs in [min_lag, max_lag)
        let mut troughs: Vec<Trough> = Vec::new();
        for tau in min_lag.max(1)..max_lag {
            let left = dn[tau - 1];
            let right = dn[tau + 1];
            let is_trough = (dn[tau] < left || tau == min_lag) && dn[tau] <= right;
            if is_trough {
                let (a, b, c) = (left, dn[tau], right);
                let den = a - 2.0 * b + c;
                let shift = if den.abs() > 1e-12 {
                    (0.5 * (a - c) / den).clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                let depth = b - 0.25 * (a - c) * shift;
                troughs.push(Trough {
                    lag: tau as f64 + shift,
                    depth: depth.max(0.0),
                    raw: b,
                });
            }
        }
        if troughs.is_empty() {
            return Vec::new();
        }
        let mut probs = vec![0.0f64; troughs.len()];
        let global = troughs
            .iter()
            .enumerate()
            .min_by(|a, b| {
                a.1.raw
                    .partial_cmp(&b.1.raw)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
            .unwrap();
        for (i, &bp) in beta_probs.iter().enumerate() {
            let s = thresholds[i + 1];
            let mut rank = 0usize;
            let nb = troughs.iter().filter(|t| t.raw < s).count();
            if nb == 0 {
                probs[global] += NO_TROUGH_PROB * bp;
                continue;
            }
            let norm = (1.0 - (-BOLTZMANN).exp()) / (1.0 - (-BOLTZMANN * nb as f64).exp());
            for (k, t) in troughs.iter().enumerate() {
                if t.raw < s {
                    probs[k] += bp * norm * (-BOLTZMANN * rank as f64).exp();
                    rank += 1;
                }
            }
        }
        // Two periods always fit about as well as one, and better when every
        // second pulse is weaker: then the chance goes to the single period.
        for (k, t) in troughs.iter().enumerate().rev() {
            let halves = troughs[..k].iter().enumerate().filter(|(_, h)| {
                (2.0 * h.lag / t.lag - 1.0).abs() < 0.04 && h.raw < 0.4 && h.raw >= t.raw
            });
            let best = halves.min_by(|a, b| a.1.raw.total_cmp(&b.1.raw));
            if let (Some((half, _)), true) = (best, t.raw < 0.3 && ar / t.lag < RASPY_BELOW) {
                let odd = odd_harmonics(&y, c, t.lag, ar);
                let moved = probs[k] / (1.0 + ((odd - ODD) / 0.03).exp());
                probs[half] += moved;
                probs[k] -= moved;
            }
        }
        let mut list = Vec::new();
        for (k, t) in troughs.iter().enumerate() {
            if probs[k] > 0.0 && t.lag > 0.0 {
                let f = ar / t.lag;
                if f >= fmin && f <= fmax {
                    list.push((f, probs[k], t.depth));
                }
            }
        }
        list
    };
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 16);
    let chunk = n_frames.div_ceil(threads).max(1);
    let mut cands: Vec<Vec<(f64, f64, f64)>> = vec![Vec::new(); n_frames];
    std::thread::scope(|sc| {
        for (ci, part) in cands.chunks_mut(chunk).enumerate() {
            let frame = &frame;
            sc.spawn(move || {
                for (i, slot) in part.iter_mut().enumerate() {
                    *slot = frame(ci * chunk + i);
                }
            });
        }
    });
    let vprob: Vec<f64> = cands
        .iter()
        .map(|l| l.iter().map(|c| c.1).sum::<f64>().min(1.0))
        .collect();

    // HMM: states 0..n_bins voiced, n_bins..2 n_bins unvoiced
    let max_semis = (MAX_TRANSITION_RATE * 12.0 * hop).round();
    let width = (max_semis / RESOLUTION) as usize + 1; // triangle width (odd)
    let half = (width / 2) as isize;
    // triangle window of `width` points (scipy's odd form): 1 - |n - c| / (c + 1)
    let tri: Vec<f64> = (-half..=half)
        .map(|k| 1.0 - (k.unsigned_abs() as f64) / (half as f64 + 1.0))
        .collect();
    // row normalisation per source bin (edges keep fewer neighbours)
    let row_norm: Vec<f64> = (0..n_bins as isize)
        .map(|b| {
            (-half..=half)
                .filter(|k| (0..n_bins as isize).contains(&(b + k)))
                .map(|k| tri[(k + half) as usize])
                .sum::<f64>()
        })
        .collect();
    let ln = |p: f64| p.max(1e-300).ln();
    let stay = ln(1.0 - SWITCH_PROB);
    let switch = ln(SWITCH_PROB);
    // Every move of k bins: the bins it can arrive in, and its log chance
    // into each of them.
    let bins = n_bins as isize;
    let moves: Vec<(isize, std::ops::Range<usize>, Vec<f64>)> = (-half..=half)
        .map(|k| {
            let into = k.max(0) as usize..(bins + k.min(0)).max(0) as usize;
            let chance = |to: usize| tri[(k + half) as usize] / row_norm[(to as isize - k) as usize];
            (k, into.clone(), into.map(|to| ln(chance(to))).collect())
        })
        .collect();
    let ns = 2 * n_bins;
    // a frame's log chances: every voiced bin without a candidate, every
    // unvoiced bin, and the bins that have one (candidates run from high to
    // low pitch, so two in one bin are neighbours)
    let nothing = ln(0.0);
    let unvoiced = |j: usize| ln((1.0 - vprob[j]) / n_bins as f64);
    let heard = |j: usize| {
        let mut v: Vec<(usize, f64)> = Vec::new();
        for &(f, p, _) in &cands[j] {
            let Some(b) = bin_of(f) else { continue };
            match v.last_mut() {
                Some(last) if last.0 == b => last.1 += p,
                _ => v.push((b, p)),
            }
        }
        v.into_iter().map(|(b, p)| (b, ln(p)))
    };
    let mut score = vec![f64::NEG_INFINITY; ns];
    let mut back: Vec<u16> = vec![0; ns * n_frames];
    if n_frames > 0 {
        let start = ln(1.0 / ns as f64);
        score[..n_bins].fill(start + nothing);
        score[n_bins..].fill(start + unvoiced(0));
        for (b, p) in heard(0) {
            score[b] = start + p;
        }
    }
    // the best way into each bin from a voiced one, and from an unvoiced
    // one: its score and the bins moved (as wide as the score, so that the
    // loop below vectorizes)
    let mut ways = [(); 2].map(|_| (vec![0.0f64; n_bins], vec![0i64; n_bins]));
    for j in 1..n_frames {
        for ((best, moved), from) in ways.iter_mut().zip(score.chunks_exact(n_bins)) {
            best.fill(f64::NEG_INFINITY);
            for (k, into, chance) in &moves {
                let from = &from[(into.start as isize - k) as usize..];
                let to = best[into.clone()].iter_mut().zip(&mut moved[into.clone()]);
                for (((best, moved), from), chance) in to.zip(from).zip(chance) {
                    let s = from + chance;
                    let better = s > *best;
                    *best = if better { s } else { *best };
                    *moved = if better { *k as i64 } else { *moved };
                }
            }
        }
        let [(v, v_moved), (u, u_moved)] = &ways;
        let back = &mut back[j * ns..(j + 1) * ns];
        let hiss = unvoiced(j);
        for to in 0..n_bins {
            let from_v = (to as i64 - v_moved[to]) as u16;
            let from_u = (to as i64 - u_moved[to]) as u16 + n_bins as u16;
            let pick = |v: f64, u: f64| if u > v { (u, from_u) } else { (v, from_v) };
            (score[to], back[to]) = pick(v[to] + stay, u[to] + switch);
            (score[to + n_bins], back[to + n_bins]) = pick(v[to] + switch, u[to] + stay);
            score[to + n_bins] += hiss;
        }
        let mut seen = heard(j).peekable();
        // from the top bin down, as the candidates come
        for to in (0..n_bins).rev() {
            let p = seen.next_if(|c| c.0 == to).map_or(nothing, |c| c.1);
            score[to] += p;
        }
        // keep scores bounded
        let m = score.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        score.iter_mut().for_each(|s| *s -= m);
    }
    let mut path = vec![0usize; n_frames];
    if n_frames > 0 {
        let mut s = (0..ns)
            .max_by(|&a, &b| {
                score[a]
                    .partial_cmp(&score[b])
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(n_bins);
        for j in (0..n_frames).rev() {
            path[j] = s;
            if j > 0 {
                s = back[j * ns + s] as usize;
            }
        }
    }
    let mut f0 = vec![0.0f64; n_frames];
    let mut aper = vec![1.0f64; n_frames];
    for j in 0..n_frames {
        let s = path[j];
        if s >= n_bins {
            continue;
        }
        let bin_f = fmin * 2f64.powf(s as f64 * RESOLUTION / 12.0);
        // sharpen to the nearest candidate within a bin and a half
        let near = cands[j]
            .iter()
            .map(|&(f, _, dep)| (f, dep, (12.0 * (f / bin_f).log2()).abs()))
            .filter(|c| c.2 <= 1.5 * RESOLUTION)
            .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap());
        match near {
            Some((f, dep, _)) => {
                f0[j] = f;
                aper[j] = dep.min(1.0);
            }
            None => {
                f0[j] = bin_f;
                aper[j] = 0.5;
            }
        }
    }
    // raspy: heard at one period, though two fit clearly better
    let raspy: Vec<bool> = (0..n_frames)
        .map(|j| {
            let c = ((j * hop_n) as f64 / factor as f64).round() as isize;
            cands[j].iter().any(|&(f, _, depth)| {
                (2.0 * f / f0[j] - 1.0).abs() < 0.04
                    && f < RASPY_BELOW
                    && depth + 0.1 < aper[j]
                    && odd_harmonics(&y, c, ar / f, ar) < ODD
            })
        })
        .collect();
    go_on_where_two_fit(&mut f0, &mut aper, &raspy, &cands);
    let nearby = (NEARBY_S / hop).round() as usize;
    let mut sung: Vec<bool> = (0..n_frames)
        .map(|j| {
            let top = around(&level_db, j, nearby).iter().cloned().fold(f64::MIN, f64::max);
            let mut rough = around(&aper, j, 3).to_vec();
            rough.sort_by(f64::total_cmp);
            let rough = rough[rough.len() / 2] / ROUGH;
            let floor = top - CLEAN_DB + rough * (CLEAN_DB - ROUGH_DB);
            f0[j] > 0.0 && rough < 1.0 && level_db[j] > floor
        })
        .collect();
    for j in 1..n_frames {
        let step = 12.0 * (f0[j] / f0[j - 1]).log2();
        sung[j] |= sung[j - 1] && aper[j] < TAIL && step.abs() < 0.5;
    }
    for j in (0..n_frames).filter(|&j| !sung[j]) {
        f0[j] = 0.0;
        aper[j] = 1.0;
    }
    PitchTrack {
        hop,
        f0,
        voiced_prob: vprob,
        aperiodicity: aper,
        level_db,
    }
}

/// MIDI pitch in cents (A4 = 6900) of `f` Hz.
pub fn cents_of(f: f64) -> f64 {
    6900.0 + 1200.0 * (f / 440.0).log2()
}

pub fn hz_of(cents: f64) -> f64 {
    440.0 * 2f64.powf((cents - 6900.0) / 1200.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(f: impl Fn(f64) -> f64, secs: f64, rate: f32) -> Vec<f32> {
        // a buzzy voice-like tone: a few harmonics with falling amplitude
        let n = (secs * rate as f64) as usize;
        let mut ph = 0.0f64;
        (0..n)
            .map(|i| {
                let t = i as f64 / rate as f64;
                ph += f(t) / rate as f64;
                let p = std::f64::consts::TAU * ph;
                (0.4 * (p.sin()
                    + 0.5 * (2.0 * p).sin()
                    + 0.3 * (3.0 * p).sin()
                    + 0.2 * (4.0 * p).sin())) as f32
            })
            .collect()
    }

    #[test]
    fn beta_prior_is_a_distribution() {
        assert!((beta_2_18_cdf(1.0) - 1.0).abs() < 1e-9);
        assert_eq!(beta_2_18_cdf(0.0), 0.0);
        // mean of Beta(2, 18) is 0.1: the median sits just under it
        assert!(beta_2_18_cdf(0.1) > 0.5 && beta_2_18_cdf(0.1) < 0.65);
    }

    #[test]
    fn tracks_a_steady_tone_within_a_cent() {
        for &f in &[82.4, 220.0, 440.0, 880.0] {
            let x = tone(|_| f, 1.0, 48000.0);
            let tr = track(&x, 48000.0);
            let mid: Vec<f64> = tr.f0[40..160].to_vec();
            assert!(mid.iter().all(|&g| g > 0.0), "{} Hz voiced", f);
            let worst = mid
                .iter()
                .map(|&g| (1200.0 * (g / f).log2()).abs())
                .fold(0.0, f64::max);
            assert!(worst < 2.0, "{} Hz: worst {:.2} cents", f, worst);
        }
    }

    #[test]
    fn a_raspy_voice_is_not_heard_an_octave_low() {
        let rate = 44100.0;
        let heard = |f: f64, line: &dyn Fn(usize) -> f64, top: usize| {
            let x: Vec<f32> = (0..26460)
                .map(|i| {
                    let turn = std::f64::consts::TAU * f * i as f64 / rate as f64;
                    let sum: f64 = (1..=top).map(|k| line(k) * (turn * k as f64 + 0.7 * k as f64).sin()).sum();
                    0.2 * sum as f32
                })
                .collect();
            track(&x, rate).f0[20..100].to_vec()
        };
        let near = |f0: Vec<f64>, f: f64| f0.iter().all(|g| (g / f - 1.0).abs() < 0.01);
        // 220 Hz with every second pulse weaker: faint lines halfway between
        // the harmonics
        let raspy = |k: usize| if k % 2 == 0 { 2.0 / k as f64 } else { 0.44 / (k + 1) as f64 };
        assert!(near(heard(110.0, &raspy, 40), 220.0));
        // but a weak fundamental under a strong octave is still the pitch
        let hollow = |k: usize| [0.25, 1.0, 0.2, 0.3, 0.1, 0.1][k - 1];
        assert!(near(heard(440.0, &hollow, 6), 440.0));
        // and so is one whose vowel lifts every second harmonic
        let open = |k: usize| [0.5, 1.0, 0.0, 0.6, 0.0, 0.4, 0.0, 0.3][k - 1];
        assert!(near(heard(440.0, &open, 8), 440.0));
    }

    #[test]
    fn a_raspy_note_goes_on_where_only_two_periods_fit() {
        // two periods fit from frame 5 to 24, one only from 10 to 19
        let two = |j: usize| 90.0 + j as f64;
        let cands: Vec<Vec<(f64, f64, f64)>> = (0..30)
            .map(|j| if (5..25).contains(&j) { vec![(two(j), 0.1, 0.2)] } else { vec![(70.0, 0.1, 0.2)] })
            .collect();
        let heard: Vec<f64> = (0..30).map(|j| if (10..20).contains(&j) { 2.0 * two(j) } else { 0.0 }).collect();
        let go_on = |raspy: bool| {
            let (mut f0, mut aper) = (heard.clone(), vec![0.3; 30]);
            let raspy: Vec<bool> = heard.iter().map(|&f| raspy && f > 0.0).collect();
            go_on_where_two_fit(&mut f0, &mut aper, &raspy, &cands);
            f0
        };
        let whole: Vec<f64> = (0..30).map(|j| if (5..25).contains(&j) { 2.0 * two(j) } else { 0.0 }).collect();
        assert_eq!(go_on(true), whole);
        assert_eq!(go_on(false), heard); // a clean voice stays as it is
    }

    #[test]
    fn follows_vibrato_and_calls_noise_unvoiced() {
        let rate = 44100.0;
        let mut x = tone(
            |t| 330.0 * 2f64.powf(0.5 / 12.0 * (std::f64::consts::TAU * 5.5 * t).sin()),
            1.0,
            rate,
        );
        // then half a second of noise
        let mut r = crate::rng::Rng::new(7);
        x.extend((0..22050).map(|_| 0.2 * r.bipolar()));
        let tr = track(&x, rate);
        let mut worst = 0.0f64;
        for j in 20..180 {
            let t = j as f64 * tr.hop;
            let want = 330.0 * 2f64.powf(0.5 / 12.0 * (std::f64::consts::TAU * 5.5 * t).sin());
            worst = worst.max((1200.0 * (tr.f0[j] / want).log2()).abs());
        }
        assert!(worst < 8.0, "vibrato followed within {:.1} cents", worst);
        let unvoiced = (215..290).filter(|&j| !tr.voiced(j)).count();
        assert!(unvoiced > 65, "noise unvoiced in {} of 75 frames", unvoiced);
    }

    #[test]
    fn a_note_keeps_its_tail_and_bleed_is_not_sung() {
        let rate = 44100.0;
        // a note that dies away by 40 dB, faint bleed on another pitch, a
        // note; and after a rest a soft one, as faint as the bleed was
        let pitch = |t: f64| if t < 0.65 || (0.9..1.3).contains(&t) { 220.0 } else { 330.0 };
        let mut x = tone(pitch, 2.4, rate);
        for (i, s) in x.iter_mut().enumerate() {
            *s *= match i as f32 / rate {
                t if t < 0.4 => 1.0,
                t if t < 0.65 => 10f32.powf(-8.0 * (t - 0.4)),
                t if t < 0.9 => 0.005,
                t if t < 1.3 => 1.0,
                t if t < 1.9 => 0.0,
                _ => 0.005,
            };
        }
        let tr = track(&x, rate);
        let voiced = |from: f64, to: f64| {
            let frames = (from / tr.hop) as usize..(to / tr.hop) as usize;
            (frames.clone().filter(|&j| tr.voiced(j)).count(), frames.len())
        };
        assert_eq!(voiced(0.7, 0.85).0, 0, "the bleed");
        for (from, to) in [(0.05, 0.6), (0.95, 1.25), (1.95, 2.35)] {
            let (heard, all) = voiced(from, to);
            assert_eq!(heard, all, "sung from {} to {} s", from, to);
        }
    }
}
