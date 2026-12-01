// src/tune/resynth.rs
//
// TD-PSOLA (Moulines and Charpentier 1990) with the take's own glottal
// periods as grains, so the throat (formants) stays where it was while
// the pitch and the timing move.
//
// Analysis marks. In a voiced run the first mark is the run's largest
// sample within its first period; each next mark is predicted one local
// period on (pYIN's f0) and placed where a period-long stretch of signal
// around it best matches the one around the mark before (normalized
// cross-correlation over +/-25% of the period, parabolic refinement).
// Marks are therefore exactly one waveform period apart and sit on the
// same feature of every cycle, which is what PSOLA needs (a glottal
// closure instant is one such feature; consistency is what matters). In
// unvoiced stretches (breaths, s, t, k, silence) marks are evenly spaced
// about 5 ms apart. Mark 0 is always sample 0.
//
// Synthesis. An output clock t' walks the output; the time map gives the
// take time tau(t'). On a voiced mark the grain is the take around the
// analysis mark nearest tau, the next output mark comes one analysis
// period divided by the pitch ratio later, and the grain's half-windows
// are as long as the gap to each neighbouring output mark but never
// longer than the analysis period on that side (a grain longer than its
// period would carry its neighbour's pulse: an echo). In unvoiced
// stretches the grain is read at tau itself (noise is not repeated
// period by period, so a stretched breath does not buzz) and the marks
// keep their analysis spacing. Half-windows are raised cosines whose
// neighbours' halves sum to exactly one, so with no pitch or time change
// the output is the take itself (to rounding): what nobody asked to
// change is not touched.
//
// A formant factor k reads each grain k times as fast (formants up by k)
// with its window shrunk by k; the reads are 12-tap windowed sinc.

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// Position in the take, samples.
    pub pos: f64,
    pub voiced: bool,
}

/// Seconds of spacing for unvoiced marks.
const UNVOICED_S: f64 = 0.005;

/// Place analysis marks. `f0_at(sample)` is the local f0 in Hz, 0 where
/// unvoiced (the caller decides voicing, bridged gaps included).
pub fn marks(x: &[f32], rate: f32, f0_at: &dyn Fn(f64) -> f64, runs: &[(f64, f64)]) -> Vec<Mark> {
    let n = x.len() as f64;
    let at = |i: f64| -> f64 {
        let k = i.floor();
        let f = i - k;
        let k = k as isize;
        let g = |j: isize| {
            if j >= 0 && (j as usize) < x.len() {
                x[j as usize] as f64
            } else {
                0.0
            }
        };
        g(k) * (1.0 - f) + g(k + 1) * f
    };
    let mut voiced_marks: Vec<Vec<f64>> = Vec::new();
    for &(ra, rb) in runs {
        let mut ms = Vec::new();
        // the run's first voiced f0 (its edge may read 0 by rounding)
        let step = (rate as f64 * 0.001).max(1.0);
        let mut ra = ra.max(0.0);
        while f0_at(ra) <= 0.0 && ra < rb {
            ra += step;
        }
        let f = f0_at(ra);
        if f <= 0.0 {
            continue;
        }
        let p = rate as f64 / f;
        // first mark: the largest sample in the first period
        let a0 = ra.max(0.0) as usize;
        let b0 = ((ra + p) as usize).min(x.len());
        if b0 <= a0 {
            continue;
        }
        let mut m = a0;
        for i in a0..b0 {
            if x[i].abs() > x[m].abs() {
                m = i;
            }
        }
        let mut m = m as f64;
        ms.push(m);
        loop {
            let f = f0_at(m);
            if f <= 0.0 {
                break;
            }
            let p = rate as f64 / f;
            let c = m + p;
            if c >= rb.min(n - 1.0) {
                break;
            }
            let half = (p * 0.5).max(4.0);
            let search = (p * 0.25).max(2.0);
            let step = if p > 400.0 { 2.0 } else { 1.0 };
            let corr = |cand: f64| -> f64 {
                let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
                let mut u = -half;
                while u <= half {
                    let a = at(m + u);
                    let b = at(cand + u);
                    ab += a * b;
                    aa += a * a;
                    bb += b * b;
                    u += step;
                }
                if aa > 0.0 && bb > 0.0 {
                    ab / (aa * bb).sqrt()
                } else {
                    0.0
                }
            };
            let mut best = c;
            let mut best_c = f64::MIN;
            let mut d = -search.round();
            while d <= search.round() {
                let v = corr(c + d);
                if v > best_c {
                    best_c = v;
                    best = c + d;
                }
                d += 1.0;
            }
            // parabolic refinement on the integer grid
            let (l, r) = (corr(best - 1.0), corr(best + 1.0));
            let den = l - 2.0 * best_c + r;
            if den < 0.0 {
                best += (0.5 * (l - r) / den).clamp(-0.5, 0.5);
            }
            if best_c < 0.3 {
                best = c;
            }
            // marks always advance by at least half a period
            if best < m + 0.5 * p {
                best = m + 0.5 * p;
            }
            m = best;
            ms.push(m);
        }
        voiced_marks.push(ms);
    }
    // stitch: unvoiced marks fill the gaps
    let u = (UNVOICED_S * rate as f64).max(1.0);
    let mut out = Vec::new();
    let mut cursor = 0.0f64;
    let fill = |out: &mut Vec<Mark>, from: f64, to: f64| {
        let gap = to - from;
        if gap <= 0.0 {
            return;
        }
        let k = (gap / u).ceil().max(1.0) as usize;
        for i in 0..k {
            out.push(Mark {
                pos: from + gap * i as f64 / k as f64,
                voiced: false,
            });
        }
    };
    // One period past a run's last mark (the last spacing; f0 can read 0
    // right at the run's edge, which once pushed the cursor a second on
    // and left the next phrase unvoiced, so unshifted)
    let run_end = |ms: &[f64]| -> f64 {
        let last = ms[ms.len() - 1];
        let p = if ms.len() > 1 {
            last - ms[ms.len() - 2]
        } else {
            rate as f64 / f0_at(last).max(60.0)
        };
        last + p
    };
    for ms in voiced_marks {
        if ms.is_empty() {
            continue;
        }
        let first = ms[0];
        if first < cursor + 1.0 {
            // overlapping runs: drop marks that would go backwards
            let ms: Vec<f64> = ms.into_iter().filter(|&p| p >= cursor + 1.0).collect();
            if ms.is_empty() {
                continue;
            }
            fill(&mut out, cursor, ms[0]);
            for &p in &ms {
                out.push(Mark {
                    pos: p,
                    voiced: true,
                });
            }
            cursor = run_end(&ms);
            continue;
        }
        fill(&mut out, cursor, first);
        for &p in &ms {
            out.push(Mark {
                pos: p,
                voiced: true,
            });
        }
        // the last voiced period runs one period past its mark
        cursor = run_end(&ms).min(n);
    }
    fill(&mut out, cursor, n);
    if out.first().map_or(true, |m| m.pos > 0.0) {
        out.insert(
            0,
            Mark {
                pos: 0.0,
                voiced: false,
            },
        );
    }
    out
}

/// A monotone piecewise-linear map between output time and take time,
/// in samples; slope 1 outside its knots.
#[derive(Clone, Debug, Default)]
pub struct TimeMap {
    /// (output, take) knots, both increasing.
    pub knots: Vec<(f64, f64)>,
}

impl TimeMap {
    pub fn identity() -> Self {
        TimeMap { knots: Vec::new() }
    }
    fn interp(knots: &[(f64, f64)], x: f64, swap: bool) -> f64 {
        let get = |k: &(f64, f64)| if swap { (k.1, k.0) } else { (k.0, k.1) };
        if knots.is_empty() {
            return x;
        }
        let first = get(&knots[0]);
        if x <= first.0 {
            return first.1 + (x - first.0);
        }
        let last = get(&knots[knots.len() - 1]);
        if x >= last.0 {
            return last.1 + (x - last.0);
        }
        // binary search the segment
        let (mut lo, mut hi) = (0usize, knots.len() - 1);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if get(&knots[mid]).0 <= x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let (a, b) = (get(&knots[lo]), get(&knots[hi]));
        if b.0 - a.0 <= 1e-12 {
            return a.1;
        }
        a.1 + (x - a.0) * (b.1 - a.1) / (b.0 - a.0)
    }
    /// Output sample -> take sample.
    pub fn to_take(&self, out: f64) -> f64 {
        Self::interp(&self.knots, out, false)
    }
    /// Take sample -> output sample.
    pub fn to_out(&self, take: f64) -> f64 {
        Self::interp(&self.knots, take, true)
    }
}

/// What changes where, as functions of the take position (samples).
pub struct Controls<'a> {
    /// Pitch ratio (target f0 / take f0).
    pub ratio: &'a dyn Fn(f64) -> f64,
    /// Formant factor (1 = the take's own throat; 2^(semitones/12)).
    pub formant: &'a dyn Fn(f64) -> f64,
    /// Linear gain.
    pub gain: &'a dyn Fn(f64) -> f64,
}

#[derive(Clone, Copy, Debug)]
struct Grain {
    t: f64,
    src: f64,
    cap_l: f64,
    cap_r: f64,
    k: f64,
    gain: f64,
}

const SINC_TAPS: usize = 12;
const SINC_PHASES: usize = 512;

fn sinc_table() -> &'static [f32] {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut v = vec![0.0f32; (SINC_PHASES + 1) * SINC_TAPS];
        let half = (SINC_TAPS / 2) as f64;
        for ph in 0..=SINC_PHASES {
            let frac = ph as f64 / SINC_PHASES as f64;
            let mut sum = 0.0;
            let mut row = [0.0f64; SINC_TAPS];
            for (t, r) in row.iter_mut().enumerate() {
                // tap t sits at offset (t - half + 1) - frac from the read point
                let x = (t as f64 - half + 1.0) - frac;
                let s = if x.abs() < 1e-12 {
                    1.0
                } else {
                    (PI * x).sin() / (PI * x)
                };
                // Blackman window over [-half, half]
                let wpos = (x + half) / (2.0 * half);
                let w = if (0.0..=1.0).contains(&wpos) {
                    0.42 - 0.5 * (2.0 * PI * wpos).cos() + 0.08 * (4.0 * PI * wpos).cos()
                } else {
                    0.0
                };
                *r = s * w;
                sum += *r;
            }
            for t in 0..SINC_TAPS {
                v[ph * SINC_TAPS + t] = (row[t] / sum) as f32;
            }
        }
        v
    })
}

#[inline]
fn read(x: &[f32], pos: f64) -> f32 {
    let k = pos.floor();
    let frac = pos - k;
    let k = k as isize;
    if frac < 1e-9 {
        return if k >= 0 && (k as usize) < x.len() {
            x[k as usize]
        } else {
            0.0
        };
    }
    let tab = sinc_table();
    let ph = (frac * SINC_PHASES as f64).round() as usize;
    let row = &tab[ph * SINC_TAPS..(ph + 1) * SINC_TAPS];
    let base = k - (SINC_TAPS as isize / 2 - 1);
    let mut acc = 0.0f32;
    if base >= 0 && (base as usize + SINC_TAPS) <= x.len() {
        let s = &x[base as usize..base as usize + SINC_TAPS];
        for t in 0..SINC_TAPS {
            acc += row[t] * s[t];
        }
    } else {
        for t in 0..SINC_TAPS {
            let j = base + t as isize;
            if j >= 0 && (j as usize) < x.len() {
                acc += row[t] * x[j as usize];
            }
        }
    }
    acc
}

/// Render every channel of the take through one grain plan.
pub fn render(
    channels: &[&[f32]],
    marks: &[Mark],
    map: &TimeMap,
    out_len: usize,
    ctl: &Controls,
) -> Vec<Vec<f32>> {
    let take_len = channels.first().map_or(0, |c| c.len()) as f64;
    // plan the grains
    let mut grains: Vec<Grain> = Vec::new();
    if !marks.is_empty() {
        let nearest = |tau: f64| -> usize {
            let i = marks.partition_point(|m| m.pos < tau);
            if i == 0 {
                0
            } else if i >= marks.len() {
                marks.len() - 1
            } else if (marks[i].pos - tau) < (tau - marks[i - 1].pos) {
                i
            } else {
                i - 1
            }
        };
        let spacing = |m: usize| -> f64 {
            if m + 1 < marks.len() {
                marks[m + 1].pos - marks[m].pos
            } else if m > 0 {
                marks[m].pos - marks[m - 1].pos
            } else {
                take_len.max(1.0)
            }
        };
        let mut t = 0.0f64;
        let end = out_len as f64;
        while t < end + 1.0 {
            let tau = map.to_take(t);
            let m = nearest(tau);
            let mk = marks[m];
            let (src, cap_l, cap_r, step) = if mk.voiced {
                let r = (ctl.ratio)(mk.pos).clamp(0.25, 4.0);
                let right = spacing(m);
                let left = if m > 0 {
                    mk.pos - marks[m - 1].pos
                } else {
                    right
                };
                (mk.pos, left, right, right / r)
            } else {
                // unvoiced: read where the clock is, keep the analysis spacing
                let s = spacing(m).min(2048.0);
                (tau, f64::INFINITY, f64::INFINITY, s)
            };
            let k = (ctl.formant)(src).clamp(0.25, 4.0);
            let gain = (ctl.gain)(src);
            grains.push(Grain {
                t,
                src,
                cap_l,
                cap_r,
                k,
                gain,
            });
            t += step.max(1.0);
        }
    }
    let mut outs: Vec<Vec<f32>> = channels.iter().map(|_| vec![0.0f32; out_len]).collect();
    for (gi, g) in grains.iter().enumerate() {
        let prev = if gi > 0 {
            g.t - grains[gi - 1].t
        } else {
            f64::INFINITY
        };
        let next = if gi + 1 < grains.len() {
            grains[gi + 1].t - g.t
        } else {
            f64::INFINITY
        };
        let prev = if prev.is_finite() { prev } else { next };
        let next = if next.is_finite() { next } else { prev };
        let l = prev.min(g.cap_l / g.k);
        let r = next.min(g.cap_r / g.k);
        if !(l.is_finite() && r.is_finite()) {
            continue;
        }
        let a = ((g.t - l).ceil().max(0.0)) as usize;
        let b = ((g.t + r).ceil().max(0.0) as usize).min(out_len);
        for n in a..b {
            let x = n as f64 - g.t;
            let w = if x < 0.0 {
                0.5 * (1.0 + (PI * x / l).cos())
            } else {
                0.5 * (1.0 + (PI * x / r).cos())
            };
            if w <= 0.0 {
                continue;
            }
            let pos = g.src + x * g.k;
            let wg = (w * g.gain) as f32;
            for (c, ch) in channels.iter().enumerate() {
                outs[c][n] += wg * read(ch, pos);
            }
        }
    }
    outs
}

// Source and filter, for lowering. Going down, the output marks sit
// further apart than the take's periods, and a grain can be no longer than
// its own period (longer would carry the next pulse), so between two
// grains the windows no longer sum to one: the waveform dips mid-period,
// once a period, and the voice turns hollow and buzzy (the known weakness
// of TD-PSOLA downward). A lower voice really has the same throat ringing
// longer between pulses. So, where a note goes down, the grains are cut
// from the linear-prediction residual instead (LP-PSOLA: Moulines and
// Charpentier 1990, sec. 4), which is nearly zero between pulses, and the
// throat's filter is put back after, at the take's own envelope for that
// moment: the resonances ring on through the longer period as they would.
// With no change the two filters cancel exactly.

/// Seconds between linear-prediction frames, and their window.
const LPC_HOP_S: f64 = 0.010;
const LPC_WIN_S: f64 = 0.030;

/// The take's spectral envelope as an all-pole filter per frame.
pub struct Lpc {
    hop: usize,
    order: usize,
    /// Frame f (centered at f * hop): a_1..a_p, for x[n] ~ sum a_k x[n-k].
    coefs: Vec<Vec<f64>>,
}

impl Lpc {
    pub fn analyze(x: &[f32], rate: f32) -> Lpc {
        let hop = ((LPC_HOP_S * rate as f64).round() as usize).max(1);
        let half = ((0.5 * LPC_WIN_S * rate as f64).round() as usize).max(2);
        let order = ((2.0 + rate as f64 / 1000.0).round() as usize).clamp(8, 50);
        let window: Vec<f64> = (0..2 * half)
            .map(|i| 0.5 - 0.5 * (PI * (i as f64 + 0.5) / half as f64).cos())
            .collect();
        let n_frames = x.len() / hop + 1;
        let frame = |f: usize| -> Vec<f64> {
            let c = f * hop;
            let seg: Vec<f64> = (0..2 * half)
                .map(|i| {
                    let j = (c + i) as isize - half as isize;
                    if j >= 0 && (j as usize) < x.len() {
                        window[i] * x[j as usize] as f64
                    } else {
                        0.0
                    }
                })
                .collect();
            let mut r = vec![0.0f64; order + 1];
            for (k, rk) in r.iter_mut().enumerate() {
                *rk = seg[k..].iter().zip(&seg).map(|(a, b)| a * b).sum();
            }
            levinson(&mut r, order)
        };
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .clamp(1, 16);
        let chunk = n_frames.div_ceil(threads).max(1);
        let mut coefs: Vec<Vec<f64>> = vec![Vec::new(); n_frames];
        std::thread::scope(|sc| {
            for (ci, part) in coefs.chunks_mut(chunk).enumerate() {
                let frame = &frame;
                sc.spawn(move || {
                    for (i, slot) in part.iter_mut().enumerate() {
                        *slot = frame(ci * chunk + i);
                    }
                });
            }
        });
        Lpc { hop, order, coefs }
    }

    fn at(&self, pos: f64) -> &[f64] {
        let f = ((pos / self.hop as f64).round().max(0.0) as usize).min(self.coefs.len() - 1);
        &self.coefs[f]
    }

    /// What the filter leaves: e[n] = x[n] - sum a_k x[n-k].
    pub fn residual(&self, x: &[f32]) -> Vec<f32> {
        let mut e = vec![0.0f32; x.len()];
        for (n, en) in e.iter_mut().enumerate() {
            let a = self.at(n as f64);
            let mut acc = x[n] as f64;
            for (k, ak) in a.iter().enumerate().take(n.min(self.order)) {
                acc -= ak * x[n - 1 - k] as f64;
            }
            *en = acc as f32;
        }
        e
    }

    /// The filter put back, output sample t taking the envelope of take
    /// time `map.to_take(t)`: y[t] = e[t] + sum a_k y[t-k].
    pub fn shape(&self, e: &[f32], map: &TimeMap) -> Vec<f32> {
        let mut y = vec![0.0f64; e.len()];
        for t in 0..e.len() {
            let a = self.at(map.to_take(t as f64));
            let mut acc = e[t] as f64;
            for (k, ak) in a.iter().enumerate().take(t.min(self.order)) {
                acc += ak * y[t - 1 - k];
            }
            y[t] = acc;
        }
        y.into_iter().map(|v| v as f32).collect()
    }
}

/// Levinson-Durbin on autocorrelation r (r[0] gets a -40 dB floor and a
/// little white noise so a near-silent or pure frame stays stable), with
/// the poles pulled in slightly (bandwidth expansion, 0.998^k).
fn levinson(r: &mut [f64], order: usize) -> Vec<f64> {
    if r[0] <= 1e-12 {
        return vec![0.0; order];
    }
    r[0] *= 1.0 + 1e-4;
    let mut a = vec![0.0f64; order];
    let mut err = r[0];
    for i in 0..order {
        let mut acc = r[i + 1];
        for j in 0..i {
            acc -= a[j] * r[i - j];
        }
        let k = acc / err;
        if !k.is_finite() || k.abs() >= 1.0 {
            break;
        }
        let prev = a.clone();
        a[i] = k;
        for j in 0..i {
            a[j] = prev[j] - k * prev[i - 1 - j];
        }
        err *= 1.0 - k * k;
    }
    let mut g = 1.0;
    for ak in a.iter_mut() {
        g *= 0.998;
        *ak *= g;
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(f: f64, secs: f64, rate: f32) -> Vec<f32> {
        // a pulse train through two resonances: a crude vowel
        let n = (secs * rate as f64) as usize;
        let mut y = vec![0.0f32; n];
        let mut ph = 0.0;
        let (mut a1, mut a2, mut b1, mut b2) = (0.0f64, 0.0, 0.0, 0.0);
        let res = |fc: f64, bw: f64| {
            let r = (-PI * bw / rate as f64).exp();
            (2.0 * r * (2.0 * PI * fc / rate as f64).cos(), -r * r)
        };
        let (c1, d1) = res(700.0, 80.0);
        let (c2, d2) = res(1200.0, 100.0);
        for i in 0..n {
            ph += f / rate as f64;
            let pulse = if ph >= 1.0 {
                ph -= 1.0;
                1.0
            } else {
                0.0
            };
            let s1 = pulse + c1 * a1 + d1 * a2;
            a2 = a1;
            a1 = s1;
            let s2 = s1 + c2 * b1 + d2 * b2;
            b2 = b1;
            b1 = s2;
            y[i] = (0.02 * s2) as f32;
        }
        y
    }

    #[test]
    fn no_change_gives_back_the_take() {
        let rate = 48000.0;
        let x = voice(196.0, 0.5, rate);
        let runs = [(2000.0, 22000.0)];
        let m = marks(
            &x,
            rate,
            &|p| {
                if (2000.0..22000.0).contains(&p) {
                    196.0
                } else {
                    0.0
                }
            },
            &runs,
        );
        let one = |_: f64| 1.0;
        let ctl = Controls {
            ratio: &one,
            formant: &one,
            gain: &one,
        };
        let out = render(&[&x], &m, &TimeMap::identity(), x.len(), &ctl);
        let worst = x
            .iter()
            .zip(&out[0])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        let peak = x.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        assert!(
            worst < 1e-4 * peak.max(1e-6),
            "identity off by {} of peak {}",
            worst,
            peak
        );
    }

    #[test]
    fn marks_are_one_period_apart() {
        let rate = 44100.0;
        let x = voice(220.0, 0.4, rate);
        let runs = [(1000.0, 16000.0)];
        let m = marks(&x, rate, &|_| 220.0, &runs);
        let v: Vec<f64> = m.iter().filter(|k| k.voiced).map(|k| k.pos).collect();
        assert!(v.len() > 60);
        for w in v.windows(2) {
            let p = w[1] - w[0];
            assert!((p - rate as f64 / 220.0).abs() < 1.0, "period {}", p);
        }
    }

    /// Harmonic levels (dB) of `x` over [a, b) at multiples of f.
    fn harmonics(x: &[f32], rate: f32, f: f64, a: usize, b: usize, count: usize) -> Vec<f64> {
        let n = (b - a) as f64;
        (1..=count)
            .map(|h| {
                let w = 2.0 * PI * h as f64 * f / rate as f64;
                let (mut re, mut im) = (0.0, 0.0);
                for (i, v) in x[a..b].iter().enumerate() {
                    let win = 0.5 - 0.5 * (2.0 * PI * i as f64 / n).cos();
                    re += win * *v as f64 * (w * i as f64).cos();
                    im += win * *v as f64 * (w * i as f64).sin();
                }
                10.0 * (re * re + im * im).max(1e-30).log10()
            })
            .collect()
    }

    #[test]
    fn lowering_keeps_the_throat_ringing_between_pulses() {
        // a voice taken down a fourth should sound like the same throat
        // sung a fourth lower: compare harmonic levels with that voice
        let rate = 24000.0;
        let (f, ratio) = (200.0, 2f64.powf(-5.0 / 12.0));
        let x = voice(f, 0.6, rate);
        let runs = [(200.0, 14000.0)];
        let m = marks(
            &x,
            rate,
            &|p| {
                if (200.0..14000.0).contains(&p) {
                    f
                } else {
                    0.0
                }
            },
            &runs,
        );
        let r = move |_: f64| ratio;
        let one = |_: f64| 1.0;
        let ctl = Controls {
            ratio: &r,
            formant: &one,
            gain: &one,
        };
        let map = TimeMap::identity();
        let plain = render(&[&x], &m, &map, x.len(), &ctl).remove(0);
        let lpc = Lpc::analyze(&x, rate);
        let e = lpc.residual(&x);
        let lp = lpc.shape(&render(&[&e], &m, &map, x.len(), &ctl).remove(0), &map);
        let ideal = voice(f * ratio, 0.6, rate);
        let (a, b) = (4000, 12000);
        let count = (3500.0 / (f * ratio)) as usize;
        let want = harmonics(&ideal, rate, f * ratio, a, b, count);
        let err = |y: &[f32]| -> f64 {
            let got = harmonics(y, rate, f * ratio, a, b, count);
            let d: Vec<f64> = got.iter().zip(&want).map(|(g, w)| g - w).collect();
            let mean = d.iter().sum::<f64>() / d.len() as f64;
            d.iter().map(|v| (v - mean).abs()).sum::<f64>() / d.len() as f64
        };
        let (e_plain, e_lp) = (err(&plain), err(&lp));
        assert!(
            e_lp < e_plain && e_lp < 3.0,
            "harmonic error: grains of the waveform {:.2} dB, of the residual {:.2} dB",
            e_plain,
            e_lp
        );
    }

    #[test]
    fn the_residual_and_its_filter_cancel() {
        let rate = 44100.0;
        let x = voice(180.0, 0.3, rate);
        let lpc = Lpc::analyze(&x, rate);
        let y = lpc.shape(&lpc.residual(&x), &TimeMap::identity());
        let worst = x
            .iter()
            .zip(&y)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        let peak = x.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        assert!(worst < 1e-3 * peak, "{} of {}", worst, peak);
    }
}
