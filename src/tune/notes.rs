// src/tune/notes.rs
//
// Notes from a pitch track, the way Melodyne shows them as blobs: each
// note has a pitch center (half of its sound lies above, half below), a slow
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
// - A re-sung note on the same pitch splits at a level dip of 6 dB under
//   the louder of the 100 ms either side.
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

/// The curves notes are cut from, per frame of the track.
#[derive(Clone, Debug, Default)]
pub struct Curves {
    /// Pitch in cents where voiced (bridged gaps filled), NaN elsewhere.
    pub pitch: Vec<f64>,
    /// The slow line (drift), NaN outside voiced runs.
    pub slow: Vec<f64>,
}

const BRIDGE_S: f64 = 0.030;
const MIN_RUN_S: f64 = 0.050;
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

/// Detect the notes of a pitch track.
pub fn detect(track: &PitchTrack) -> (Vec<Note>, Curves) {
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
        // re-sung notes on one pitch: split at level dips
        let lv: Vec<f64> = moving_average(&track.level_db[ra..rb], 3);
        let look = (0.100 / hop).round() as usize;
        let mut split_pieces = Vec::new();
        for p in pieces {
            let mut start = p.0;
            let mut i = p.0 + min_note;
            while i + min_note < p.1 {
                let l = lv[i.saturating_sub(look).max(start)..i]
                    .iter()
                    .cloned()
                    .fold(f64::MIN, f64::max);
                let r = lv[i + 1..(i + 1 + look).min(p.1)]
                    .iter()
                    .cloned()
                    .fold(f64::MIN, f64::max);
                let is_min = lv[i] <= lv[i - 1] && lv[i] <= lv[i + 1];
                if is_min && lv[i] < l.min(r) - 6.0 && i - start >= min_note {
                    split_pieces.push((start, i));
                    start = i;
                    i += min_note;
                    continue;
                }
                i += 1;
            }
            split_pieces.push((start, p.1));
        }
        for (k, &(pa, pb)) in split_pieces.iter().enumerate() {
            spans.push((ra + pa, ra + pb, k > 0));
        }
    }
    // The slow line, per note: smoothed inside the note only, so the step
    // into the next note is not counted as this one's drift or vibrato
    let ranges: Vec<(usize, usize)> = spans.iter().map(|s| (s.0, s.1)).collect();
    per_note_slow(&mut cv, &ranges, hop);
    let notes = spans
        .iter()
        .map(|&(a, b, joined)| measure(track, &cv, a, b, joined))
        .collect();
    (notes, cv)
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
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for j in ca..cb {
        let s = cv.slow[j];
        if s.is_nan() {
            continue;
        }
        lo = lo.min(s);
        hi = hi.max(s);
    }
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
    // The center: half of the sound lies above it, half below. A mean follows
    // the slide into a note, and so does the slow line, which is smoothed over
    // as long as a short note lasts. A vibrato is averaged over a cycle first.
    let half = vibrato.map_or(0, |(rate, _)| (0.5 / (rate * hop)).round() as usize);
    let mut heard: Vec<(f64, f64)> = (ca..cb)
        .filter(|&j| !cv.pitch[j].is_nan())
        .map(|j| {
            let cycle = &cv.pitch[j.saturating_sub(half).max(a)..(j + half + 1).min(b)];
            let voiced: Vec<f64> = cycle.iter().copied().filter(|v| !v.is_nan()).collect();
            let pitch = voiced.iter().sum::<f64>() / voiced.len() as f64;
            (pitch, 10f64.powf(track.level_db[j] / 20.0))
        })
        .collect();
    heard.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut below = 0.5 * heard.iter().map(|h| h.1).sum::<f64>();
    let middle = heard.iter().find(|h| {
        below -= h.1;
        below <= 0.0
    });
    let center = middle.map_or(cv.slow[a], |h| h.0);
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
    fn the_center_is_where_the_voice_settles_not_where_it_slides() {
        for vibrato in [0.0, 45.0] {
            let line: Vec<f64> = (0..160)
                .map(|j| {
                    let t = j as f64 * 0.005;
                    let slide = (t / 0.12).min(1.0);
                    let depth = vibrato * ((t - 0.1) / 0.1).clamp(0.0, 1.0);
                    let wave = (std::f64::consts::TAU * 5.5 * t).sin();
                    6000.0 - 200.0 * (1.0 - slide * slide * (3.0 - 2.0 * slide)) + depth * wave
                })
                .collect();
            let track = track_of(&line);
            let cv = curves(&track, &[(0, line.len())]);
            let note = measure(&track, &cv, 0, line.len(), false);
            assert_eq!(note.vibrato.is_some(), vibrato > 0.0);
            assert!((note.center - 6000.0).abs() < 2.0, "center {}", note.center);
        }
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
        let (notes, _) = detect(&track_of(&c));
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
        let (notes, _) = detect(&track_of(&c));
        assert_eq!(notes.len(), 2);
        assert!(!notes[1].joined);
        assert_eq!(name_of(notes[0].center), "C4");
        assert_eq!(name_of(notes[1].center), "E4+12c");
    }
}
