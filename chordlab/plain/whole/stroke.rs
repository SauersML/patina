// A trial: one time for all strings of a strum, moved together. Otherwise like src/tune/chords/stroke.rs.

use super::fit::{Fit, KNOTS};
use super::{each, lines, Voice, STRUM};
use std::f64::consts::TAU;

const ROUNDS: [(f64, isize); 4] = [(0.010, 3), (0.005, 1), (0.002, 2), (0.001, 1)];
const TOP: f64 = 2500.0;
const AROUND: (f64, f64) = (0.1, 0.14);
const NEAR: (f64, f64) = (0.045, 0.08);

pub fn settle(x: &[f32], rate: f64, notes: &mut [Voice]) {
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&k| notes[k].on);
    let one = |&a: &usize, &b: &usize| ((notes[b].on - notes[a].on) as f64) < STRUM * rate;
    let strums: Vec<&[usize]> = order.chunk_by(one).collect();
    let found = each(strums.len(), |k| strum(x, rate, notes, strums[k]));
    for (s, on) in strums.iter().zip(found) {
        s.iter().for_each(|&k| notes[k].on = on);
    }
}

fn strum(x: &[f32], rate: f64, notes: &[Voice], strum: &[usize]) -> usize {
    let s = |t: f64| (t * rate) as usize;
    let mut notes = notes.to_vec();
    let first = notes[strum[0]].on;
    let a = first.saturating_sub(s(AROUND.0));
    let b = (first + s(AROUND.1)).min(x.len());
    let near = first.saturating_sub(s(NEAR.0)) - a..(first + s(NEAR.1)).min(b) - a;
    let here = [x[a..b].to_vec()];
    let mut left = |on: usize| {
        strum.iter().for_each(|&k| notes[k].on = on);
        let mut lines = lines(&notes, a, b, rate, (rate / KNOTS).round() as usize);
        lines.retain(|l| l.w < TAU * TOP / rate);
        let mut fit = Fit::new(&here, lines, rate);
        fit.run();
        fit.rest(near.clone())
    };
    let (mut best, mut least) = (first, left(first));
    for (step, far) in ROUNDS {
        let mut edge = true;
        while edge {
            edge = false;
            let held = best;
            for m in (-far..=far).filter(|m| *m != 0) {
                let on = held.saturating_add_signed((m as f64 * step * rate) as isize);
                let rest = left(on);
                if rest < least {
                    (least, best, edge) = (rest, on, m.abs() == far);
                }
            }
        }
    }
    best
}
