// src/tune/chords/stroke.rs
//
// When each string of a strum was struck.
//
// Strings follow each other in 10 ms, and their partials lie 40 Hz apart:
// no window can tell both. But the fit knows the notes. If a string's lines
// begin too late, its attack is left over or goes to the notes that rang
// before; if too early, they have to be silent first, and a smooth envelope
// can't jump. So every string is tried at several times while the others stay
// where they are, and the one that leaves the least of the recording is right.

use super::fit::{Fit, KNOTS};
use super::{each, lines, Voice, STRUM};
use std::f64::consts::TAU;

/// The rounds of trying: a step in seconds, and how many of them to each side.
/// A string that does best at the edge is tried again from there.
const ROUNDS: [(f64, isize); 4] = [(0.010, 3), (0.005, 1), (0.002, 2), (0.001, 1)];
/// Partials up to here are enough to tell, Hz.
const TOP: f64 = 2500.0;
/// The sound that is fitted before and after a strum, and the part of it that
/// is compared, seconds.
const AROUND: (f64, f64) = (0.1, 0.14);
const NEAR: (f64, f64) = (0.045, 0.08);

/// Put each note's `on` where its string was struck. `x` at `rate`; the notes
/// know their pitch, and about when their strum was.
pub fn settle(x: &[f32], rate: f64, notes: &mut [Voice]) {
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&k| notes[k].on);
    let one = |&a: &usize, &b: &usize| ((notes[b].on - notes[a].on) as f64) < STRUM * rate;
    let strums: Vec<&[usize]> = order.chunk_by(one).collect();
    let found = each(strums.len(), |k| strum(x, rate, notes, strums[k]));
    for (&k, on) in strums.concat().iter().zip(found.concat()) {
        notes[k].on = on;
    }
}

/// When the strings of one strum were struck; `strum` says which notes they are.
fn strum(x: &[f32], rate: f64, notes: &[Voice], strum: &[usize]) -> Vec<usize> {
    let s = |t: f64| (t * rate) as usize;
    let mut notes = notes.to_vec();
    let (first, last) = (notes[strum[0]].on, notes[strum[strum.len() - 1]].on);
    let a = first.saturating_sub(s(AROUND.0));
    let b = (last + s(AROUND.1)).min(x.len());
    let near = first.saturating_sub(s(NEAR.0)) - a..(last + s(NEAR.1)).min(b) - a;
    let here = [x[a..b].to_vec()];
    let left = |notes: &[Voice]| {
        let mut lines = lines(notes, a, b, rate, (rate / KNOTS).round() as usize);
        lines.retain(|l| l.w < TAU * TOP / rate);
        let mut fit = Fit::new(&here, lines, rate);
        fit.run();
        fit.rest(near.clone())
    };
    let mut least = left(&notes);
    for (step, far) in ROUNDS {
        for &k in strum {
            let mut edge = true;
            while edge {
                edge = false;
                let held = notes[k].on;
                let mut best = held;
                for m in (-far..=far).filter(|m| *m != 0) {
                    let on = held.saturating_add_signed((m as f64 * step * rate) as isize);
                    notes[k].on = on;
                    let rest = left(&notes);
                    if rest < least {
                        (least, best, edge) = (rest, on, m.abs() == far);
                    }
                }
                notes[k].on = best;
            }
        }
    }
    strum.iter().map(|&k| notes[k].on).collect()
}
