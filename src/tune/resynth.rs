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
// stretches the grain is read at tau itself and the marks keep their
// analysis spacing. Where the clock runs slower than sung, that would lay
// nearly the same noise every 5 ms, a buzz: there it is read on as it was
// sung and jumps back now and then, by amounts that keep changing, the last
// time to where it gets to the end together with the clock ([`Held`]). Two different pieces of noise are laid together so that
// their powers add up ([`alike_where_they_meet`]), as halves that sum to
// one would lose 1.3 dB. Every voiced run starts at its own place on
// the output clock: a corrected phrase ends up to half a period off the
// marks, and without that start every later phrase would come out as much
// too early or late. Half-windows are raised cosines whose
// neighbours' halves sum to exactly one where both read the same place, so
// with no pitch or time change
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

/// Held noise is read up to so many grains (of 5 ms) ahead of the clock,
const AHEAD: f64 = 8.0;
/// and jumps back by at least so many, and by at most twice [`AHEAD`].
const BACK: f64 = 4.0;
/// Noise whose level changes by so many dB within two grains is two sounds.
const STEP_DB: f64 = 10.0;

/// Place analysis marks. `f0_at(sample)` is the local f0 in Hz, 0 where
/// unvoiced (the caller decides voicing, bridged gaps included).
pub fn marks(x: &[f32], rate: f32, f0_at: &dyn Fn(f64) -> f64, runs: &[(f64, f64)]) -> Vec<Mark> {
    let n = x.len() as f64;
    let mut search = Search::default();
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
            let (mut best, best_c) = search.next(x, m, c, p);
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
        align_to_closures(x, &mut ms, rate);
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

/// The take between its samples, on straight lines; silence outside it.
fn at(x: &[f32], i: f64) -> f64 {
    // (rounded down by hand: `floor` is a call on a plain x86-64)
    let k = i as isize;
    let k = k - (k as f64 > i) as isize;
    let f = i - k as f64;
    // (a place before the take is a huge one as usize, so outside too)
    let g = |j: isize| x.get(j as usize).map_or(0.0, |v| *v as f64);
    g(k) * (1.0 - f) + g(k + 1) * f
}

/// Candidates [`alike`] weighs in one go.
const LANES: usize = 8;

/// How alike the stretch `a` (of energy `aa`) is to `L` stretches of `b`
/// that begin one sample apart: normalized cross-correlation, reading `b`
/// every `step` samples. Every candidate has its own sums, added up in the
/// order of time, so `L` changes the speed and no bit of the result.
fn alike<const L: usize>(a: &[f64], aa: f64, b: &[f64], step: usize) -> [f64; L] {
    let (mut ab, mut bb) = ([0.0f64; L], [0.0f64; L]);
    for (a, b) in a.iter().zip(b.windows(L).step_by(step)) {
        for l in 0..L {
            ab[l] += a * b[l];
            bb[l] += b[l] * b[l];
        }
    }
    std::array::from_fn(|l| {
        if aa > 0.0 && bb[l] > 0.0 {
            ab[l] / (aa * bb[l]).sqrt()
        } else {
            0.0
        }
    })
}

/// The search for a run's next mark, and its tables, kept from mark to mark.
#[derive(Default)]
struct Search {
    /// The period around the last mark.
    a: Vec<f64>,
    /// The take around the predicted mark, as far as any candidate reads.
    b: Vec<f64>,
    /// How alike each candidate is.
    like: Vec<f64>,
}

impl Search {
    /// The place within a quarter of the period `p` around `c` where the take
    /// is most like itself around `m`, and how alike it is there.
    ///
    /// The candidates are whole samples apart, so all of them read the take
    /// at the same places between its samples, and one table serves them all.
    /// A double holds places evenly spaced only between two powers of two.
    /// There a whole sample is an even number of steps, so all candidates
    /// are rounded alike, ties too. Where the table would reach across a
    /// power of two (some twenty marks in a take of minutes), each candidate
    /// reads for itself. That way the marks are to the bit those of a search
    /// that reads everything anew each time.
    fn next(&mut self, x: &[f32], m: f64, c: f64, p: f64) -> (f64, f64) {
        let Search { a, b, like } = self;
        let half = (p * 0.5).max(4.0);
        let reach = (p * 0.25).max(2.0).round();
        let step = if p > 400.0 { 2 } else { 1 };
        let count = (2.0 * half) as usize / step + 1;
        let u = |k: usize| (k * step) as f64 - half;
        a.clear();
        a.extend((0..count).map(|k| at(x, m + u(k))));
        let a: &[f64] = a;
        let aa = a.iter().fold(0.0, |sum, a| sum + a * a);

        // one candidate more at each end, for the parabola
        let candidates = 2 * reach as usize + 3;
        let place = |i: usize| c + (i as f64 - reach - 1.0);
        let from = place(0) - half;
        let to = place(candidates) + half;
        let even = from.to_bits() >> 52 == to.to_bits() >> 52;
        let alone = |b: &mut Vec<f64>, place: f64| -> f64 {
            b.clear();
            b.extend((0..count).map(|k| at(x, place + u(k))));
            alike::<1>(a, aa, b, 1)[0]
        };
        like.clear();
        if even {
            let len = (count - 1) * step + candidates + LANES;
            b.clear();
            b.extend((0..len).map(|j| at(x, from + j as f64)));
            for i in (0..candidates).step_by(LANES) {
                like.extend(alike::<LANES>(a, aa, &b[i..], step));
            }
        } else {
            like.extend((0..candidates).map(|i| alone(b, place(i))));
        }

        let mut i = reach as usize + 1;
        let mut best_c = f64::MIN;
        for (k, &v) in like.iter().enumerate().take(candidates - 1).skip(1) {
            if v > best_c {
                (i, best_c) = (k, v);
            }
        }
        let mut best = place(i);
        // parabolic refinement on the integer grid
        let (l, r) = if even {
            (like[i - 1], like[i + 1])
        } else {
            (alone(b, best - 1.0), alone(b, best + 1.0))
        };
        let den = l - 2.0 * best_c + r;
        if den < 0.0 {
            best += (0.5 * (l - r) / den).clamp(-0.5, 0.5);
        }
        (best, best_c)
    }
}

/// Move a run's marks, all by the same share of a period, onto the
/// glottal closures: the sharpest change in each cycle (the largest
/// squared derivative, lightly smoothed), where a cycle's energy starts.
/// The marks keep their spacing, so the grains still match cycle to cycle;
/// centered on the closure, a grain's window peaks on the pulse and its
/// tapers fall on the quiet end of the period, which is where lowering
/// leaves the gaps between grains. Left alone when the closures do not
/// sit at one phase (circular mean resultant under 0.3).
fn align_to_closures(x: &[f32], ms: &mut [f64], rate: f32) {
    if ms.len() < 3 {
        return;
    }
    let smooth = ((0.00025 * rate as f64).round() as isize).max(1);
    let d2 = |i: isize| -> f64 {
        let mut acc = 0.0;
        for j in i - smooth..=i + smooth {
            if j >= 1 && (j as usize) < x.len() {
                let d = (x[j as usize] - x[j as usize - 1]) as f64;
                acc += d * d;
            }
        }
        acc
    };
    let (mut cs, mut sn) = (0.0f64, 0.0f64);
    let mut count = 0usize;
    for k in 0..ms.len() - 1 {
        let p = ms[k + 1] - ms[k];
        if p < 4.0 {
            continue;
        }
        let m = ms[k].round() as isize;
        let half = (p * 0.5) as isize;
        let mut best = m;
        let mut best_v = f64::MIN;
        for i in m - half..m + half {
            let v = d2(i);
            if v > best_v {
                best_v = v;
                best = i;
            }
        }
        let th = 2.0 * PI * (best - m) as f64 / p;
        cs += th.cos();
        sn += th.sin();
        count += 1;
    }
    if count == 0 {
        return;
    }
    let r = (cs * cs + sn * sn).sqrt() / count as f64;
    if r < 0.3 {
        return;
    }
    let phase = sn.atan2(cs) / (2.0 * PI);
    let n = ms.len();
    let mean_p = (ms[n - 1] - ms[0]) / (n - 1) as f64;
    for m in ms.iter_mut() {
        *m += phase * mean_p;
    }
    // keep them in order and in the take
    for k in 1..n {
        if ms[k] <= ms[k - 1] + 1.0 {
            ms[k] = ms[k - 1] + 1.0;
        }
    }
    for m in ms.iter_mut() {
        *m = m.clamp(0.0, (x.len() - 1) as f64);
    }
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
    /// The stretch of the take that sounds at `out`, if it runs slower than sung, and
    /// where in it to read on as sung to get to its end together with the clock.
    fn held(&self, out: f64) -> Option<((f64, f64), f64)> {
        let i = self.knots.partition_point(|k| k.0 <= out);
        let ((o0, t0), (o1, t1)) = (*self.knots.get(i.checked_sub(1)?)?, *self.knots.get(i)?);
        (t1 - t0 < (o1 - o0) * (1.0 - 1e-9)).then_some(((t0, t1), t1 - (o1 - out)))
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
    voiced: bool,
    t: f64,
    src: f64,
    cap_l: f64,
    cap_r: f64,
    k: f64,
    gain: f64,
}

/// The last grain of held noise, and how often it has jumped back since it began.
struct Held {
    t: f64,
    src: f64,
    jumps: u32,
}

impl Held {
    /// Where the grain at `t` is read, with the clock at `tau`: on from the grain
    /// before, in the steady sound between `from` and `to` that the clock is in. From
    /// `home` on there is no more jump to the end.
    fn read(&mut self, channels: &[&[f32]], t: f64, tau: f64, (from, to): (f64, f64), home: f64, grain: f64) -> f64 {
        let level = |i: isize| {
            let at = from + i as f64 * grain;
            let (a, b) = ((at - grain).max(0.0) as usize, (at + grain).max(0.0) as usize);
            let power = |c: &&[f32]| c[a.min(c.len())..b.min(c.len())].iter().map(|v| (v * v) as f64).sum::<f64>();
            10.0 * (channels.iter().map(power).sum::<f64>() + 1e-9).log10()
        };
        let steady = |i: isize| (level(i + 1) - level(i - 1)).abs() < STEP_DB;
        let reach = 2 * AHEAD as isize;
        let now = ((tau - from) / grain) as isize;
        let last = ((to - from) / grain) as isize;
        let mut a = now;
        while a > 0 && now - a < reach && steady(a) {
            a -= 1;
        }
        let mut b = now + 1;
        while b < last && b - now < reach && steady(b) {
            b += 1;
        }
        // a grain reads one spacing to both sides
        let first = from + (a + 1) as f64 * grain;
        let end = (from + (b - 1) as f64 * grain).min(to - grain);
        let on = self.src + (t - self.t);
        self.src = if (on - home).abs() < 1e-3 {
            home
        } else if end - first < grain || on < first {
            tau
        } else if on > end.min(tau + AHEAD * grain) && home >= first {
            home
        } else if on > end.min(tau + AHEAD * grain) {
            self.jumps += 1;
            let room = on - first;
            let (least, most) = ((BACK * grain).min(0.5 * room), (2.0 * AHEAD * grain).min(room));
            // the golden ratio never comes back to the same amount
            on - least - (most - least) * (self.jumps as f64 * 0.618_033_988_75).fract()
        } else {
            on
        };
        self.t = t;
        self.src
    }
}

/// How alike two grains of noise are where they overlap, 0 to 1. Voiced ones, and two that
/// read the same place, count as the same sound.
fn alike_where_they_meet(channels: &[&[f32]], a: &Grain, b: &Grain) -> f64 {
    let on = a.src + (b.t - a.t) * a.k;
    if a.voiced || b.voiced || (a.k == b.k && (on - b.src).abs() < 1e-6) {
        return 1.0;
    }
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for n in a.t.ceil() as usize..b.t.ceil() as usize {
        for ch in channels {
            let x = read(ch, a.src + (n as f64 - a.t) * a.k) as f64;
            let y = read(ch, b.src + (n as f64 - b.t) * b.k) as f64;
            (ab, aa, bb) = (ab + x * y, aa + x * x, bb + y * y);
        }
    }
    (ab / (aa * bb).sqrt().max(1e-20)).clamp(0.0, 1.0)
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
pub(crate) fn read(x: &[f32], pos: f64) -> f32 {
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
        // the first mark of every voiced run, and its place in the output
        let starts: Vec<(usize, f64)> = (1..marks.len())
            .filter(|&i| marks[i].voiced && !marks[i - 1].voiced)
            .map(|i| (i, map.to_out(marks[i].pos)))
            .collect();
        let mut coming = 0;
        let mut t = 0.0f64;
        let mut held: Option<Held> = None;
        let end = out_len as f64;
        while t < end + 1.0 {
            while coming < starts.len() && starts[coming].1 <= t + 1e-6 {
                coming += 1;
            }
            let start = starts.get(coming).copied();
            let tau = map.to_take(t);
            let mut m = nearest(tau);
            if let Some((first, _)) = start {
                m = m.min(first - 1); // not before its place
            }
            let mk = marks[m];
            let (src, cap_l, cap_r, step) = if mk.voiced {
                let r = (ctl.ratio)(mk.pos).clamp(0.25, 4.0);
                let right = spacing(m);
                // back to the pulse before; the breath between two runs has none
                let left = marks[..m]
                    .iter()
                    .rev()
                    .find(|k| k.voiced)
                    .map_or(f64::INFINITY, |k| mk.pos - k.pos);
                (mk.pos, left, right, right / r)
            } else {
                // unvoiced: read where the clock is, keep the analysis spacing
                let s = spacing(m).min(2048.0);
                let src = match map.held(t) {
                    Some(((from, to), home)) => {
                        // nothing of the voices beside it
                        let before = marks[..m].iter().rposition(|k| k.voiced).map_or(0, |i| i + 1);
                        let after = marks[m..].iter().find(|k| k.voiced).map_or(take_len, |k| k.pos);
                        let stretch = (from.max(marks[before].pos), to.min(after));
                        let last = held.get_or_insert(Held { t, src: tau, jumps: 0 });
                        last.read(channels, t, tau, stretch, home, s)
                    }
                    None => {
                        held = None;
                        tau
                    }
                };
                (src, f64::INFINITY, f64::INFINITY, s)
            };
            let k = (ctl.formant)(src).clamp(0.25, 4.0);
            let gain = (ctl.gain)(src);
            grains.push(Grain {
                voiced: mk.voiced,
                t,
                src,
                cap_l,
                cap_r,
                k,
                gain,
            });
            let step = step.max(1.0);
            t = match start {
                Some((_, place)) if place - t < step + 1e-6 => place,
                // two even steps rather than a whole one and a sliver
                Some((_, place)) if !mk.voiced && place - t < 2.0 * step => {
                    t + 0.5 * (place - t)
                }
                _ => t + step,
            };
        }
    }
    let meet = |g: &[Grain]| alike_where_they_meet(channels, &g[0], &g[1]);
    let met: Vec<f64> = grains.windows(2).map(meet).collect();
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
        let before = if gi > 0 { met[gi - 1] } else { 1.0 };
        let after = met.get(gi).copied().unwrap_or(1.0);
        for n in a..b {
            let x = n as f64 - g.t;
            let (mut w, same) = if x < 0.0 {
                (0.5 * (1.0 + (PI * x / l).cos()), before)
            } else {
                (0.5 * (1.0 + (PI * x / r).cos()), after)
            };
            if same < 1.0 {
                // as loud as either of the two pieces, however much they have in common
                let v = 1.0 - w;
                w /= (w * w + v * v + 2.0 * same * w * v).sqrt();
            }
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
    fn an_edit_ends_with_its_phrase() {
        // the first and third phrase go a semitone up; a noisy breath comes
        // before the second, and the fourth follows the third without a rest
        let rate = 48000.0;
        let mut x = voice(196.0, 1.0, rate);
        let peak = x.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        let mut seed = 1u32;
        for v in &mut x[12000..15000] {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            *v = 0.2 * peak * (seed as f32 / u32::MAX as f32 * 2.0 - 1.0);
        }
        let runs = [
            (2000.0, 12000.0),
            (15000.0, 26000.0),
            (29000.0, 38000.0),
            (38000.0, 47000.0),
        ];
        let sung = |p: f64| runs.iter().any(|&(a, b)| (a..b).contains(&p));
        let m = marks(&x, rate, &|p| if sung(p) { 196.0 } else { 0.0 }, &runs);
        let up = |p: f64| {
            if p < 12000.0 || (29000.0..38000.0).contains(&p) {
                2f64.powf(1.0 / 12.0)
            } else {
                1.0
            }
        };
        let one = |_: f64| 1.0;
        let ctl = Controls {
            ratio: &up,
            formant: &one,
            gain: &one,
        };
        let out = render(&[&x], &m, &TimeMap::identity(), x.len(), &ctl);
        let off = |a: usize, b: usize| {
            (a..b).fold(0.0f32, |w, i| w.max((x[i] - out[0][i]).abs())) / peak
        };
        assert!(off(3000, 11000) > 0.1, "the first phrase did not change");
        assert!(off(30000, 37000) > 0.1, "the third phrase did not change");
        // from three periods after each until a period before the next, every
        // sample is the take's, to rounding
        for (a, b) in [(12735, 28755), (38735, x.len())] {
            let rest = off(a, b);
            assert!(rest < 1e-6, "{}..{} off by {} of the peak", a, b, rest);
        }
    }

    /// The search as it was written first: every candidate reads both
    /// stretches anew, one sample after the other.
    fn search_word_for_word(x: &[f32], m: f64, c: f64, p: f64) -> (f64, f64) {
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
        let (l, r) = (corr(best - 1.0), corr(best + 1.0));
        let den = l - 2.0 * best_c + r;
        if den < 0.0 {
            best += (0.5 * (l - r) / den).clamp(-0.5, 0.5);
        }
        (best, best_c)
    }

    #[test]
    fn the_quick_search_finds_the_same_marks_to_the_bit() {
        // a voice with breath in it, long enough to pass sample 65536, and
        // a silence that starts at 60000
        let mut x = voice(196.0, 1.5, 48000.0);
        let mut dice = 1u32;
        for v in x.iter_mut() {
            dice = dice.wrapping_mul(1664525).wrapping_add(1013904223);
            *v += (dice >> 8) as f32 / (1u32 << 24) as f32 * 0.004 - 0.002;
        }
        x[60000..61500].fill(0.0);
        let mut quick = Search::default();
        let mut same = |m: f64, p: f64| {
            let c = m + p;
            let (place, like) = quick.next(&x, m, c, p);
            let (place0, like0) = search_word_for_word(&x, m, c, p);
            assert_eq!(
                (place.to_bits(), like.to_bits()),
                (place0.to_bits(), like0.to_bits()),
                "after {m}, period {p}: {place} ({like}), was {place0} ({like0})"
            );
        };
        // periods of every length a voice has, and shorter and longer ones
        let periods = [5.0, 7.9, 31.7, 48.0, 109.09, 244.898, 399.9, 400.0, 400.1, 873.3];
        for (i, p) in periods.into_iter().enumerate() {
            // anywhere, in the silence, before the take and past its end
            for m in [0.0, 3.3, 5000.123, 23456.789, 60700.5, 71990.25] {
                same(m + i as f64 / 7.0, p);
            }
            // across the powers of two, at every part of the way
            for power in [1024.0, 32768.0, 65536.0] {
                for part in 0..12 {
                    same(power - p * part as f64 * 0.2 + 0.3, p);
                }
            }
        }
    }

    /// `secs` of noise, `x[i]` leaning on `x[i-1]` by `pole`.
    fn noise(secs: f64, rate: f32, pole: f32) -> Vec<f32> {
        let mut rng = crate::rng::Rng::new(5);
        let mut last = 0.0;
        let next = |_| {
            last = pole * last + 0.05 * rng.bipolar();
            last
        };
        (0..(secs * rate as f64) as usize).map(next).collect()
    }

    /// A take without a voice in it, all of it at `speed`.
    fn at_speed(channels: &[&[f32]], rate: f32, speed: f64) -> Vec<Vec<f32>> {
        let long = channels[0].len();
        let out = (long as f64 / speed) as usize;
        let m = marks(channels[0], rate, &|_| 0.0, &[]);
        let map = TimeMap { knots: vec![(0.0, 0.0), (out as f64, long as f64)] };
        let one = |_: f64| 1.0;
        render(channels, &m, &map, out, &Controls { ratio: &one, formant: &one, gain: &one })
    }

    fn power(x: &[f32]) -> f64 {
        x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64
    }

    #[test]
    fn noise_is_as_loud_at_any_speed() {
        let rate = 24000.0;
        for (pole, speeds) in [(0.0, vec![0.3, 0.8, 1.02, 1.25, 2.0]), (0.9, vec![0.98, 1.02])] {
            let x = noise(3.0, rate, pole);
            for speed in speeds {
                let y = at_speed(&[&x], rate, speed);
                let db = 10.0 * (power(&y[0]) / power(&x)).log10();
                assert!(db.abs() < 0.5, "{:.2} dB at {} times its speed, pole {}", db, speed, pole);
            }
        }
    }

    #[test]
    fn held_noise_does_not_buzz() {
        // 100 ms of breath held for 300
        let rate = 24000.0;
        let left = noise(0.1, rate, 0.0);
        let right: Vec<f32> = left.iter().map(|v| 0.5 * v).collect();
        let y = at_speed(&[&left, &right], rate, 1.0 / 3.0);
        for (l, r) in y[0].iter().zip(&y[1]) {
            assert!((0.5 * l - r).abs() < 1e-6, "{} left, {} right", l, r);
        }
        // the same thing three times in the same rhythm, 2.5 to 50 ms apart
        let y = &y[0];
        let mut again = vec![false; y.len()];
        for d in 60..1200 {
            let long = (2 * d).max(240);
            // what is added up to each place: the two together, and one alone
            let (mut both, mut own) = (vec![0.0f64], vec![0.0f64]);
            for i in 0..y.len() {
                both.push(both[i] + y[i] as f64 * y.get(i + d).copied().unwrap_or(0.0) as f64);
                own.push(own[i] + (y[i] as f64).powi(2));
            }
            for i in (0..y.len() - long - d).step_by(120) {
                let dot = both[i + long] - both[i];
                let (a, b) = (own[i + long] - own[i], own[i + d + long] - own[i + d]);
                if dot > 0.5 * (a * b).sqrt() {
                    again[i..i + long].fill(true);
                }
            }
        }
        let share = again.iter().filter(|a| **a).count() as f64 / y.len() as f64;
        assert!(share < 0.5, "{:.2} of it comes three times", share);
    }

    #[test]
    fn a_held_burst_is_played_once() {
        // 50 ms of faint breath, a "t" of 20, 50 ms of breath; held three times as long
        let rate = 24000.0;
        let mut x = noise(0.12, rate, 0.0);
        for (i, v) in x.iter_mut().enumerate() {
            *v *= if (1200..1680).contains(&i) { 1.0 } else { 0.05 };
        }
        let y = at_speed(&[&x], rate, 1.0 / 3.0);
        let loud: Vec<bool> = y[0].chunks(120).map(|c| power(c) > 0.02 * power(&x[1200..1680])).collect();
        let starts = loud.windows(2).filter(|w| !w[0] && w[1]).count();
        assert_eq!(starts, 1, "{:?}", loud);
    }

    #[test]
    fn a_hold_ends_as_it_was_sung() {
        // 100 ms of faint breath held for 300, then a loud one as sung
        let rate = 24000.0;
        let mut x = noise(0.3, rate, 0.0);
        x[..2400].iter_mut().for_each(|v| *v *= 0.3);
        let m = marks(&x, rate, &|_| 0.0, &[]);
        let one = |_: f64| 1.0;
        for held in [6000, 7200, 7777] {
            let out = held + 4800;
            let map = TimeMap { knots: vec![(0.0, 0.0), (held as f64, 2400.0), (out as f64, 7200.0)] };
            let y = render(&[&x], &m, &map, out, &Controls { ratio: &one, formant: &one, gain: &one });
            // the last 15 ms of it, and on into the loud one
            for i in held - 360..held + 240 {
                let sung = x[i + 2400 - held];
                assert!((y[0][i] - sung).abs() < 1e-4, "{} of {}: {} instead of {}", i, held, y[0][i], sung);
            }
        }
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
}
