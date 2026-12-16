// src/tune/chords/mod.rs
//
// One note inside a chord: move it, mute it, change its level.
//
//   hear.rs    where the written notes are in the take: when each begins and
//              ends, its pitch and its stiffness
//   stroke.rs  when each string of a strum was struck, to the millisecond
//   fit.rs     every partial of every note, fitted together
//   share.rs   partials that lie on top of each other, shared out
//   take.rs    a song's `chords=` track and its `tune` lines
//   (here)     the edit: a changed note's partials are taken out of the
//              recording and put back where they should be
//
// The pick, the hammer and everything else that is no partial stays as it
// was recorded, and so does every line no changed note stands on.
// docs/chord-tuning.md has the measurements and the sources.

mod fit;
pub mod hear;
mod share;
mod stroke;
pub mod take;

use fit::{add, Fit, Line, C};
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Partials above this stay in the recording as they are, Hz.
const TOP: f64 = 10_000.0;
/// Partials closer than this are one line to the fit, Hz.
const MERGE: f64 = 5.0;
/// The take is fitted in pieces of about this length, seconds, that end
/// where a note begins and fade into each other.
const PIECE: f64 = 2.0;
const FADE: f64 = 0.05;
/// A note that ends this soon after another begins was ended by it, seconds.
const STRUM: f64 = 0.05;
/// A line fades out over this many knots where its note ends.
const END: f64 = 2.0;

/// One note of a chord.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    /// Its first sample and the one after its last.
    pub on: usize,
    pub off: usize,
    /// Partial h is at `h f0 sqrt(1 + b h^2)`, Hz.
    pub f0: f64,
    pub b: f64,
    /// Its partials just after the onset, dBFS r.m.s.; those it shares with
    /// another note count in full.
    pub level_db: f64,
}

impl Voice {
    pub fn partial(&self, h: usize) -> f64 {
        partial(self.f0, self.b, h)
    }
}

/// Where partial h of a string of stiffness b is, Hz.
fn partial(f0: f64, b: f64, h: usize) -> f64 {
    let h = h as f64;
    h * f0 * (1.0 + b * h * h).sqrt()
}

/// What to do with a note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub cents: f64,
    /// 0 mutes it.
    pub gain: f64,
}

impl Change {
    pub const NONE: Change = Change {
        cents: 0.0,
        gain: 1.0,
    };
}

/// Where the fit lets go of each note. A strum ends what rang until then, and
/// those notes' own ends lie 20 ms later. There a string struck again would
/// be two lines on one place, which no fit can tell apart.
fn ends(notes: &[Voice], rate: f64) -> Vec<usize> {
    let soon = (STRUM * rate) as usize;
    let end = |n: &Voice| {
        let on = notes.iter().map(|m| m.on);
        let strum = on.filter(|&t| t > n.on && t < n.off && t + soon >= n.off);
        strum.min().unwrap_or(n.off)
    };
    notes.iter().map(end).collect()
}

/// The lines the notes' partials make in the samples `a..b`, counted from a.
fn lines(notes: &[Voice], a: usize, b: usize, rate: f64, d: usize) -> Vec<Line> {
    let ends = ends(notes, rate);
    let mut all: Vec<(f64, usize, usize)> = Vec::new();
    for (k, n) in notes.iter().enumerate() {
        if n.on.max(a) + 3 * d < ends[k].min(b) {
            let audible = |h: &usize| n.partial(*h) < TOP.min(0.45 * rate);
            all.extend((1..).take_while(audible).map(|h| (n.partial(h), k, h)));
        }
    }
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut groups: Vec<Vec<(f64, usize, usize)>> = Vec::new();
    for p in all {
        match groups.last_mut() {
            Some(g) if p.0 - g[g.len() - 1].0 < MERGE && g.iter().all(|q| q.1 != p.1) => g.push(p),
            _ => groups.push(vec![p]),
        }
    }
    // a note that begins when the others on its place have ended is a new line
    let mut apart: Vec<Vec<(f64, usize, usize)>> = Vec::new();
    for mut g in groups {
        g.sort_by_key(|p| notes[p.1].on);
        let mut end = 0;
        for p in g {
            if notes[p.1].on >= end {
                apart.push(Vec::new());
            }
            apart.last_mut().unwrap().push(p);
            end = end.max(ends[p.1]);
        }
    }
    let w = |f: f64| TAU * f / rate;
    apart
        .iter()
        .map(|g| {
            let on = g.iter().map(|p| notes[p.1].on.max(a)).min().unwrap() - a;
            let off = g.iter().map(|p| ends[p.1].min(b)).max().unwrap() - a;
            // the lowest partial number is as a rule the loudest
            let lead = g.iter().min_by_key(|p| p.2).unwrap();
            Line {
                on,
                knots: (off - on) / d + 1,
                w: w(lead.0),
                members: g.iter().map(|&(f, k, h)| (k, h, w(f))).collect(),
            }
        })
        .collect()
}

/// `job(0)`, `job(1)` and so on up to `n`, on all threads there are.
fn each<T: Send>(n: usize, job: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads.min(n) {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                if k >= n {
                    break;
                }
                let made = job(k);
                done.lock().unwrap().push((k, made));
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// What the changes add to the recording between samples a and b.
fn piece(
    x: &[Vec<f32>],
    rate: f64,
    notes: &[Voice],
    changes: &[Change],
    a: usize,
    b: usize,
) -> Vec<Vec<f32>> {
    let x: Vec<Vec<f32>> = x.iter().map(|x| x[a..b].to_vec()).collect();
    let mut diff = vec![vec![0.0f32; b - a]; x.len()];
    let d = (rate / fit::KNOTS).round() as usize;
    let mut fit = Fit::new(&x, lines(notes, a, b, rate, d), rate);
    fit.run();
    let here = |t: usize| t.saturating_sub(a);
    let sounds: Vec<(usize, usize)> = notes.iter().map(|n| (here(n.on), here(n.off))).collect();
    let parts = share::share(&fit, &sounds);
    let mut at: Vec<Vec<&share::Part>> = fit.lines.iter().map(|_| Vec::new()).collect();
    for p in &parts {
        at[p.line].push(p);
    }
    for (i, (l, parts)) in fit.lines.iter().zip(&at).enumerate() {
        if parts.iter().all(|p| changes[p.note] == Change::NONE) {
            continue;
        }
        // A line's last knot holds from where the fit let go of the note to
        // where the note ends, and there the line fades back to the recording.
        // Where only the piece ends the note rings on, and the pieces fade
        // into each other.
        let last = l.on + (l.knots - 1) * d;
        let off = l.members.iter().map(|m| sounds[m.0].1).max().unwrap();
        let rings = off >= b - a;
        let held = (off.min(b - a) - last) / d + rings as usize;
        let fade = |c: &[C], g: f64| -> Vec<C> {
            let end = c.len() - 1 + held;
            let ramp = |m: usize| ((end - m) as f64 / END).min(1.0);
            (0..=end)
                .map(|m| c[m.min(c.len() - 1)] * if rings { g } else { g * ramp(m) })
                .collect()
        };
        for (ch, diff) in diff.iter_mut().enumerate() {
            let whole = fit.of(&fit.c[ch], i);
            let start = l.w * l.on as f64;
            add(diff, l.on, l.w, start, &fade(whole, -1.0), d);
            // Partials nobody could tell apart came out in step, so their
            // powers add up to too little: give each its due.
            let sum = |c: &[C]| c.iter().map(|c| c.power()).sum::<f64>();
            let shares: f64 = parts.iter().map(|p| sum(&p.c[ch])).sum();
            let due = (sum(whole) / (shares + 1e-30)).clamp(1.0, 4.0).sqrt();
            for (p, &(_, _, w)) in parts.iter().zip(&l.members) {
                let c = changes[p.note];
                if c.gain == 0.0 {
                    continue;
                }
                // the new pitch starts in phase with the old at the onset
                let extra = w * ((c.cents / 1200.0).exp2() - 1.0);
                let since = (l.on + a) as f64 - notes[p.note].on as f64;
                let c = fade(&p.c[ch], c.gain * due);
                add(diff, l.on, l.w + extra, start + extra * since, &c, d);
            }
        }
    }
    diff
}

/// Apply `changes` (one a note) to a take, a vector a channel.
pub fn change(x: &[Vec<f32>], rate: f64, notes: &[Voice], changes: &[Change]) -> Vec<Vec<f32>> {
    let mut out = x.to_vec();
    let len = x.first().map_or(0, |c| c.len());
    let fade = (FADE * rate) as usize;
    // pieces end just before a strum begins
    let mut ends = vec![0];
    let mut on: Vec<usize> = notes
        .iter()
        .map(|n| n.on.saturating_sub(fade / 10))
        .collect();
    on.sort();
    on.dedup_by(|t, first| *t < *first + (STRUM * rate) as usize);
    for t in on {
        if t as f64 > ends[ends.len() - 1] as f64 + PIECE * rate {
            ends.push(t);
        }
    }
    ends.push(len);
    let pieces: Vec<(usize, usize)> = ends
        .windows(2)
        .map(|e| (e[0].saturating_sub(fade), e[1]))
        .filter(|&(a, b)| {
            notes
                .iter()
                .zip(changes)
                .any(|(n, c)| *c != Change::NONE && n.on < b && n.off > a)
        })
        .collect();
    let diffs = each(pieces.len(), |k| {
        piece(x, rate, notes, changes, pieces[k].0, pieces[k].1)
    });
    for ((a, b), diff) in pieces.into_iter().zip(diffs) {
        for (out, diff) in out.iter_mut().zip(diff) {
            for (t, (o, v)) in out[a..b].iter_mut().zip(diff).enumerate() {
                let rise = if a == 0 { 1.0 } else { t as f32 / fade as f32 };
                let fall = if b == len {
                    1.0
                } else {
                    (b - a - t) as f32 / fade as f32
                };
                *o += v * rise.min(fall).min(1.0);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
