// src/tune/check.rs
//
// How an agent checks a tuned take without ears: the output is tracked
// again with the same pYIN and cut at the planned note times, and read
// against the plan and against the take.
//
// - Pitch: each note's measured center against its target (cents), its
//   drift and vibrato against what was asked (a note asked to keep its
//   vibrato should measure about the extent it was sung with).
// - Transitions: the 20-80% time of every legato step, before and after.
//   A step under 15 ms that was sung slower is the auto-tune artifact
//   (a retune speed of zero); it is counted unless `transition=` asked.
// - Formants: the spectral envelope (a cepstrum liftered under the pitch
//   period) of each corrected frame against the take's at the same
//   moment, as an r.m.s. log-spectral distance from 150 Hz to 5 kHz with
//   the level difference taken out. Printed next to what plain
//   resampling to the same pitch would give (the take's envelope moved by
//   the pitch ratio: the chipmunk), which is the scale it is read on.
// - Voice quality: local jitter (period to period, %), local shimmer
//   (peak-to-peak amplitude period to period, dB) and an HNR from YIN's
//   aperiodicity, take against output. Grain artifacts (a doubled pulse,
//   a missing one) raise jitter and shimmer and lower the HNR; natural
//   values for sustained singing are well under 1% and 0.5 dB.
// - Breaths and consonants: every unvoiced stretch between notes that the
//   time map leaves unstretched, correlated with the take there (1 is
//   untouched).

use super::notes::{self, Curves, Note};
use super::pyin::{self, PitchTrack};
use super::resynth;
use super::{Analysis, Corrected};
use crate::spectral::fft;

#[derive(Clone, Debug)]
pub struct NoteCheck {
    pub before: Note,
    /// Planned output start and end (seconds on the take's clock), and
    /// where the voice was measured to start on the output. None for a note
    /// sung legato, where the voice runs on into the note, and where no voice
    /// starts within 100 ms of the plan.
    pub out_start: f64,
    pub out_end: f64,
    pub onset: Option<f64>,
    /// No onset, but nothing is missing: the note was moved so close to the
    /// one before that the voice runs on into it.
    pub runs_on: bool,
    pub target: f64,
    pub after: Option<Note>,
    /// Silenced with `note_gain=off`.
    pub off: bool,
    pub why: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Checks {
    pub notes: Vec<NoteCheck>,
    /// (note number, before ms, after ms) for each legato step.
    pub transitions: Vec<(usize, Option<f64>, Option<f64>, bool)>,
    /// Envelope distance of the output, and of plain resampling (dB).
    pub formant: Option<(f64, f64, usize)>,
    /// The same over frames moved a semitone or more.
    pub formant_big: Option<(f64, f64, usize)>,
    pub jitter: (f64, f64),
    pub shimmer: (f64, f64),
    pub hnr: (f64, f64),
    /// (stretches compared, mean correlation, worst)
    pub unvoiced: Option<(usize, f64, f64)>,
    pub out_track: PitchTrack,
    pub out_curves: Curves,
}

fn smooth_pitch(c: &Curves, w: usize) -> Vec<f64> {
    // a short moving average over voiced frames (NaN stays NaN)
    let n = c.pitch.len();
    (0..n)
        .map(|j| {
            if c.pitch[j].is_nan() {
                return f64::NAN;
            }
            let (a, b) = (j.saturating_sub(w / 2), (j + w / 2 + 1).min(n));
            let v: Vec<f64> = c.pitch[a..b]
                .iter()
                .cloned()
                .filter(|x| !x.is_nan())
                .collect();
            v.iter().sum::<f64>() / v.len() as f64
        })
        .collect()
}

/// How far from the plan a note's onset is looked for, seconds.
const LOOK_S: f64 = 0.1;

/// Where a voice starts within `look` frames of `a`: the first frame that is
/// voiced after one that isn't. The note before is planned on `before`; its
/// tail is no start, and its own start lies before its middle.
fn onset(pitch: &[f64], a: usize, before: Option<(usize, usize)>, look: usize) -> Option<usize> {
    let from = a.saturating_sub(look).max(before.map_or(0, |(start, end)| (start + end) / 2));
    let to = (a + look).min(pitch.len());
    (from..to).find(|&j| !pitch[j].is_nan() && (j == 0 || pitch[j - 1].is_nan()))
}

/// 20-80% time (ms) of the step at frame `b` between centers ca and cb.
fn transition_ms(p: &[f64], b: usize, ca: f64, cb: f64, hop: f64) -> Option<f64> {
    let span = (0.15 / hop) as usize;
    let d = cb - ca;
    if d.abs() < 50.0 {
        return None;
    }
    let frac = |j: usize| (p[j] - ca) / d;
    let lo = b.saturating_sub(span);
    let hi = (b + span).min(p.len().saturating_sub(1));
    // the last frame under 20% before the crossing of 50%, the first over 80% after
    let mut mid = None;
    for j in lo..hi {
        if !p[j].is_nan() && !p[j + 1].is_nan() && frac(j) < 0.5 && frac(j + 1) >= 0.5 {
            if mid.map_or(true, |m: usize| {
                (j as isize - b as isize).abs() < (m as isize - b as isize).abs()
            }) {
                mid = Some(j);
            }
        }
    }
    let mid = mid?;
    let mut a = mid;
    while a > lo && !p[a].is_nan() && frac(a) > 0.2 {
        a -= 1;
    }
    let mut e = mid + 1;
    while e < hi && !p[e].is_nan() && frac(e) < 0.8 {
        e += 1;
    }
    // interpolate the crossings
    let ta = if a < mid && frac(a + 1) != frac(a) {
        a as f64 + (0.2 - frac(a)) / (frac(a + 1) - frac(a))
    } else {
        a as f64
    };
    let te = if e > mid + 1 && frac(e) != frac(e - 1) {
        (e - 1) as f64 + (0.8 - frac(e - 1)) / (frac(e) - frac(e - 1))
    } else {
        e as f64
    };
    Some(((te - ta).max(0.0)) * hop * 1000.0)
}

/// The log-magnitude envelope (dB) at `center` from a cepstrum liftered
/// under `period` samples. Returns dB per bin of an `n`-point spectrum.
fn envelope_db(x: &[f32], center: f64, period: f64, n: usize) -> Option<Vec<f64>> {
    let start = center as isize - (n / 2) as isize;
    if start < 0 || start as usize + n > x.len() {
        return None;
    }
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    let mut e = 0.0f32;
    for i in 0..n {
        let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos();
        re[i] = x[start as usize + i] * w;
        e += re[i] * re[i];
    }
    if e < 1e-10 {
        return None;
    }
    fft(&mut re, &mut im, false);
    let mut lr: Vec<f32> = (0..n)
        .map(|k| (re[k] * re[k] + im[k] * im[k]).max(1e-20).ln() * 0.5)
        .collect();
    let mut li = vec![0.0f32; n];
    fft(&mut lr, &mut li, true);
    let cut = ((0.7 * period) as usize).clamp(8, n / 2 - 1);
    for q in cut..n - cut {
        lr[q] = 0.0;
        li[q] = 0.0;
    }
    fft(&mut lr, &mut li, false);
    Some(
        (0..n / 2)
            .map(|k| lr[k] as f64 * 20.0 / std::f64::consts::LN_10)
            .collect(),
    )
}

fn lsd(a: &[f64], b: &[f64], k0: usize, k1: usize) -> f64 {
    let n = (k1 - k0) as f64;
    let mean = (k0..k1).map(|k| a[k] - b[k]).sum::<f64>() / n;
    ((k0..k1).map(|k| (a[k] - b[k] - mean).powi(2)).sum::<f64>() / n).sqrt()
}

/// Jitter (%) and shimmer (dB) over the voiced marks inside the given frames.
fn jitter_shimmer(x: &[f32], marks: &[resynth::Mark], spans: &[(f64, f64)]) -> (f64, f64) {
    let mut periods: Vec<Vec<(f64, f64)>> = Vec::new(); // per stretch: (period, amplitude)
    for &(a, b) in spans {
        let v: Vec<f64> = marks
            .iter()
            .filter(|m| m.voiced && m.pos >= a && m.pos < b)
            .map(|m| m.pos)
            .collect();
        let mut cur = Vec::new();
        for w in v.windows(2) {
            let p = w[1] - w[0];
            let (s, e) = (w[0] as usize, (w[1] as usize).min(x.len()));
            if e <= s {
                continue;
            }
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for &y in &x[s..e] {
                lo = lo.min(y);
                hi = hi.max(y);
            }
            cur.push((p, (hi - lo) as f64));
        }
        periods.push(cur);
    }
    let (mut jd, mut jp, mut jn) = (0.0, 0.0, 0usize);
    let (mut sd, mut sn) = (0.0, 0usize);
    for st in &periods {
        for w in st.windows(2) {
            let (p0, a0) = w[0];
            let (p1, a1) = w[1];
            if p1 > 1.5 * p0 || p0 > 1.5 * p1 {
                continue; // a skipped mark, not jitter
            }
            jd += (p1 - p0).abs();
            jp += p0;
            jn += 1;
            if a0 > 1e-5 && a1 > 1e-5 {
                sd += (20.0 * (a1 / a0).log10()).abs();
                sn += 1;
            }
        }
    }
    let jitter = if jn > 0 { 100.0 * jd / jp } else { f64::NAN };
    let shimmer = if sn > 0 { sd / sn as f64 } else { f64::NAN };
    (jitter, shimmer)
}

fn hnr(track: &PitchTrack, frames: &[usize]) -> f64 {
    let mut v: Vec<f64> = frames
        .iter()
        .filter(|&&j| j < track.len() && track.voiced(j))
        .map(|&j| {
            let d = track.aperiodicity[j].clamp(1e-4, 0.9999);
            10.0 * ((1.0 - d) / d).log10()
        })
        .collect();
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// Measure a corrected take against its analysis and plan.
pub fn run(an: &Analysis, cor: &Corrected, left_in: &[f32], right_in: &[f32]) -> Checks {
    let rate = an.rate as f64;
    let hop = an.track.hop;
    let mono_in = super::mono_of(left_in, right_in);
    let whole = super::mono_of(&cor.left, &cor.right);
    // on the take's clock, as the plans and the map are
    let lead = cor.lead.min(whole.len());
    let mono_out = &whole[lead..];
    let out_track = pyin::track(mono_out, an.rate as f32);
    let out_runs = notes::voiced_runs(&out_track);
    let mut out_curves = notes::curves(&out_track, &out_runs);
    let nf_out = out_track.len();
    // the output's slow line per planned note, as the take's was cut
    let out_spans: Vec<(usize, usize)> = cor
        .plans
        .iter()
        .map(|p| {
            (
                ((p.out_start / hop).round() as usize).min(nf_out),
                ((p.out_end / hop).round() as usize).min(nf_out),
            )
        })
        .collect();
    notes::per_note_slow(&mut out_curves, &out_spans, hop);
    // notes, after
    let mut checks = Vec::new();
    for (k, (n, p)) in an.notes.iter().zip(&cor.plans).enumerate() {
        let a = ((p.out_start / hop).round() as usize).min(nf_out);
        let b = ((p.out_end / hop).round() as usize).min(nf_out);
        let voiced = (a..b).filter(|&j| !out_curves.slow[j].is_nan()).count();
        // a silenced note has no voice of its own, only its neighbours' ends:
        // nothing below measures it
        let off = p.gain_db == f64::NEG_INFINITY;
        let after = (!off && b > a && voiced * 2 >= (b - a)).then(|| {
            let mut m = notes::measure(&out_track, &out_curves, a, b, n.joined);
            if m.center.is_nan() {
                m.center = f64::NAN;
            }
            m
        });
        let before = k.checked_sub(1).map(|i| out_spans[i]);
        let look = (LOOK_S / hop) as usize;
        let measured = !off && !n.joined && p.out_start >= 0.0;
        let onset = measured.then(|| onset(&out_curves.pitch, a, before, look)).flatten();
        // Where no voice starts, a voice in the middle of the note (or at the
        // end of the search) came from before it. At the plan itself it could
        // be the tail of the note before, and this one missing.
        let inside = ((a + b) / 2).min(a + look - 1);
        let sung = out_curves.pitch.get(inside).map_or(false, |c| !c.is_nan());
        let runs_on = measured && onset.is_none() && sung;
        let onset = onset.map(|j| j as f64 * hop);
        checks.push(NoteCheck {
            before: n.clone(),
            out_start: p.out_start,
            out_end: p.out_end,
            onset,
            runs_on,
            target: p.to,
            after,
            off,
            why: p.why,
        });
    }
    // transitions
    let pin = smooth_pitch(&an.curves, 5);
    let pout = smooth_pitch(&out_curves, 5);
    let mut transitions = Vec::new();
    for k in 1..an.notes.len() {
        if !an.notes[k].joined {
            continue;
        }
        let before = transition_ms(
            &pin,
            an.notes[k].a,
            an.notes[k - 1].center,
            an.notes[k].center,
            hop,
        );
        let ob = ((cor.plans[k].out_start / hop).round() as usize).min(nf_out.saturating_sub(2));
        let after = if nf_out > 2 && !checks[k - 1].off && !checks[k].off {
            transition_ms(&pout, ob, cor.plans[k - 1].to, cor.plans[k].to, hop)
        } else {
            None
        };
        transitions.push((k + 1, before, after, cor.plans[k].transition.is_some()));
    }
    // formants: every 4th core frame of every note
    let nfft = if rate > 60000.0 { 4096 } else { 2048 };
    let bin = rate / nfft as f64;
    let (k0, k1) = (
        (150.0 / bin).round() as usize,
        ((5000.0 / bin).round() as usize).min(nfft / 2),
    );
    let (mut d_out, mut d_res, mut cnt) = (0.0, 0.0, 0usize);
    let (mut b_out, mut b_res, mut bcnt) = (0.0, 0.0, 0usize);
    let heard: Vec<&Note> = an
        .notes
        .iter()
        .zip(&checks)
        .filter(|(_, c)| !c.off)
        .map(|(n, _)| n)
        .collect();
    for n in &heard {
        let (ca, cb) = notes::core(n.a, n.b, hop);
        for j in (ca..cb).step_by(4) {
            if an.curves.pitch[j].is_nan() {
                continue;
            }
            let t_in = j as f64 * hop * rate;
            let t_out = cor.map.to_out(t_in);
            let f_in = pyin::hz_of(an.curves.pitch[j]);
            let target = cor.target[j];
            if target.is_nan() {
                continue;
            }
            let f_out = pyin::hz_of(target);
            let period = rate / f_in.max(f_out);
            let (Some(ei), Some(eo)) = (
                envelope_db(&mono_in, t_in, period, nfft),
                envelope_db(mono_out, t_out, period, nfft),
            ) else {
                continue;
            };
            let r = f_out / f_in;
            // the chipmunk: the take's envelope moved by the pitch ratio
            let er: Vec<f64> = (0..nfft / 2)
                .map(|k| {
                    let src = k as f64 / r;
                    let i = src.floor() as usize;
                    if i + 1 >= ei.len() {
                        ei[ei.len() - 1]
                    } else {
                        let f = src - i as f64;
                        ei[i] * (1.0 - f) + ei[i + 1] * f
                    }
                })
                .collect();
            let (lo, lr) = (lsd(&ei, &eo, k0, k1), lsd(&ei, &er, k0, k1));
            d_out += lo;
            d_res += lr;
            cnt += 1;
            if (target - an.curves.pitch[j]).abs() >= 100.0 {
                b_out += lo;
                b_res += lr;
                bcnt += 1;
            }
        }
    }
    let formant = (cnt > 0).then(|| (d_out / cnt as f64, d_res / cnt as f64, cnt));
    let formant_big = (bcnt > 0).then(|| (b_out / bcnt as f64, b_res / bcnt as f64, bcnt));
    // jitter and shimmer over note cores, take vs output
    let f0_in = |pos: f64| -> f64 {
        let j = ((pos / rate / hop).round() as usize).min(an.track.len().saturating_sub(1));
        if an.curves.pitch.get(j).map_or(true, |v| v.is_nan()) {
            0.0
        } else {
            pyin::hz_of(an.curves.pitch[j])
        }
    };
    let f0_out = |pos: f64| -> f64 {
        let j = ((pos / rate / hop).round() as usize).min(nf_out.saturating_sub(1));
        if out_curves.pitch.get(j).map_or(true, |v| v.is_nan()) {
            0.0
        } else {
            pyin::hz_of(out_curves.pitch[j])
        }
    };
    let runs_in: Vec<(f64, f64)> = an
        .runs
        .iter()
        .map(|&(a, b)| (a as f64 * hop * rate, b as f64 * hop * rate))
        .collect();
    let runs_out: Vec<(f64, f64)> = out_runs
        .iter()
        .map(|&(a, b)| (a as f64 * hop * rate, b as f64 * hop * rate))
        .collect();
    let marks_in = resynth::marks(&mono_in, an.rate as f32, &f0_in, &runs_in);
    let marks_out = resynth::marks(mono_out, an.rate as f32, &f0_out, &runs_out);
    let cores_in: Vec<(f64, f64)> = heard
        .iter()
        .map(|n| {
            let (a, b) = notes::core(n.a, n.b, hop);
            (a as f64 * hop * rate, b as f64 * hop * rate)
        })
        .collect();
    let cores_out: Vec<(f64, f64)> = cores_in
        .iter()
        .map(|&(a, b)| (cor.map.to_out(a), cor.map.to_out(b)))
        .collect();
    let (ji, si) = jitter_shimmer(&mono_in, &marks_in, &cores_in);
    let (jo, so) = jitter_shimmer(mono_out, &marks_out, &cores_out);
    let frames_in: Vec<usize> = heard
        .iter()
        .flat_map(|n| {
            let (a, b) = notes::core(n.a, n.b, hop);
            a..b
        })
        .collect();
    let frames_out: Vec<usize> = cores_out
        .iter()
        .flat_map(|&(a, b)| {
            ((a / rate / hop).round() as usize)..((b / rate / hop).round() as usize)
        })
        .collect();
    let hnr_in = hnr(&an.track, &frames_in);
    let hnr_out = hnr(&out_track, &frames_out);
    // unvoiced stretches between notes that kept their timing
    let mut corrs = Vec::new();
    let mut gaps: Vec<(f64, f64)> = Vec::new();
    if let Some(first) = an.notes.first() {
        gaps.push((0.0, first.start));
    }
    for w in an.notes.windows(2) {
        if !w[1].joined {
            gaps.push((w[0].end, w[1].start));
        }
    }
    for (a, b) in gaps {
        let (a, b) = (a + 0.01, b - 0.01);
        if b - a < 0.03 {
            continue;
        }
        let (sa, sb) = (a * rate, b * rate);
        let (oa, ob) = (cor.map.to_out(sa), cor.map.to_out(sb));
        if ((ob - oa) - (sb - sa)).abs() > 0.001 * rate {
            continue;
        }
        let off = (oa - sa).round() as isize + lead as isize;
        let (mut xy, mut xx, mut yy) = (0.0f64, 0.0f64, 0.0f64);
        for i in sa as usize..(sb as usize).min(mono_in.len()) {
            let o = i as isize + off;
            if o < 0 || o as usize >= whole.len() {
                continue;
            }
            let (x, y) = (mono_in[i] as f64, whole[o as usize] as f64);
            xy += x * y;
            xx += x * x;
            yy += y * y;
        }
        if xx > 1e-8 && yy > 1e-12 {
            corrs.push(xy / (xx * yy).sqrt());
        }
    }
    let unvoiced = (!corrs.is_empty()).then(|| {
        let mean = corrs.iter().sum::<f64>() / corrs.len() as f64;
        let worst = corrs.iter().cloned().fold(f64::MAX, f64::min);
        (corrs.len(), mean, worst)
    });
    Checks {
        notes: checks,
        transitions,
        formant,
        formant_big,
        jitter: (ji, jo),
        shimmer: (si, so),
        hnr: (hnr_in, hnr_out),
        unvoiced,
        out_track,
        out_curves,
    }
}

fn f1(x: f64) -> String {
    if x.is_nan() {
        "-".into()
    } else {
        format!("{:.1}", x)
    }
}

/// The before/after table and the checks, as text.
/// `beat_of` (take seconds to song beats) adds beats to the timing lines.
pub fn report(c: &Checks, beat_of: Option<&dyn Fn(f64) -> f64>) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "{:>3}  {:<10} {:<10} {:<6} {:<10} {:>6}  {:>5} {:>5}  {:>12} {:>12}  {:>6}\n",
        "#",
        "sung",
        "target",
        "from",
        "result",
        "error",
        "drift",
        "after",
        "vibrato",
        "after",
        "dB"
    ));
    for (k, n) in c.notes.iter().enumerate() {
        let b = &n.before;
        let vib = |v: Option<(f64, f64)>| {
            v.map_or("-".to_string(), |(r, e)| format!("{:.1}Hz ±{:.0}c", r, e))
        };
        let (res, err, drift_after, vib_after, db) = match &n.after {
            Some(a) => (
                notes::name_of(a.center),
                format!("{:+.1}", a.center - n.target),
                format!("{:.0}", a.drift),
                vib(a.vibrato),
                format!("{:+.1}", a.level_db - b.level_db),
            ),
            None => (
                if n.off { "(off)" } else { "(unvoiced)" }.into(),
                "-".into(),
                "-".into(),
                "-".into(),
                "-".into(),
            ),
        };
        s.push_str(&format!(
            "{:>3}  {:<10} {:<10} {:<6} {:<10} {:>6}  {:>5.0} {:>5}  {:>12} {:>12}  {:>6}\n",
            k + 1,
            notes::name_of(b.center),
            notes::name_of(n.target),
            n.why,
            res,
            err,
            b.drift,
            drift_after,
            vib(b.vibrato),
            vib_after,
            db
        ));
    }
    let summary = |min_len: f64| -> Option<(usize, f64, f64)> {
        let e: Vec<f64> = c
            .notes
            .iter()
            .filter(|n| n.before.len() >= min_len)
            .filter_map(|n| n.after.as_ref().map(|a| (a.center - n.target).abs()))
            .filter(|e| !e.is_nan())
            .collect();
        (!e.is_empty()).then(|| {
            (
                e.len(),
                e.iter().sum::<f64>() / e.len() as f64,
                e.iter().cloned().fold(0.0, f64::max),
            )
        })
    };
    if let Some((n, mean, worst)) = summary(0.0) {
        s.push_str(&format!(
            "pitch: {} notes, mean |error| {:.1} cents, worst {:.1}",
            n, mean, worst
        ));
        if let Some((n, mean, worst)) = summary(0.15) {
            s.push_str(&format!(
                "; held notes (150 ms+): {}, mean {:.1}, worst {:.1}",
                n, mean, worst
            ));
        }
        s.push('\n');
    }
    // notes the plan moved or stretched: where they were, where they were
    // asked to go, and where the output's voice actually starts
    for (k, n) in c.notes.iter().enumerate() {
        let b = &n.before;
        if (n.out_start - b.start).abs() < 0.001 && (n.out_end - b.end).abs() < 0.001 {
            continue;
        }
        let beats = |t: f64| beat_of.map_or(String::new(), |f| format!(" (beat {:.2})", f(t)));
        let moved = beat_of.map_or(String::new(), |f| {
            format!(", {:+.3} beat", f(n.out_start) - f(b.start))
        });
        let onset = match n.onset {
            Some(o) => format!(
                "; measured onset {:.3} s ({:+.0} ms from the plan)",
                o,
                1000.0 * (o - n.out_start)
            ),
            None if n.runs_on => "; the voice runs on into it, no onset to measure".to_string(),
            None if !b.joined && !n.off && n.out_start >= 0.0 => {
                format!("; no voice starts within {:.0} ms of the plan", 1000.0 * LOOK_S)
            }
            None => String::new(),
        };
        s.push_str(&format!(
            "timing: note {} start {:.3}{} -> {:.3}{} s ({:+.3} s{}), length {:.3} -> {:.3} s{}\n",
            k + 1,
            b.start,
            beats(b.start),
            n.out_start,
            beats(n.out_start),
            n.out_start - b.start,
            moved,
            b.len(),
            n.out_end - n.out_start,
            onset
        ));
    }
    let steps: Vec<_> = c
        .transitions
        .iter()
        .filter(|t| !t.3 && t.2.map_or(false, |a| a < 15.0) && t.1.map_or(true, |b| b >= 30.0))
        .collect();
    let measured: Vec<_> = c
        .transitions
        .iter()
        .filter(|t| t.1.is_some() && t.2.is_some())
        .collect();
    if !measured.is_empty() {
        let mb = measured.iter().map(|t| t.1.unwrap()).sum::<f64>() / measured.len() as f64;
        let ma = measured.iter().map(|t| t.2.unwrap()).sum::<f64>() / measured.len() as f64;
        s.push_str(&format!(
            "transitions: {} legato steps, 20-80% time {:.0} ms sung, {:.0} ms after; {} new hard steps (<15 ms){}\n",
            measured.len(),
            mb,
            ma,
            steps.len(),
            if steps.is_empty() {
                String::new()
            } else {
                format!(" at notes {}", steps.iter().map(|t| t.0.to_string()).collect::<Vec<_>>().join(","))
            }
        ));
    }
    if let Some((o, r, n)) = c.formant {
        s.push_str(&format!(
            "formants: envelope distance from the take {:.2} dB over {} frames (plain resampling: {:.2} dB)",
            o, n, r
        ));
        match c.formant_big {
            Some((o, r, n)) => s.push_str(&format!(
                "; over the {} frames moved a semitone or more {:.2} dB (resampling: {:.2} dB)\n",
                n, o, r
            )),
            None => s.push('\n'),
        }
    }
    s.push_str(&format!(
        "voice: jitter {}% -> {}%, shimmer {} -> {} dB, HNR {} -> {} dB\n",
        f2(c.jitter.0),
        f2(c.jitter.1),
        f2(c.shimmer.0),
        f2(c.shimmer.1),
        f1(c.hnr.0),
        f1(c.hnr.1)
    ));
    if let Some((n, mean, worst)) = c.unvoiced {
        s.push_str(&format!(
            "breaths/consonants: {} unstretched stretches, correlation with the take {:.3} (worst {:.3})\n",
            n, mean, worst
        ));
    }
    s
}

fn f2(x: f64) -> String {
    if x.is_nan() {
        "-".into()
    } else {
        format!("{:.2}", x)
    }
}

/// The pitch curve, every `step` frames: output seconds, take seconds,
/// note, sung, target and result in MIDI notes (cents / 100).
pub fn curve(an: &Analysis, cor: &Corrected, c: &Checks, step: usize) -> String {
    let hop = an.track.hop;
    let rate = an.rate as f64;
    let mut s = String::from("out_s\ttake_s\tnote\tsung\ttarget\tresult\n");
    let fmt = |v: f64| {
        if v.is_nan() {
            "-".to_string()
        } else {
            format!("{:.2}", v / 100.0)
        }
    };
    for (k, n) in an.notes.iter().enumerate() {
        for j in (n.a..n.b).step_by(step.max(1)) {
            let t_in = j as f64 * hop;
            let t_out = cor.map.to_out(t_in * rate) / rate;
            let jo = (t_out / hop).round() as usize;
            let after = c.out_curves.pitch.get(jo).cloned().unwrap_or(f64::NAN);
            s.push_str(&format!(
                "{:.3}\t{:.3}\t{}\t{}\t{}\t{}\n",
                t_out,
                t_in,
                k + 1,
                fmt(an.curves.pitch[j]),
                fmt(cor.target[j]),
                fmt(after)
            ));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::super::tests::sing;
    use super::super::{analyze, correct, note_table, plan, Request};
    use super::*;

    #[test]
    fn the_tail_of_the_note_before_is_no_onset() {
        // A3, 80 ms of silence, C4: as sung, and C4 a little later or earlier
        let rate = 24000.0;
        let mut x = sing(&|_| 5700.0, 0.5, rate);
        x.extend(vec![0.0; (0.08 * rate) as usize]);
        x.extend(sing(&|_| 6000.0, 0.5, rate));
        x.extend(vec![0.0; (0.2 * rate) as usize]);
        let an = analyze(&x, rate as u32);
        assert!(an.notes.len() == 2 && !an.notes[1].joined, "{}", note_table(&an, None));
        // `shift` in beats of half a second; `mute` leaves the moved note out
        let moved = |shift: &str, mute: bool| -> Checks {
            let mut req = Request::default();
            req.read_line(&format!("2 shift={}", shift)).unwrap();
            let mut cor = correct(&x, &x, &an, &plan(&an, &req, &|_| 0.5).0);
            if mute {
                let from = cor.lead + (cor.plans[1].out_start * rate as f64) as usize;
                cor.left[from..].fill(0.0);
                cor.right[from..].fill(0.0);
            }
            run(&an, &cor, &x, &x)
        };
        for shift in ["0", "0.06", "-0.04"] {
            let c = moved(shift, false);
            let note = &c.notes[1];
            let off = 1000.0 * (note.onset.expect("no onset") - note.out_start);
            assert!(off.abs() < 20.0, "shift={}: {:+.0} ms from the plan", shift, off);
        }
        // 60 ms earlier leaves a gap too short to hear: no onset, none missing
        let c = moved("-0.12", false);
        let said = report(&c, None);
        assert!(c.notes[1].onset.is_none() && c.notes[1].runs_on, "{}", said);
        assert!(said.contains("the voice runs on into it"), "{}", said);
        assert!(!said.contains("no voice starts"), "{}", said);
        // a note that isn't there is missing, also right after the one before
        for shift in ["0.12", "-0.12"] {
            let c = moved(shift, true);
            let said = report(&c, None);
            assert!(!c.notes[1].runs_on, "shift={}: {}", shift, said);
            assert!(said.contains("no voice starts"), "shift={}: {}", shift, said);
        }
    }

    #[test]
    fn an_onset_is_a_voice_after_none() {
        let (v, no) = (6000.0, f64::NAN);
        let line = [v, v, v, v, no, v, v, v, v, v];
        // right where the note before ends
        assert_eq!(onset(&line, 5, Some((0, 5)), 4), Some(5));
        // late, and at the start of the take
        assert_eq!(onset(&line, 4, Some((0, 4)), 4), Some(5));
        assert_eq!(onset(&line, 0, None, 4), Some(0));
        // one voice all through starts nowhere
        assert_eq!(onset(&[v; 10], 5, Some((0, 5)), 4), None);
    }
}
