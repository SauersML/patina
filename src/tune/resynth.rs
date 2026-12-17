// src/tune/resynth.rs
//
// A read head that plays the take at the take's own speed. To move the pitch
// it leaves out a little of the quiet part of every cycle, or plays a little
// of it twice; the pulses, the breath and the throat stay as they were sung.
//
// Analysis marks. In a voiced run the first mark is the run's largest
// sample within its first period; each next mark is predicted one local
// period on (pYIN's f0) and placed where a period-long stretch of signal
// around it best matches the one around the mark before (normalized
// cross-correlation over +/-25% of the period, parabolic refinement).
// Marks are therefore exactly one waveform period apart and sit on the
// same feature of every cycle (a glottal closure instant is one such
// feature; consistency is what matters). In unvoiced stretches (breaths,
// s, t, k, silence) marks are evenly spaced about 5 ms apart. Mark 0 is
// always sample 0.
//
// The way of the head. A cycle that is to be r times as short loses
// 1 - 1/r of its length, one that is to be longer gets that much more, in
// the quiet part before the next pulse, over a crossfade as strong as the
// two places are alike. That takes the head off the clock (the time map's
// take time), so once in every cycle it also asks which cycle to go on in:
// the one it is in, or one that is nearer to the clock, unless that one
// sounds less alike. Where the voiced run ends the head goes back to the
// clock, so consonants, breaths and the next phrase stand where they were
// sung. With nothing asked the output is the take itself.
//
// The colour. The harmonics of the output fall between those that were
// sung, and a cut leaves a trace in each of them. So the output is heard
// again: what each of its harmonics lacks against the level the take has at
// its place, on a smooth line through the levels of the sung harmonics, is
// given back by the shortest filter of that colour (minimum phase), new
// every 256 samples and over within a cycle and a half.
//
// A formant factor k is the speed of the head: formants up by k, and the
// cuts make up for the pitch.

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

/// Taps of the reader to each side of the place it reads, and the steps of
/// its table from one tap to the next.
const SIDE: usize = 12;
const STEPS: usize = 512;

/// Half of a windowed sinc (Blackman), from its middle outwards.
fn sinc_table() -> &'static [f32] {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let side = SIDE as f64;
        (0..=SIDE * STEPS + 1)
            .map(|i| {
                let x = i as f64 / STEPS as f64;
                if x >= side {
                    return 0.0;
                }
                let sinc = if i == 0 { 1.0 } else { (PI * x).sin() / (PI * x) };
                let w = 0.42 + 0.5 * (PI * x / side).cos() + 0.08 * (2.0 * PI * x / side).cos();
                (sinc * w) as f32
            })
            .collect()
    })
}

/// The take at `pos`, between its samples; silence outside it. A read head
/// that runs at `speed` over 1 hears nothing above what still fits.
fn read_at(x: &[f32], pos: f64, speed: f64) -> f32 {
    let k = pos.floor();
    if pos - k < 1e-9 && speed <= 1.0 {
        return x.get(k as isize as usize).copied().unwrap_or(0.0);
    }
    let tab = sinc_table();
    let wide = speed.max(1.0);
    let from = (pos - SIDE as f64 * wide).ceil().max(0.0) as usize;
    let to = (pos + SIDE as f64 * wide).floor().min(x.len() as f64 - 1.0);
    let scale = STEPS as f64 / wide;
    let mut sum = 0.0f32;
    let mut i = from;
    while i as f64 <= to {
        let u = (i as f64 - pos).abs() * scale;
        let j = u as usize;
        let f = (u - j as f64) as f32;
        let w = tab[j] * (1.0 - f) + tab[j + 1] * f;
        sum += w * x[i];
        i += 1;
    }
    sum / wide as f32
}

/// The take at `pos`, between its samples.
#[inline]
pub(super) fn read(x: &[f32], pos: f64) -> f32 {
    read_at(x, pos, 1.0)
}

/// The part of a cycle after which the head may change its place, and the
/// most it goes back in one step: the quiet half before the next pulse.
const QUIET: f64 = 0.45;
const BACK: f64 = 0.5;
/// How much of a cycle a change takes, at most.
const FADE: f64 = 0.5;
/// What an unlike cycle costs against being off the clock.
const UNLIKE: f64 = 1.0;
/// The marks and what follows from them.
struct Cycles<'a> {
    marks: &'a [Mark],
    /// Which voiced run each mark is in.
    run: Vec<Option<usize>>,
}

impl<'a> Cycles<'a> {
    fn new(marks: &'a [Mark]) -> Self {
        let mut n = 0;
        let run = (0..marks.len())
            .map(|i| {
                if !marks[i].voiced {
                    return None;
                }
                n += (i == 0 || !marks[i - 1].voiced) as usize;
                Some(n)
            })
            .collect();
        Cycles { marks, run }
    }
    /// The mark at or before `p`.
    fn at(&self, p: f64) -> usize {
        self.marks.partition_point(|m| m.pos <= p).saturating_sub(1)
    }
    /// From mark `i` to the next.
    fn len(&self, i: usize) -> f64 {
        let i = i.min(self.marks.len().saturating_sub(2));
        match self.marks.get(i + 1) {
            Some(next) => (next.pos - self.marks[i].pos).clamp(8.0, 2048.0),
            None => 256.0,
        }
    }
}

/// Where the read head changed its place: from output sample `t` on, for
/// `len` samples, the take `back` samples further on is still heard, fading.
struct Splice {
    t: usize,
    len: usize,
    back: f64,
    /// How alike the two places are, 0 to 1.
    like: f64,
}

/// The way of the read head through the take.
struct Path {
    at: Vec<f64>,
    speed: Vec<f64>,
    /// How many times higher the voice comes out there.
    ratio: Vec<f64>,
    splices: Vec<Splice>,
}

/// How alike the take is around `p` and `q`, `half` samples to each side:
/// 1 for the same, 0 for no likeness.
fn likeness(x: &[f32], p: f64, q: f64, half: f64) -> f64 {
    let (a, b, h) = (p.round() as isize, q.round() as isize, half as isize);
    let get = |i: isize| x.get(i as usize).map_or(0.0, |v| *v as f64);
    let (mut apart, mut all) = (0.0, 1e-12);
    for k in -h..=h {
        let (u, v) = (get(a + k), get(b + k));
        apart += (u - v) * (u - v);
        all += u * u + v * v;
    }
    (1.0 - apart / all).max(0.0)
}

fn walk(x: &[f32], cycles: &Cycles, map: &TimeMap, out_len: usize, ctl: &Controls) -> Path {
    let marks = cycles.marks;
    let mut path = Path {
        at: Vec::with_capacity(out_len),
        speed: Vec::with_capacity(out_len),
        ratio: Vec::with_capacity(out_len),
        splices: Vec::new(),
    };
    let mut p = map.to_take(0.0);
    let mut home = None; // the run it keeps the cycles of
    let mut asked = usize::MAX; // the cycle it has decided about
    let mut owed = 0.0; // what that one still has to give back
    let mut free = 0; // when the last splice is over
    for t in 0..out_len {
        let clock = map.to_take(t as f64);
        let mut i = cycles.at(p);
        let len = cycles.len(i);
        // the pitch moves by the length of the cycles, the throat by the speed
        let asks = |p: f64, run: Option<usize>| {
            let speed = (ctl.formant)(p).clamp(0.25, 4.0);
            (run.map_or(speed, |_| (ctl.ratio)(p).clamp(0.25, 4.0)), speed)
        };
        let (mut ratio, mut speed) = asks(p, cycles.run[i]);
        // the part of every cycle to leave out (below 0: to play twice)
        let skip = 1.0 - speed / ratio;
        let slip = p - clock;
        let on_time = slip.abs() < 1e-3;
        if on_time {
            home = cycles.run[i];
        }
        if (!on_time || skip != 0.0) && t >= free {
            let mut to = None;
            let mut fade = len;
            if cycles.run[i].is_none() || cycles.run[i] != home {
                // out of its run: back to the clock
                to = Some(clock);
            } else {
                // once a cycle, and again while it still owes
                let first = asked != i;
                let skip = if first { skip } else { owed };
                let step = skip.max(-BACK);
                let quiet = (QUIET - step.min(0.0)).min(2.0 * QUIET * (1.0 - skip.max(0.0)));
                if (first || owed != 0.0) && p - marks[i].pos >= quiet * len {
                    asked = i;
                    owed = skip - step;
                    let within = p - marks[i].pos + step * len;
                    if !first || step != 0.0 {
                        to = Some(p + step * len);
                    }
                    if first {
                        // which cycle to go on in? one near the clock that
                        // sounds alike
                        let near = cycles.at(clock - within + 0.5 * len);
                        let mut best = ((p + step * len - clock) / len).powi(2);
                        for j in near.saturating_sub(1)..=(near + 1).min(marks.len() - 1) {
                            if j == i || cycles.run[j] != home {
                                continue;
                            }
                            let q = marks[j].pos + within;
                            let off = ((q - clock) / len).powi(2) + 0.02;
                            if off < best {
                                let cost = off + UNLIKE * (1.0 - likeness(x, p, q, 0.5 * len));
                                if cost < best {
                                    best = cost;
                                    to = Some(q);
                                    asked = j;
                                }
                            }
                        }
                    }
                    // over before the next pulse
                    let room = FADE.min(1.0 - quiet - step.max(0.0));
                    fade = room.max(0.1) * len / speed;
                }
            }
            if let Some(q) = to {
                let n = (fade as usize).max(8);
                path.splices.push(Splice {
                    t,
                    len: n,
                    back: p - q,
                    like: likeness(x, p, q, 0.5 * len),
                });
                free = t + n;
                p = q;
                i = cycles.at(p);
                if cycles.run[i].is_none() || cycles.run[i] != home {
                    home = cycles.run[i];
                    (ratio, speed) = asks(p, home);
                }
            }
        }
        path.ratio.push(ratio);
        path.at.push(p);
        path.speed.push(speed);
        p += speed;
    }
    path
}

fn play(x: &[f32], path: &Path) -> Vec<f32> {
    let mut y: Vec<f32> = path
        .at
        .iter()
        .zip(&path.speed)
        .map(|(&p, &s)| read_at(x, p, s))
        .collect();
    for s in &path.splices {
        for (k, y) in y.iter_mut().skip(s.t).take(s.len).enumerate() {
            let old = 0.5 + 0.5 * (PI * k as f64 / s.len as f64).cos();
            let new = 1.0 - old;
            // as strong as either of them, however alike the two are
            let g = 1.0 / (old * old + new * new + 2.0 * old * new * s.like).sqrt();
            let was = read_at(x, path.at[s.t + k] + s.back, path.speed[s.t + k]);
            *y = (g * (new * *y as f64 + old * was as f64)) as f32;
        }
    }
    y
}

/// Samples from one of the throat's filters to the next, and the length of
/// its transforms.
const HOP: usize = 256;
const SIZE: usize = 2048;
/// Pieces to each side whose levels a filter averages: breath makes the
/// levels of one place uneven.
const AROUND: usize = 3;
/// Cycles after which a filter has ended.
const LASTS: f64 = 1.5;
const COLOUR: f32 = 1.0;

/// The level of every harmonic around `p` in a voice of period `len`, in
/// nepers, heard for `half` samples to each side.
fn levels(x: &[f32], p: f64, len: f64, half: f64) -> Vec<f32> {
    let half = half as isize;
    let n = (2 * half as usize + 2).next_power_of_two().max(4096);
    let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mid = p.round() as isize;
    for k in -half..=half {
        let w = 0.5 + 0.5 * (PI * k as f64 / (half + 1) as f64).cos();
        re[(k + half) as usize] = x.get((mid + k) as usize).map_or(0.0, |v| v * w as f32);
    }
    crate::spectral::fft(&mut re, &mut im, false);
    let power = |f: f64| {
        let i = (f as usize).min(n / 2 - 1);
        let d = (f - i as f64) as f32;
        let e = |i: usize| re[i] * re[i] + im[i] * im[i];
        e(i) * (1.0 - d) + e(i + 1) * d
    };
    (1..=(0.5 * len) as usize)
        .map(|k| {
            // the strongest place within a tenth of the way to the next one
            let line = (-2..=2).map(|d| power((k as f64 + 0.05 * d as f64) * n as f64 / len));
            0.5 * (line.fold(0.0, f32::max) + 1e-14).ln()
        })
        .collect()
}

/// A smooth line through `v`, whose first value belongs to 1 (Catmull-Rom),
/// level beyond its ends.
fn between(v: &[f32], at: f64) -> f32 {
    let at = (at - 1.0).clamp(0.0, v.len() as f64 - 1.0);
    let i = at as usize;
    let d = (at - i as f64) as f32;
    let get = |j: usize| v[j.min(v.len() - 1)];
    let (a, b, c, e) = (get(i.saturating_sub(1)), get(i), get(i + 1), get(i + 2));
    b + 0.5 * d * (c - a + d * (2.0 * a - 5.0 * b + 4.0 * c - e + d * (3.0 * (b - c) + e - a)))
}

/// The shortest filter (minimum phase) that raises harmonic n of a voice of
/// period `len` by `lacks[n - 1]` nepers. Over within LASTS cycles, so that
/// it never rings on into what comes after the voice. Its spectrum, less the
/// one of no filter.
fn filter(lacks: &[f32], len: f64) -> (Vec<f32>, Vec<f32>) {
    let (mut re, mut im) = (vec![0.0f32; SIZE], vec![0.0f32; SIZE]);
    for k in 0..=SIZE / 2 {
        re[k] = between(lacks, k as f64 * len / SIZE as f64).clamp(-2.8, 2.8);
        re[(SIZE - k) % SIZE] = re[k];
    }
    crate::spectral::fft(&mut re, &mut im, true);
    // the cepstrum, folded to one side and without what is finer than the
    // harmonics
    let taper = |x: f64| (0.5 + 0.5 * (PI * x.clamp(0.0, 1.0)).cos()) as f32;
    let most = SIZE - 2 * HOP;
    let c: Vec<f32> = (0..((2.0 * len) as usize).min(most))
        .map(|q| if q == 0 { re[0] } else { 2.0 * q as f32 * re[q] * taper(q as f64 / (2.0 * len)) })
        .collect();
    let mut h: Vec<f32> = vec![c[0].exp()];
    for n in 1..((LASTS * len) as usize).min(most) {
        let sum: f32 = (1..=n.min(c.len() - 1)).map(|k| c[k] * h[n - k]).sum();
        h.push(sum / n as f32);
    }
    re.fill(0.0);
    im.fill(0.0);
    for (n, h) in h.iter().enumerate() {
        re[n] = h * taper(2.0 * n as f64 / (LASTS * len) - 1.0);
    }
    re[0] -= 1.0;
    crate::spectral::fft(&mut re, &mut im, false);
    (re, im)
}

/// The filters that give the output `y` the take's own colour, one every HOP
/// samples; None where nothing was asked.
fn throat(
    x: &[f32],
    y: &[f32],
    cycles: &Cycles,
    path: &Path,
) -> Vec<Option<(Vec<f32>, Vec<f32>)>> {
    // the place in the take, the ratio and the throat's factor, every HOP
    let places: Vec<(f64, f64, f64)> = (0..path.at.len().div_ceil(HOP) + 1)
        .map(|i| {
            let t = (i * HOP).min(path.at.len() - 1);
            (path.at[t], path.ratio[t], path.speed[t])
        })
        .collect();
    let run = |i: usize| cycles.run[cycles.at(places[i].0)];
    let len = |i: usize| cycles.len(cycles.at(places[i].0));
    let asked = |i: usize| places[i].1 != 1.0 || places[i].2 != 1.0;
    // what each harmonic lacks: the level the take has at its place, less
    // its own, both heard through the same window
    let lacks: Vec<Vec<f32>> = (0..places.len())
        .map(|i| {
            if !(i.saturating_sub(AROUND)..=(i + AROUND).min(places.len() - 1)).any(asked) {
                return Vec::new();
            }
            let ((p, ratio, formant), len) = (places[i], len(i));
            let half = 1.5 * len * (1.0 / ratio).max(1.0);
            let sung = levels(x, p, len, half);
            levels(y, (i * HOP) as f64, len / ratio, half)
                .iter()
                .enumerate()
                .map(|(n, l)| between(&sung, (n + 1) as f64 * ratio / formant) - l)
                .collect()
        })
        .collect();
    (0..places.len())
        .map(|i| {
            if !asked(i) {
                return None;
            }
            let mut mean = vec![0.0f32; lacks[i].len()];
            let mut share = 0.0;
            for j in i.saturating_sub(AROUND)..=(i + AROUND).min(places.len() - 1) {
                if run(j) == run(i) {
                    let w = 1.0 - i.abs_diff(j) as f32 / (AROUND + 1) as f32;
                    mean.truncate(lacks[j].len());
                    mean.iter_mut().zip(&lacks[j]).for_each(|(m, l)| *m += w * l);
                    share += w;
                }
            }
            mean.iter_mut().for_each(|m| *m *= COLOUR / share);
            Some(filter(&mean, len(i) / places[i].1))
        })
        .collect()
}

/// Lay the throat's filters over one or two channels: each adds what it
/// changes in the 2 * HOP samples around its place.
fn colour(y: &mut [Vec<f32>], filters: &[Option<(Vec<f32>, Vec<f32>)>]) {
    let len = y[0].len();
    let dry: Vec<Vec<f32>> = y.to_vec();
    let window: Vec<f32> = (0..2 * HOP)
        .map(|k| (0.5 - 0.5 * (PI * k as f64 / HOP as f64).cos()) as f32)
        .collect();
    for (i, h) in filters.iter().enumerate() {
        let Some((hr, hi)) = h else { continue };
        let from = (i * HOP) as isize - HOP as isize;
        let piece = |c: &Vec<f32>| -> Vec<f32> {
            let mut p: Vec<f32> = (from..)
                .zip(&window)
                .map(|(t, w)| c.get(t as usize).map_or(0.0, |v| v * w))
                .collect();
            p.resize(SIZE, 0.0);
            p
        };
        let mut re = piece(&dry[0]);
        let mut im = dry.get(1).map_or_else(|| vec![0.0; SIZE], piece);
        crate::spectral::fft(&mut re, &mut im, false);
        for k in 0..SIZE {
            (re[k], im[k]) = (re[k] * hr[k] - im[k] * hi[k], re[k] * hi[k] + im[k] * hr[k]);
        }
        crate::spectral::fft(&mut re, &mut im, true);
        for (y, add) in y.iter_mut().zip([&re, &im]) {
            for (t, add) in (from..len as isize).zip(add) {
                if t >= 0 {
                    y[t as usize] += add;
                }
            }
        }
    }
}

/// Render every channel of the take along one way of the read head.
pub fn render(
    channels: &[&[f32]],
    marks: &[Mark],
    map: &TimeMap,
    out_len: usize,
    ctl: &Controls,
) -> Vec<Vec<f32>> {
    if channels.is_empty() || marks.is_empty() || out_len == 0 {
        return channels.iter().map(|_| vec![0.0; out_len]).collect();
    }
    let mean = |of: &[&[f32]]| -> Vec<f32> {
        (0..of[0].len()).map(|i| of.iter().map(|c| c[i]).sum::<f32>() / of.len() as f32).collect()
    };
    let mono = mean(channels);
    let cycles = Cycles::new(marks);
    let path = walk(&mono, &cycles, map, out_len, ctl);
    let mut outs: Vec<Vec<f32>> = channels.iter().map(|x| play(x, &path)).collect();
    let heard = mean(&outs.iter().map(Vec::as_slice).collect::<Vec<_>>());
    let filters = throat(&mono, &heard, &cycles, &path);
    for pair in outs.chunks_mut(2) {
        colour(pair, &filters);
    }
    for y in &mut outs {
        for (y, &p) in y.iter_mut().zip(&path.at) {
            *y *= (ctl.gain)(p) as f32;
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
