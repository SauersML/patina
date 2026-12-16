// src/tune/resynth.rs
//
// From a take and a plan to the new take. The marks (one per glottal cycle)
// are found here; cycles.rs sings the voiced runs again from them, and what
// is no tone is left where the clock puts it.
//
// Analysis marks. In a voiced run the first mark is the run's largest
// sample within its first period; each next mark is predicted one local
// period on (pYIN's f0) and placed where a period-long stretch of signal
// around it best matches the one around the mark before (normalized
// cross-correlation over +/-25% of the period, parabolic refinement).
// Marks are therefore exactly one waveform period apart and sit on the
// same feature of every cycle; the whole run is then moved onto the pulse.
// In unvoiced stretches (breaths, s, t, k, silence) marks are evenly
// spaced about 5 ms apart. Mark 0 is always sample 0.
//
// With no pitch or time change the output is the take itself (to
// rounding): what nobody asked to change is not touched.

use super::cycles::{self, Run};
use std::f64::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};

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
        cycles::onto_the_pulse(x, &mut ms, rate);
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
    /// The same map with every knot on a whole sample, so that what is only
    /// moved is copied and not resampled.
    fn whole(&self) -> TimeMap {
        TimeMap {
            knots: self.knots.iter().map(|k| (k.0.round(), k.1.round())).collect(),
        }
    }
    /// Take sample -> output sample.
    pub fn to_out(&self, take: f64) -> f64 {
        Self::interp(&self.knots, take, true)
    }
}

/// What changes where, as functions of the take position (samples).
pub struct Controls<'a> {
    /// Pitch ratio (target f0 / take f0).
    pub ratio: &'a (dyn Fn(f64) -> f64 + Sync),
    /// Formant factor (1 = the take's own throat; 2^(semitones/12)).
    pub formant: &'a (dyn Fn(f64) -> f64 + Sync),
    /// Linear gain.
    pub gain: &'a (dyn Fn(f64) -> f64 + Sync),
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

/// The signal between its samples.
#[inline]
pub(super) fn read(x: &[f32], pos: f64) -> f32 {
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

/// Sing every channel of the take again.
pub fn render(
    channels: &[&[f32]],
    rate: f32,
    marks: &[Mark],
    map: &TimeMap,
    out_len: usize,
    ctl: &Controls,
) -> Vec<Vec<f32>> {
    if let [left, right] = channels {
        if left == right {
            let one = render(&[*left], rate, marks, map, out_len, ctl);
            return vec![one[0].clone(), one[0].clone()];
        }
    }
    let map = &map.whole();
    let runs: Vec<Run> = marks
        .chunk_by(|a, b| a.voiced == b.voiced)
        .filter(|run| run[0].voiced && run.len() >= 4)
        .map(|run| Run::through(run.iter().map(|m| m.pos).collect(), channels[0].len()))
        .collect();
    let next = AtomicUsize::new(0);
    let worker = || {
        let mut mine = Vec::new();
        loop {
            let job = next.fetch_add(1, Ordering::Relaxed);
            let Some(run) = runs.get(job / channels.len()) else {
                return mine;
            };
            let c = job % channels.len();
            mine.push((c, run.sing(channels[c], rate, map, out_len, ctl)));
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
    let sung: Vec<_> = std::thread::scope(|s| {
        let hands: Vec<_> = (0..threads).map(|_| s.spawn(worker)).collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut airs: Vec<Vec<f32>> = channels.iter().map(|c| c.to_vec()).collect();
    for (c, (was, _)) in &sung {
        for (a, v) in airs[*c][was.at..].iter_mut().zip(&was.y) {
            *a -= v;
        }
    }
    let mut outs: Vec<Vec<f32>> = airs
        .iter()
        .map(|air| cycles::breathe(air, rate, map, out_len, ctl))
        .collect();
    for (c, (_, new)) in &sung {
        for (o, v) in outs[*c][new.at..].iter_mut().zip(&new.y) {
            *o += v;
        }
    }
    const STEP: usize = 64;
    let gain = |i: usize| (ctl.gain)(map.to_take((i * STEP) as f64)) as f32;
    for out in &mut outs {
        for (i, part) in out.chunks_mut(STEP).enumerate() {
            let (a, b) = (gain(i), gain(i + 1));
            if a != 1.0 || b != 1.0 {
                for (j, v) in part.iter_mut().enumerate() {
                    *v *= a + (b - a) * j as f32 / STEP as f32;
                }
            }
        }
    }
    outs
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
        let out = render(&[&x], rate, &m, &TimeMap::identity(), x.len(), &ctl);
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

    /// A throat's level at `f` Hz: two formants on a falling slope.
    fn throat(f: f64) -> f64 {
        let peak = |c: f64, b: f64| 1.0 / (1.0 + ((f - c) / b).powi(2));
        (0.05 + peak(700.0, 150.0) + 0.6 * peak(1800.0, 200.0)) * 200.0 / f
    }

    /// Two seconds of that throat holding `f0`, and white breath.
    fn hum(f0: f64, breath: f32, rate: f32) -> Vec<f32> {
        let mut seed = 1u32;
        (0..2 * rate as usize)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let t = i as f64 / rate as f64;
                let tone: f64 = (1..=(5000.0 / f0) as usize)
                    .map(|k| throat(k as f64 * f0) * (2.0 * PI * k as f64 * f0 * t).cos())
                    .sum();
                0.1 * tone as f32 + breath * (seed as f32 / u32::MAX as f32 - 0.5)
            })
            .collect()
    }

    /// The middle of a take that holds `f0`, sung again.
    fn again(x: &[f32], f0: f64, rate: f32, ratio: f64, stretch: f64) -> Vec<f32> {
        let end = x.len() as f64;
        let m = marks(x, rate, &|_| f0, &[(1000.0, end - 1000.0)]);
        let map = TimeMap {
            knots: vec![(0.0, 0.0), (stretch * end, end)],
        };
        let ctl = Controls {
            ratio: &|_| ratio,
            formant: &|_| 1.0,
            gain: &|_| 1.0,
        };
        render(&[x], rate, &m, &map, (stretch * end) as usize, &ctl).remove(0)
    }

    #[test]
    fn a_new_pitch_comes_from_the_same_throat() {
        let rate = 44100.0;
        let f0 = 150.0;
        let x = hum(f0, 0.0, rate);
        for cents in [-500.0, -50.0, 50.0, 500.0] {
            let ratio = 2f64.powf(cents / 1200.0);
            let y = again(&x, f0, rate, ratio, 1.0);
            // each harmonic's level over half a second, against the throat
            let part = &y[y.len() / 2..y.len() / 2 + 22050];
            let off: Vec<f64> = (1..=(4000.0 / (f0 * ratio)) as usize)
                .map(|k| {
                    let f = k as f64 * f0 * ratio;
                    let (mut c, mut s) = (0.0, 0.0);
                    for (i, &v) in part.iter().enumerate() {
                        let a = 2.0 * PI * i as f64 / 22050.0;
                        let w = v as f64 * (1.0 - a.cos());
                        let p = 2.0 * PI * f * i as f64 / rate as f64;
                        c += w * p.cos();
                        s += w * p.sin();
                    }
                    20.0 * ((c * c + s * s).sqrt() / 11025.0 / (0.1 * throat(f))).log10()
                })
                .collect();
            let mean = off.iter().sum::<f64>() / off.len() as f64;
            let rms = (off.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / off.len() as f64).sqrt();
            assert!(rms < 1.0, "{} cents: harmonics {:.2} dB off", cents, rms);
        }
    }

    #[test]
    fn stretched_breath_does_not_repeat_itself() {
        let rate = 44100.0;
        let f0 = 210.0; // 210 samples a cycle
        let x = hum(f0, 0.2, rate);
        let y = again(&x, f0, rate, 1.0, 1.6);
        // what is left of each cycle without the mean of the nine around it
        let t = 210;
        let left: Vec<f32> = (20000..100000)
            .map(|i| y[i] - (0..9).map(|k| y[i + k * t - 4 * t]).sum::<f32>() / 9.0)
            .collect();
        let dot = |lag: usize| left.iter().zip(&left[lag..]).map(|(a, b)| a * b).sum::<f32>();
        let repeats = dot(t) / dot(0);
        assert!(repeats < 0.05, "a cycle later the breath is {:.2} the same", repeats);
    }
}
