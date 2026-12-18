// src/tune/notes.rs
//
// Notes from a pitch track, the way Melodyne shows them as blobs: each
// note has a pitch center (the center of gravity of its pitch), a slow
// drift around it and a fast modulation (vibrato) on top.
//
// - Voiced runs: pYIN's voiced frames, gaps of up to 30 ms bridged (a
//   voiced consonant or a glottal stop inside a phrase).
// - Inside a run the pitch in cents is smoothed by a moving average run
//   twice over 160 ms (a triangle 320 ms wide). Its first zero sits at
//   6.25 Hz and it passes 9% of a 5 Hz vibrato, so the smoothed line is
//   the drift and what is left is the vibrato.
// - The smoothed line is cut into notes by an optimal piecewise-constant
//   fit (dynamic programming): a new note costs as much as a 60-cent step
//   held 100 ms either side would save in squared error, so a sung step
//   of a semitone or more splits and drift or vibrato does not. Pieces
//   under 60 ms are transitions and join a neighbour; neighbours closer
//   than 40 cents merge. The notes' own slow lines are then smoothed
//   inside each note alone (the window shrinking at its edges), so a step
//   into the next note is not read as drift or vibrato.
// - A note sung again on the same pitch splits where the level dips and
//   comes back (`sung_again`).
//
// Per note: the center is the level-weighted mean of the smoothed line
// over the note's core (its middle, transitions left out); drift is the
// smoothed line's span over the core; vibrato rate is half the zero
// crossings of the fast part per second, its extent the amplitude
// (sqrt 2 x r.m.s.) in cents, reported when the rate is 3.5-9 Hz and the
// extent over 12 cents.

use super::pyin::PitchTrack;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Frames [a, b) of the pitch track.
    pub a: usize,
    pub b: usize,
    /// Seconds in the take.
    pub start: f64,
    pub end: f64,
    /// Pitch center, cents (MIDI x 100: A4 = 6900).
    pub center: f64,
    /// Span of the slow line over the core, cents.
    pub drift: f64,
    /// Vibrato rate (Hz) and extent (+/- cents), when there is one.
    pub vibrato: Option<(f64, f64)>,
    /// Level, dBFS r.m.s. over the note.
    pub level_db: f64,
    /// Sung legato from the note before (no unvoiced gap between).
    pub joined: bool,
}

impl Note {
    pub fn len(&self) -> f64 {
        self.end - self.start
    }
}

/// Does `from..to` (take seconds, or one moment) name the note sung from
/// `start` to `end`? It does when the shorter of the two has its middle
/// inside the longer. So a note's own start and end still name it when its
/// borders are heard elsewhere, both halves of it when it is heard as two,
/// and the whole when it is heard as one with its neighbour.
pub fn names(from: f64, to: f64, start: f64, end: f64) -> bool {
    if end - start <= to - from {
        (from..=to).contains(&(0.5 * (start + end)))
    } else {
        (start..end).contains(&(0.5 * (from + to)))
    }
}

/// The curves notes are cut from, per frame of the track.
#[derive(Clone, Debug, Default)]
pub struct Curves {
    /// Pitch in cents where voiced (bridged gaps filled), NaN elsewhere.
    pub pitch: Vec<f64>,
    /// The slow line (drift), NaN outside voiced runs.
    pub slow: Vec<f64>,
}

const BRIDGE_S: f64 = 0.030;
const MIN_RUN_S: f64 = 0.030;
const SMOOTH_S: f64 = 0.160;
const MIN_NOTE_S: f64 = 0.060;
const MERGE_CENTS: f64 = 40.0;
const STEP_CENTS: f64 = 60.0;
const STEP_HOLD_S: f64 = 0.100;

/// Centered moving average over `w` frames, shrinking at the edges.
pub(crate) fn moving_average(x: &[f64], w: usize) -> Vec<f64> {
    let n = x.len();
    let h = w / 2;
    let mut pre = vec![0.0; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + x[i];
    }
    (0..n)
        .map(|i| {
            let a = i.saturating_sub(h);
            let b = (i + h + 1).min(n);
            (pre[b] - pre[a]) / (b - a) as f64
        })
        .collect()
}

/// Voiced runs [a, b) with short gaps bridged.
pub fn voiced_runs(track: &PitchTrack) -> Vec<(usize, usize)> {
    let bridge = (BRIDGE_S / track.hop).round() as usize;
    let min_run = (MIN_RUN_S / track.hop).round() as usize;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut j = 0;
    let n = track.len();
    while j < n {
        if !track.voiced(j) {
            j += 1;
            continue;
        }
        let a = j;
        while j < n && track.voiced(j) {
            j += 1;
        }
        let b = j;
        match runs.last_mut() {
            Some(last) if a - last.1 <= bridge => last.1 = b,
            _ => runs.push((a, b)),
        }
    }
    runs.retain(|&(a, b)| b - a >= min_run);
    runs
}

/// Fill the pitch over bridged gaps by linear interpolation, in cents.
pub fn curves(track: &PitchTrack, runs: &[(usize, usize)]) -> Curves {
    let n = track.len();
    let mut pitch = vec![f64::NAN; n];
    let mut slow = vec![f64::NAN; n];
    let w = ((SMOOTH_S / track.hop).round() as usize) | 1;
    for &(a, b) in runs {
        let mut p: Vec<f64> = (a..b)
            .map(|j| {
                if track.voiced(j) {
                    super::pyin::cents_of(track.f0[j])
                } else {
                    f64::NAN
                }
            })
            .collect();
        // interpolate holes
        let mut last: Option<usize> = None;
        for i in 0..p.len() {
            if p[i].is_nan() {
                continue;
            }
            if let Some(l) = last {
                if i > l + 1 {
                    for k in l + 1..i {
                        let t = (k - l) as f64 / (i - l) as f64;
                        p[k] = p[l] + t * (p[i] - p[l]);
                    }
                }
            }
            last = Some(i);
        }
        // edges (a run starts and ends voiced, but be safe)
        let first = p.iter().position(|v| !v.is_nan()).unwrap_or(0);
        for k in 0..first {
            p[k] = p[first];
        }
        let lastv = p.iter().rposition(|v| !v.is_nan()).unwrap_or(0);
        for k in lastv + 1..p.len() {
            p[k] = p[lastv];
        }
        let s = moving_average(&moving_average(&p, w), w);
        for (i, j) in (a..b).enumerate() {
            pitch[j] = p[i];
            slow[j] = s[i];
        }
    }
    Curves { pitch, slow }
}

/// Optimal piecewise-constant segmentation of `y` with a cost per
/// segment and a minimum length; returns segment starts (first is 0).
fn segment(y: &[f64], penalty: f64, min_len: usize, max_len: usize) -> Vec<usize> {
    let n = y.len();
    if n == 0 {
        return vec![0];
    }
    let mut s1 = vec![0.0f64; n + 1];
    let mut s2 = vec![0.0f64; n + 1];
    for i in 0..n {
        s1[i + 1] = s1[i] + y[i];
        s2[i + 1] = s2[i] + y[i] * y[i];
    }
    let sse = |a: usize, b: usize| {
        let m = (b - a) as f64;
        let s = s1[b] - s1[a];
        (s2[b] - s2[a] - s * s / m).max(0.0)
    };
    let mut best = vec![f64::INFINITY; n + 1];
    let mut from = vec![0usize; n + 1];
    best[0] = 0.0;
    for b in 1..=n {
        let lo = b.saturating_sub(max_len);
        for a in lo..b {
            let len = b - a;
            // a short piece only where nothing else fits (the run's edges)
            if len < min_len && !(a == 0 && b == n) {
                continue;
            }
            if !best[a].is_finite() {
                continue;
            }
            let c = best[a] + sse(a, b) + penalty;
            if c < best[b] {
                best[b] = c;
                from[b] = a;
            }
        }
    }
    if !best[n].is_finite() {
        return vec![0];
    }
    let mut cuts = Vec::new();
    let mut b = n;
    while b > 0 {
        let a = from[b];
        cuts.push(a);
        b = a;
    }
    cuts.reverse();
    cuts
}

/// A dip in level this deep, seen from this far on either side, can be a
/// new syllable; from DIP_SURE_DB on it always is.
const DIP_DB: f64 = 5.0;
const DIP_SURE_DB: f64 = 10.0;
const DIP_S: f64 = 0.200;

/// Where a note held on one pitch is sung again ("How I" on one note): the
/// frames where its notes start, the first one 0.
///
/// Strong vibrato makes the level dip too, once a cycle. So a dip has to be
/// twice as deep as any other 90 to 300 ms away, or DIP_SURE_DB deep. The
/// new note starts halfway up from the bottom: people mark it there, some
/// 30 ms after the bottom itself.
fn sung_again(level: &[f64], min_note: usize, hop: f64) -> Vec<usize> {
    let frames = |s: f64| (s / hop).round() as usize;
    let top = |v: &[f64]| v.iter().cloned().fold(f64::MIN, f64::max);
    let (n, reach) = (level.len(), frames(DIP_S));
    // every dip: its bottom, its depth, and where the level is halfway back
    let mut dips: Vec<(usize, f64, usize)> = Vec::new();
    for i in 1..n.saturating_sub(1) {
        let bottom = level[i];
        if bottom > level[i - 1] || bottom > level[i + 1] {
            continue;
        }
        let after = &level[i..(i + 1 + reach).min(n)];
        let back = top(after);
        let depth = top(&level[i.saturating_sub(reach)..=i]).min(back) - bottom;
        let half = 0.5 * (bottom + back);
        let up = after.iter().position(|&l| l >= half).unwrap_or(0);
        // the lowest point of its dip, and more than a ripple
        if depth >= 1.0 && after[..up].iter().all(|&l| l >= bottom) {
            dips.push((i, depth, i + up));
        }
    }
    let cycle = frames(0.090)..=frames(0.300);
    let mut starts = vec![0];
    for &(i, depth, start) in &dips {
        let near = dips.iter().filter(|d| cycle.contains(&d.0.abs_diff(i)));
        let twin = near.map(|d| d.1).fold(0.0, f64::max);
        let again = depth > DIP_DB && (depth > 2.0 * twin || depth > DIP_SURE_DB);
        if again && start >= starts[starts.len() - 1] + min_note && start + min_note <= n {
            starts.push(start);
        }
    }
    starts
}

/// Borders set by hand, in take seconds. Joins are done first, so a join
/// and a cut together move a border.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cuts {
    /// A border here.
    pub cut: Vec<f64>,
    /// What is sung from the first time to the second is one note.
    pub join: Vec<(f64, f64)>,
}

/// A cut this close to a legato border the tuner heard moves that border: a
/// hand puts it at the bottom of a dip, the tuner where the voice is back.
const NUDGE_S: f64 = 0.100;
/// A note cut shorter than this is a slip of the hand, and so is a join that
/// reaches less far into a note.
const SCRAP_S: f64 = 0.030;
/// A cut between two notes closer than this is there already.
pub(super) const CONSONANT_S: f64 = 0.100;

/// Apply hand-set borders to the finished spans (from, to, legato), and
/// say what could not be done. `pitch` is NaN where nothing is sung.
fn recut(
    spans: &mut Vec<(usize, usize, bool)>,
    cuts: &Cuts,
    pitch: &[f64],
    hop: f64,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let scrap = (SCRAP_S / hop).round() as usize;
    for join in &cuts.join {
        let (from, to) = ((join.0 / hop).round() as usize, (join.1 / hop).round() as usize);
        let reached = |s: &(usize, usize, bool)| {
            // (half: written in steps of 10 ms, a join can miss 5 of a note's 30 ms)
            let least = scrap.min((s.1 - s.0).div_ceil(2)).min(to - from).max(1);
            to.min(s.1) >= from.max(s.0) + least
        };
        let first = spans.iter().position(reached);
        let last = spans.iter().rposition(reached);
        if let (Some(first), Some(last)) = (first, last) {
            // (where that is one note already, nothing changes)
            spans[first].1 = spans[last].1;
            spans.drain(first + 1..=last);
        } else {
            warnings.push(format!(
                "tune: join @{}s..{}s finds no two notes to join",
                join.0, join.1
            ));
        }
    }
    let nudge = (NUDGE_S / hop).round() as usize;
    let by_hand: Vec<usize> = cuts.cut.iter().map(|t| (t / hop).round() as usize).collect();
    for (i, (t, &at)) in cuts.cut.iter().zip(&by_hand).enumerate() {
        if spans.iter().any(|s| s.0 == at) {
            continue; // there is a border already
        }
        let Some(k) = spans.iter().position(|s| s.0 < at && at < s.1) else {
            let parted = spans.windows(2).any(|w| {
                w[0].1 <= at && at < w[1].0 && ((w[1].0 - w[0].1) as f64) * hop < CONSONANT_S
            });
            if !parted {
                warnings.push(format!("tune: cut @{}s: no note sounds there", t));
            }
            continue;
        };
        let (a, b, legato) = spans[k];
        let next_legato = spans.get(k + 1).map_or(false, |s| s.2);
        // the nearer border moves here if that leaves a note, but never one
        // that a cut before this one set: cut at both its ends, a note can
        // be shorter than NUDGE_S. (A cut after this one has no say, so one
        // more never changes what the others did.)
        let moves = |border: usize, legato: bool| {
            legato && border.abs_diff(at) <= nudge && !by_hand[..i].contains(&border)
        };
        let left = moves(a, legato) && b - at >= scrap;
        let right = moves(b, next_legato) && at - a >= scrap;
        if left && (!right || at - a <= b - at) {
            spans[k - 1].1 = at;
            spans[k].0 = at;
        } else if right {
            spans[k].1 = at;
            spans[k + 1].0 = at;
        } else if at - a < scrap || b - at < scrap {
            warnings.push(format!("tune: cut @{}s is too close to the note's end", t));
        } else {
            spans[k].1 = at;
            spans.insert(k + 1, (at, b, !pitch[at].is_nan()));
        }
    }
    warnings
}

/// Where one more cut at `t` would land in these notes, which `cuts` made,
/// and the border that would move there. None where it can't be made.
pub fn try_cut(
    notes: &[Note],
    cuts: &Cuts,
    t: f64,
    pitch: &[f64],
    hop: f64,
) -> Option<(f64, Option<f64>)> {
    let old: Vec<(usize, usize, bool)> = notes.iter().map(|n| (n.a, n.b, n.joined)).collect();
    let mut new = old.clone();
    let cut = cuts.cut.iter().copied().chain([t]).collect();
    recut(&mut new, &Cuts { cut, join: Vec::new() }, pitch, hop);
    if new == old {
        return None;
    }
    let moved = old.iter().zip(&new).find(|(o, n)| o.0 != n.0);
    let gone = moved.filter(|_| new.len() == old.len()).map(|(o, _)| o.0 as f64 * hop);
    Some(((t / hop).round() * hop, gone))
}

/// Detect the notes of a pitch track, with the borders set by hand. The
/// strings say which of those could not be set.
pub fn detect(track: &PitchTrack, cuts: &Cuts) -> (Vec<Note>, Curves, Vec<String>) {
    let runs = voiced_runs(track);
    let mut cv = curves(track, &runs);
    let hop = track.hop;
    let min_note = (MIN_NOTE_S / hop).round() as usize;
    let hold = (STEP_HOLD_S / hop).round() as f64;
    // a split pays when it saves what a STEP_CENTS step held STEP_HOLD_S
    // on each side would: n1 n2 / (n1 + n2) step^2 with n1 = n2 = hold
    let penalty = 0.5 * hold * STEP_CENTS * STEP_CENTS;
    let max_len = (6.0 / hop) as usize;
    let mut spans: Vec<(usize, usize, bool)> = Vec::new();
    for &(ra, rb) in &runs {
        let y: Vec<f64> = cv.slow[ra..rb].to_vec();
        let mut cuts = segment(&y, penalty, min_note, max_len);
        cuts.push(y.len());
        // pieces as (start, end) in run coordinates
        let mut pieces: Vec<(usize, usize)> = cuts.windows(2).map(|w| (w[0], w[1])).collect();
        let mean = |p: &(usize, usize)| y[p.0..p.1].iter().sum::<f64>() / (p.1 - p.0).max(1) as f64;
        // merge close neighbours
        let mut k = 0;
        while k + 1 < pieces.len() {
            if (mean(&pieces[k]) - mean(&pieces[k + 1])).abs() < MERGE_CENTS {
                pieces[k].1 = pieces[k + 1].1;
                pieces.remove(k + 1);
            } else {
                k += 1;
            }
        }
        // A piece the smoothing made of a step is a transition, not a
        // note: short, its mean between its neighbours', and no plateau
        // in the lightly smoothed pitch. Split it where that line crosses
        // the neighbours' midpoint and give each half to its side. Every
        // other boundary moves to that crossing too (the heavy smoothing
        // blurs where a step is).
        let light = moving_average(&cv.pitch[ra..rb], 7);
        let max_tr = (0.200 / hop) as usize;
        let crossing = |lo: usize, hi: usize, mid: f64, near: usize| -> Option<usize> {
            (lo.max(1)..hi)
                .filter(|&i| (light[i - 1] - mid) * (light[i] - mid) <= 0.0)
                .min_by_key(|&i| (i as isize - near as isize).abs())
        };
        let mut k = 1;
        while k + 1 < pieces.len() {
            let (ml, m, mr) = (mean(&pieces[k - 1]), mean(&pieces[k]), mean(&pieces[k + 1]));
            let p = pieces[k];
            let between =
                (m - ml) * (mr - m) > 0.0 && (m - 0.5 * (ml + mr)).abs() < 0.3 * (mr - ml).abs();
            let plateau = (p.0..p.1).filter(|&i| (light[i] - m).abs() < 50.0).count() as f64
                / (p.1 - p.0) as f64;
            if p.1 - p.0 < max_tr && between && plateau < 0.6 {
                let cut =
                    crossing(p.0, p.1, 0.5 * (ml + mr), (p.0 + p.1) / 2).unwrap_or((p.0 + p.1) / 2);
                pieces[k - 1].1 = cut;
                pieces[k + 1].0 = cut;
                pieces.remove(k);
            } else {
                k += 1;
            }
        }
        let reach = (0.100 / hop) as usize;
        for k in 1..pieces.len() {
            let (ml, mr) = (mean(&pieces[k - 1]), mean(&pieces[k]));
            let b = pieces[k].0;
            let lo = b.saturating_sub(reach).max(pieces[k - 1].0 + min_note);
            let hi = (b + reach).min(pieces[k].1.saturating_sub(min_note));
            if lo < hi {
                if let Some(cut) = crossing(lo, hi, 0.5 * (ml + mr), b) {
                    pieces[k - 1].1 = cut;
                    pieces[k].0 = cut;
                }
            }
        }
        // the same pitch sung again
        let lv: Vec<f64> = moving_average(&track.level_db[ra..rb], 3);
        let mut split_pieces = Vec::new();
        for p in pieces {
            let starts = sung_again(&lv[p.0..p.1], min_note, hop);
            let mut borders: Vec<usize> = starts.iter().map(|s| p.0 + s).collect();
            borders.push(p.1);
            split_pieces.extend(borders.windows(2).map(|w| (w[0], w[1])));
        }
        for (k, &(pa, pb)) in split_pieces.iter().enumerate() {
            spans.push((ra + pa, ra + pb, k > 0));
        }
    }
    let warnings = recut(&mut spans, cuts, &cv.pitch, hop);
    // The slow line, per note: smoothed inside the note only, so the step
    // into the next note is not counted as this one's drift or vibrato
    let ranges: Vec<(usize, usize)> = spans.iter().map(|s| (s.0, s.1)).collect();
    per_note_slow(&mut cv, &ranges, hop);
    let notes = spans
        .iter()
        .map(|&(a, b, joined)| measure(track, &cv, a, b, joined))
        .collect();
    (notes, cv, warnings)
}

/// Re-smooth the slow line inside each [a, b) alone.
pub fn per_note_slow(cv: &mut Curves, spans: &[(usize, usize)], hop: f64) {
    let w = ((SMOOTH_S / hop).round() as usize) | 1;
    for &(a, b) in spans {
        let b = b.min(cv.pitch.len());
        if b <= a {
            continue;
        }
        // unvoiced frames inside (a re-tracked output can have some): the
        // line is held across them, and they stay NaN
        let seg = &cv.pitch[a..b];
        let Some(first) = seg.iter().position(|v| !v.is_nan()) else {
            continue;
        };
        let mut filled = Vec::with_capacity(seg.len());
        let mut last = seg[first];
        for &v in seg {
            if !v.is_nan() {
                last = v;
            }
            filled.push(last);
        }
        let s = moving_average(&moving_average(&filled, w), w);
        for (i, j) in (a..b).enumerate() {
            cv.slow[j] = if seg[i].is_nan() { f64::NAN } else { s[i] };
        }
    }
}

/// The core of a note: its middle, transitions trimmed (15% a side, at
/// most 60 ms) when it is long enough to have one.
pub(crate) fn core(a: usize, b: usize, hop: f64) -> (usize, usize) {
    let n = b - a;
    let trim = ((n as f64 * 0.15).min(0.060 / hop)) as usize;
    if n > 2 * trim + 4 {
        (a + trim, b - trim)
    } else {
        (a, b)
    }
}

/// Measure a note over frames [a, b).
pub fn measure(track: &PitchTrack, cv: &Curves, a: usize, b: usize, joined: bool) -> Note {
    let hop = track.hop;
    let (ca, cb) = core(a, b, hop);
    let mut wsum = 0.0;
    let mut acc = 0.0;
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for j in ca..cb {
        let s = cv.slow[j];
        if s.is_nan() {
            continue;
        }
        let w = 10f64.powf(track.level_db[j] / 20.0);
        wsum += w;
        acc += w * s;
        lo = lo.min(s);
        hi = hi.max(s);
    }
    let center = if wsum > 0.0 { acc / wsum } else { cv.slow[a] };
    // vibrato: the fast part's zero crossings and amplitude over the core
    let fast: Vec<f64> = (ca..cb)
        .map(|j| cv.pitch[j] - cv.slow[j])
        .filter(|v| !v.is_nan())
        .collect();
    let vibrato = if fast.len() as f64 * hop >= 0.25 {
        let mut crossings = 0;
        let mut sign = 0i8;
        for &v in &fast {
            let s = if v > 3.0 {
                1
            } else if v < -3.0 {
                -1
            } else {
                0
            };
            if s != 0 {
                if sign != 0 && s != sign {
                    crossings += 1;
                }
                sign = s;
            }
        }
        let rate = crossings as f64 / 2.0 / (fast.len() as f64 * hop);
        let rms = (fast.iter().map(|v| v * v).sum::<f64>() / fast.len() as f64).sqrt();
        let extent = std::f64::consts::SQRT_2 * rms;
        (rate >= 3.5 && rate <= 9.0 && extent > 12.0).then_some((rate, extent))
    } else {
        None
    };
    let level = {
        let e: f64 = (a..b)
            .map(|j| 10f64.powf(track.level_db[j] / 10.0))
            .sum::<f64>()
            / (b - a).max(1) as f64;
        10.0 * e.max(1e-12).log10()
    };
    Note {
        a,
        b,
        start: a as f64 * hop,
        end: b as f64 * hop,
        center,
        drift: if hi >= lo { hi - lo } else { 0.0 },
        vibrato,
        level_db: level,
        joined,
    }
}

/// `C#4+12c`-style name of a pitch in cents.
pub fn name_of(cents: f64) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let k = (cents / 100.0).round();
    let off = cents - k * 100.0;
    let key = k as i64;
    let name = NAMES[key.rem_euclid(12) as usize];
    let oct = key.div_euclid(12) - 1;
    let off = off.round() as i64;
    if off == 0 {
        format!("{}{}", name, oct)
    } else {
        format!("{}{}{:+}c", name, oct, off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A track straight from a pitch line (cents per 5 ms frame, NaN unvoiced).
    fn track_of(cents: &[f64]) -> PitchTrack {
        PitchTrack {
            hop: 0.005,
            f0: cents
                .iter()
                .map(|&c| {
                    if c.is_nan() {
                        0.0
                    } else {
                        super::super::pyin::hz_of(c)
                    }
                })
                .collect(),
            voiced_prob: vec![0.9; cents.len()],
            aperiodicity: vec![0.05; cents.len()],
            level_db: vec![-20.0; cents.len()],
        }
    }

    #[test]
    fn a_moved_border_never_leaves_a_scrap() {
        let pitch = vec![6900.0; 220];
        let cut = |spans: &[(usize, usize, bool)], at: f64| {
            let mut spans = spans.to_vec();
            let cuts = Cuts { cut: vec![at], join: Vec::new() };
            let warnings = recut(&mut spans, &cuts, &pitch, 0.005);
            (spans, warnings.len())
        };
        // a slurred note of 100 ms before a rest: a border moved to 10 ms
        // before its end would leave 10 ms of it, 40 ms before is fine
        let last = [(0, 200, false), (200, 220, true)];
        assert_eq!(cut(&last, 1.09), (last.to_vec(), 1));
        assert_eq!(cut(&last, 1.06), (vec![(0, 212, false), (212, 220, true)], 0));
        // the same after a rest, from the other side
        let first = [(0, 20, false), (20, 220, true)];
        assert_eq!(cut(&first, 0.01), (first.to_vec(), 1));
        assert_eq!(cut(&first, 0.04), (vec![(0, 8, false), (8, 220, true)], 0));
    }

    #[test]
    fn steps_split_and_vibrato_does_not() {
        // A4 with a wide 5.5 Hz vibrato for 0.8 s, a 60 ms slide, then B4 for 0.6 s
        let mut c = Vec::new();
        for j in 0..160 {
            let t = j as f64 * 0.005;
            c.push(6900.0 + 60.0 * (std::f64::consts::TAU * 5.5 * t).sin());
        }
        for j in 0..12 {
            c.push(6900.0 + 200.0 * (j as f64 + 0.5) / 12.0);
        }
        for _ in 0..120 {
            c.push(7100.0);
        }
        let (notes, ..) = detect(&track_of(&c), &Cuts::default());
        assert_eq!(notes.len(), 2, "{:?}", notes);
        assert!(
            (notes[0].center - 6900.0).abs() < 12.0,
            "{}",
            notes[0].center
        );
        assert!(
            (notes[1].center - 7100.0).abs() < 5.0,
            "{}",
            notes[1].center
        );
        assert!(notes[1].joined);
        let (rate, extent) = notes[0].vibrato.expect("vibrato found");
        assert!((rate - 5.5).abs() < 0.8, "rate {}", rate);
        assert!(extent > 35.0 && extent < 75.0, "extent {}", extent);
    }

    #[test]
    fn a_gap_separates_and_names_read_back() {
        let mut c = vec![6000.0; 100];
        c.extend(vec![f64::NAN; 30]);
        c.extend(vec![6412.0; 100]);
        let (notes, ..) = detect(&track_of(&c), &Cuts::default());
        assert_eq!(notes.len(), 2);
        assert!(!notes[1].joined);
        assert_eq!(name_of(notes[0].center), "C4");
        assert_eq!(name_of(notes[1].center), "E4+12c");
    }

    #[test]
    fn a_new_syllable_is_a_new_note_and_a_vibrato_cycle_is_not() {
        let sung = |level: &dyn Fn(f64) -> f64| {
            let mut track = track_of(&[5450.0; 300]);
            for (j, l) in track.level_db.iter_mut().enumerate() {
                *l = level(j as f64 * 0.005);
            }
            detect(&track, &Cuts::default()).0
        };
        // two syllables: the level sinks 11 dB over 200 ms, back in 100
        let notes = sung(&|t: f64| {
            let away = if t < 0.7 { (0.7 - t) / 0.2 } else { (t - 0.7) / 0.1 };
            -12.0 - 11.0 * (1.0 - away).max(0.0)
        });
        assert_eq!(notes.len(), 2, "{:?}", notes);
        assert!((notes[1].start - 0.75).abs() < 0.02, "{}", notes[1].start);
        assert!(notes[1].joined);
        // one note whose vibrato moves the level by 8 dB
        let notes = sung(&|t: f64| -16.0 + 4.0 * (std::f64::consts::TAU * 5.5 * t).sin());
        assert_eq!(notes.len(), 1, "{:?}", notes);
    }

    #[test]
    fn borders_go_where_a_hand_puts_them() {
        // C4 for 0.5 s, straight into D4 for 0.5 s, a rest, then G4
        let mut c = vec![6000.0; 100];
        c.extend(vec![6200.0; 100]);
        c.extend(vec![f64::NAN; 30]);
        c.extend(vec![6700.0; 100]);
        let track = track_of(&c);
        let spans = |cut: &[f64], join: &[(f64, f64)]| {
            let cuts = Cuts {
                cut: cut.to_vec(),
                join: join.to_vec(),
            };
            let (notes, _, warnings) = detect(&track, &cuts);
            let spans: Vec<_> = notes.iter().map(|n| (n.a, n.b, n.joined)).collect();
            (spans, warnings.len())
        };
        let (heard, _) = spans(&[], &[]);
        assert_eq!(heard.len(), 3, "{:?}", heard);
        let border = heard[1].0;
        let (c4, d4, g4) = (heard[0], heard[1], heard[2]);
        // a cut in a held note makes two, the second legato
        let halves = vec![(0, 50, false), (50, border, true), d4, g4];
        assert_eq!(spans(&[0.25], &[]), (halves, 0));
        // up to 100 ms beside a legato border it moves the border and leaves
        // no crumb
        let moved = |at: usize| vec![(0, at, false), (at, d4.1, true), g4];
        let secs = |at: usize| at as f64 * 0.005;
        for at in [border - 20, border - 12, border - 4, border + 4, border + 20] {
            assert_eq!(spans(&[secs(at)], &[]), (moved(at), 0));
        }
        // a shorter note is cut at both its ends, in any order, wherever the
        // tuner hears the border
        for (a, b) in [(border - 14, border), (border - 10, border + 4), (border + 3, border + 15)] {
            let short = vec![(0, a, false), (a, b, true), (b, d4.1, true), g4];
            assert_eq!(spans(&[secs(a), secs(b)], &[]), (short.clone(), 0));
            assert_eq!(spans(&[secs(b), secs(a)], &[]), (short, 0));
        }
        // two cuts 10 ms apart are one
        assert_eq!(spans(&[secs(50), secs(52)], &[]).1, 1);
        // a join takes everything between the two notes, a rest too
        assert_eq!(spans(&[], &[(0.0, 1.0)]), (vec![(0, d4.1, false), g4], 0));
        assert_eq!(spans(&[], &[(0.0, 1.65)]), (vec![(0, g4.1, false)], 0));
        // joined and cut again: the border has moved
        assert_eq!(spans(&[0.3], &[(0.0, 1.0)]), (moved(60), 0));
        // what cannot be done is said and changes nothing
        assert_eq!(spans(&[1.07], &[]), (vec![c4, d4, g4], 1));
        assert_eq!(spans(&[0.01], &[]), (vec![c4, d4, g4], 1));
        // and what is one note already needs no word
        assert_eq!(spans(&[], &[(0.1, 0.2)]), (vec![c4, d4, g4], 0));
        // cut at the consonant between two notes: done already, nothing to say
        let mut c = vec![6000.0; 100];
        c.extend(vec![f64::NAN; 10]);
        c.extend(vec![6000.0; 100]);
        let cuts = Cuts { cut: vec![0.525], ..Default::default() };
        let (notes, _, warnings) = detect(&track_of(&c), &cuts);
        assert_eq!((notes.len(), warnings.len()), (2, 0));
    }

    type Span = (usize, usize, bool);

    /// Takes as the tuner hears them, in frames of 5 ms: two slurred notes and
    /// one after a rest, a short note between two, two with a consonant between,
    /// a short third with a note tied to it, the shortest note there is.
    const TAKES: [&[Span]; 5] = [
        &[(0, 56, false), (56, 116, true), (146, 206, false)],
        &[(0, 60, false), (60, 74, true), (74, 140, true)],
        &[(0, 60, false), (70, 130, false)],
        &[(0, 60, false), (60, 120, true), (120, 134, true), (134, 194, true), (204, 240, false)],
        &[(0, 60, false), (66, 72, false), (78, 130, false)],
    ];

    /// This take with one join and these cuts, and what is said about them.
    fn by_hand(take: &[Span], (from, to): (usize, usize), cut: &[usize]) -> (Vec<Span>, Vec<String>) {
        let secs = |at: usize| at as f64 * 0.005;
        let mut pitch = vec![f64::NAN; take.last().unwrap().1];
        take.iter().for_each(|s| pitch[s.0..s.1].fill(6900.0));
        let mut spans = take.to_vec();
        let cut = cut.iter().map(|&at| secs(at)).collect();
        let said = recut(&mut spans, &Cuts { cut, join: vec![(secs(from), secs(to))] }, &pitch, 0.005);
        (spans, said)
    }

    /// Every range on every take, with the notes it means: those it reaches
    /// into by 30 ms, or by half of a note shorter than 60 ms, or by all the
    /// range has. (The window writes a range in steps of 10 ms, and that can
    /// take 5 ms off a note of 30.) `check` says whether it came out right.
    fn every_join(check: impl Fn(&[Span], (usize, usize), &[Span]) -> Option<bool>) {
        let (mut tried, mut wrong) = (0, Vec::new());
        for take in TAKES {
            let end = take.last().unwrap().1;
            for (from, to) in (0..end).flat_map(|a| (a + 1..=end).map(move |b| (a, b))) {
                let least = |s: &Span| 6.min(to - from).min((s.1 - s.0).div_ceil(2));
                let meant = |s: &&Span| to.min(s.1) >= from.max(s.0) + least(s);
                let meant: Vec<Span> = take.iter().filter(meant).copied().collect();
                let Some(right) = check(take, (from, to), &meant) else { continue };
                tried += 1;
                if !right {
                    wrong.push((take, from, to));
                }
            }
        }
        let some: Vec<_> = wrong.iter().step_by(wrong.len() / 4 + 1).collect();
        assert!(tried > 100 && wrong.is_empty(), "{} of {} joins wrong: {:?}", wrong.len(), tried, some);
    }

    #[test]
    fn after_a_join_it_is_one_note_from_end_to_end() {
        every_join(|take, range, meant| {
            let [first, .., last] = meant else { return None };
            let mut want = take.to_vec();
            want.retain(|s| s.1 <= first.0 || s.0 >= last.1);
            want.push((first.0, last.1, first.2));
            want.sort();
            Some(by_hand(take, range, &[]) == (want, Vec::new()))
        });
    }

    #[test]
    fn what_lies_between_two_cuts_is_one_note_after_a_join() {
        every_join(|take, (from, to), meant| {
            let [first, .., last] = meant else { return None };
            let (a, b) = (from.checked_sub(8)?, to + 8);
            if a < first.0 + 6 || b + 6 > last.1 {
                return None;
            }
            let (spans, said) = by_hand(take, (from, to), &[a, b]);
            Some(said.is_empty() && spans.iter().any(|s| (s.0, s.1) == (a, b)))
        });
    }

    #[test]
    fn a_cut_inside_a_join_parts_it_there_and_changes_nothing_else() {
        every_join(|take, (from, to), meant| {
            let [first, .., last] = meant else { return None };
            let mut others = take.to_vec();
            others.retain(|s| s.1 <= first.0 || s.0 >= last.1);
            let tied = others.iter().any(|s| s.0 == last.1 && s.2);
            let inside = from.max(first.0) + 6..=to.min(last.1).checked_sub(6)?;
            // at the last note's old border too: that gives it back
            let places = inside.clone().step_by(9).chain([last.0]).filter(|at| inside.contains(at));
            let mut places = places.peekable();
            places.peek()?;
            Some(places.all(|at| {
                let mut want = others.clone();
                match want.iter_mut().find(|s| s.1 == first.0) {
                    // within 100 ms of a tied border a cut moves that border
                    Some(before) if first.2 && at <= first.0 + 20 => before.1 = at,
                    _ => want.push((first.0, at, first.2)),
                }
                want.push((at, last.1, take.iter().any(|s| (s.0..s.1).contains(&at))));
                want.sort();
                // so if the next note is tied and that near, its border is cut
                // too: before this one, or after it with all that follow
                let near = tied && last.1 <= at + 20;
                let behind = others.iter().filter(|s| near && s.0 >= last.1 && s.2).map(|s| s.0);
                let before = near.then_some(last.1).into_iter().chain([at]).collect();
                let orders: [Vec<usize>; 2] = [before, [at].into_iter().chain(behind).collect()];
                let want = (want, Vec::new());
                orders.iter().all(|cut| by_hand(take, (from, to), cut) == want)
            }))
        });
    }

    #[test]
    fn a_join_of_what_is_one_note_already_says_nothing() {
        every_join(|take, range, meant| {
            let [_] = meant else { return None };
            Some(by_hand(take, range, &[]) == (take.to_vec(), Vec::new()))
        });
    }

    #[test]
    fn a_join_that_cannot_be_made_is_told_with_its_time() {
        every_join(|take, (from, to), meant| {
            let [] = meant else { return None };
            let (spans, said) = by_hand(take, (from, to), &[]);
            let time = format!("join @{}s..{}s", from as f64 * 0.005, to as f64 * 0.005);
            Some(spans == take && said.len() == 1 && said[0].contains(&time))
        });
    }
}
