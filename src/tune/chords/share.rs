// src/tune/chords/share.rs
//
// Partials of different notes that stand on one line, shared out.
//
// The third partial of E and the second of B are one line to any filter. Two
// things tell them apart. Their beats: with each note's envelope known in
// shape, two complex sizes explain how the line swells and fades (common
// amplitude modulation: Li, Woodruff & Wang, IEEE TASLP 17(7), 2009). And
// their neighbours: a note's partials follow a smooth envelope over their
// number (Virtanen & Klapuri, ICASSP 2002), so its clear partials say how
// loud the hidden one should be.

use super::fit::{Fit, C};

/// How far a real partial strays from its model, as a share of its size.
const STRAY: f64 = 0.3;

/// One note's partial on a line: its envelope there, a vector a channel.
pub struct Part {
    pub line: usize,
    pub note: usize,
    pub c: Vec<Vec<C>>,
}

/// A partial's power as far as it is known: first knot of the take's clock,
/// log power a knot, and how far to trust it (0..1).
struct Known {
    h: usize,
    first: isize,
    log: Vec<f64>,
    trust: f64,
}

/// log power partial `h` should have at each of `n` knots from `first`: a
/// straight line in log h through its neighbours, leaning towards 6 dB an
/// octave. And how far to trust it.
fn guess(known: &[Known], h: usize, first: isize, n: usize) -> Option<(Vec<f64>, f64)> {
    let near: Vec<(&Known, f64, f64)> = known
        .iter()
        .filter(|k| k.h != h)
        .map(|k| {
            let w = k.trust * (-(k.h.abs_diff(h) as f64) / 2.0).exp();
            (k, w, (k.h as f64 / h as f64).ln())
        })
        .filter(|k| k.1 > 1e-3)
        .collect();
    let sum: f64 = near.iter().map(|k| k.1).sum();
    if near.is_empty() {
        return None;
    }
    let mx = near.iter().map(|k| k.1 * k.2).sum::<f64>() / sum;
    let sxx: f64 = near.iter().map(|k| k.1 * (k.2 - mx).powi(2)).sum();
    let lean = 0.1 * sum;
    let log = (0..n as isize)
        .map(|m| {
            let at = |k: &Known| {
                k.log[(m + first - k.first).clamp(0, k.log.len() as isize - 1) as usize]
            };
            let my = near.iter().map(|k| k.1 * at(k.0)).sum::<f64>() / sum;
            let sxy: f64 = near.iter().map(|k| k.1 * (k.2 - mx) * (at(k.0) - my)).sum();
            my - (sxy - 2.0 * lean) / (sxx + lean) * mx
        })
        .collect();
    Some((log, sum / (sum + 1.0)))
}

/// Solve a small Hermitian system in place (Gauss without pivots: the
/// matrix has 1 added to its diagonal).
fn solve(a: &mut [Vec<C>], b: &mut [Vec<C>]) {
    let n = a.len();
    let over = |x: C, y: C| x * y.conj() * (1.0 / y.power());
    for p in 0..n {
        for r in 0..n {
            if r != p {
                let k = over(a[r][p], a[p][p]);
                for q in p..n {
                    let v = a[p][q];
                    a[r][q] -= k * v;
                }
                for q in 0..b[r].len() {
                    let v = b[p][q];
                    b[r][q] -= k * v;
                }
            }
        }
    }
    for p in 0..n {
        for v in b[p].iter_mut() {
            *v = over(*v, a[p][p]);
        }
    }
}

/// One complex size per member and channel, so that sum of size x shape is
/// the line. `power`: the line's, a knot. Also how well each member can be
/// told from the others (0..1).
fn beats(line: &[&[C]], power: &[f64], shape: &[Vec<C>]) -> (Vec<Vec<C>>, Vec<f64>) {
    // every moment weighs by its own level; knots within 0.1 s repeat each other
    let scale = 1.0 / (0.1 * super::fit::KNOTS * STRAY * STRAY);
    let with = |a: &[C], b: &[C]| {
        let mut s = C::default();
        for ((a, b), p) in a.iter().zip(b).zip(power) {
            s += a.conj() * *b * (1.0 / p);
        }
        s * scale
    };
    let n = shape.len();
    let mut g: Vec<Vec<C>> = (0..n)
        .map(|i| (0..n).map(|j| with(&shape[i], &shape[j])).collect())
        .collect();
    let told = (0..n)
        .map(|i| {
            let alike = |j: usize| (g[i][j].power() / (g[i][i].0 * g[j][j].0 + 1e-30)).sqrt();
            1.0 - (0..n).filter(|&j| j != i).map(alike).fold(0.0, f64::max)
        })
        .collect();
    let mut z: Vec<Vec<C>> = shape
        .iter()
        .map(|s| line.iter().map(|c| with(s, c)).collect())
        .collect();
    for (i, row) in g.iter_mut().enumerate() {
        row[i] += C(1.0, 0.0);
    }
    solve(&mut g, &mut z);
    (z, told)
}

/// Every line handed out to the partials that stand on it. `sounds`: each
/// note's first sample and the one after its last.
pub fn share(fit: &Fit, sounds: &[(usize, usize)]) -> Vec<Part> {
    let mut power = fit.power(&fit.c);
    let tiny = 1e-9 * power.iter().fold(0.0, |a: f64, &b| a.max(b)) + 1e-30;
    power.iter_mut().for_each(|p| *p += tiny);
    let mut known: Vec<Vec<Known>> = sounds.iter().map(|_| Vec::new()).collect();
    let mut parts = Vec::new();
    // each crowded line with its members' carriers, 0 while they don't sound
    let mut crowds = Vec::new();
    for (i, l) in fit.lines.iter().enumerate() {
        let first = (l.on as f64 / fit.d as f64).round() as isize;
        let p = fit.of(&power, i);
        if let [(note, h, _)] = l.members[..] {
            let log = p.iter().map(|p| p.ln()).collect();
            known[note].push(Known {
                h,
                first,
                log,
                trust: 1.0,
            });
            let c = fit.c.iter().map(|c| fit.of(c, i).to_vec()).collect();
            parts.push(Part { line: i, note, c });
            continue;
        }
        let turns: Vec<Vec<C>> = l
            .members
            .iter()
            .map(|&(note, _, w)| {
                (0..l.knots)
                    .map(|m| {
                        let t = l.on + m * fit.d;
                        let (on, off) = sounds[note];
                        if t + fit.d / 2 < on || t > off + fit.d / 2 {
                            return C::default();
                        }
                        C::cis((w - l.w) * t as f64)
                    })
                    .collect()
            })
            .collect();
        crowds.push((i, first, turns));
    }
    let line = |i: usize| -> Vec<&[C]> { fit.c.iter().map(|c| fit.of(c, i)).collect() };
    // what the beats alone say, everybody's share being the same
    for (i, first, turns) in &crowds {
        let p = fit.of(&power, *i);
        let even: Vec<Vec<C>> = turns
            .iter()
            .map(|t| {
                let part = |m: usize| {
                    (p[m] / turns.iter().map(|t| t[m].power()).sum::<f64>().max(1.0)).sqrt()
                };
                t.iter().enumerate().map(|(m, t)| *t * part(m)).collect()
            })
            .collect();
        let (z, told) = beats(&line(*i), p, &even);
        for (q, &(note, h, _)) in fit.lines[*i].members.iter().enumerate() {
            if told[q] > 0.3 {
                let gain = z[q].iter().map(|z| z.power()).sum::<f64>() / z[q].len() as f64;
                let log = even[q]
                    .iter()
                    .zip(p)
                    .map(|(e, p)| (gain * e.power() + 1e-12 * p).ln())
                    .collect();
                known[note].push(Known {
                    h,
                    first: *first,
                    log,
                    trust: told[q] * told[q],
                });
            }
        }
    }
    for (i, first, turns) in &crowds {
        let p = fit.of(&power, *i);
        let n = p.len();
        let want: Vec<(Vec<f64>, f64)> = fit.lines[*i]
            .members
            .iter()
            .map(|&(note, h, _)| {
                guess(&known[note], h, *first, n)
                    .unwrap_or_else(|| (p.iter().map(|p| (p / 4.0).ln()).collect(), 0.3))
            })
            .collect();
        // what is there, split, each share drawn to what its neighbours say
        let mut shape: Vec<Vec<C>> = turns.iter().map(|_| vec![C::default(); n]).collect();
        let mut part: Vec<Vec<f64>> = shape.iter().map(|_| vec![0.0; n]).collect();
        for m in 0..n {
            let there = |q: usize| turns[q][m].power();
            let floor = 1e-3 * p[m];
            let mut a: Vec<f64> = (0..turns.len())
                .map(|q| there(q) * (want[q].0[m].min(p[m].ln() + 3.0).exp() + floor))
                .collect();
            for _ in 0..20 {
                let sum = a.iter().sum::<f64>() + 1e-30;
                for (q, a) in a.iter_mut().enumerate() {
                    let (log, trust) = (&want[q].0, want[q].1);
                    let got = (p[m] * *a / sum + 1e-30).ln();
                    *a = there(q) * (((1.0 - trust) * got + trust * log[m]).exp() + floor);
                }
            }
            let sum = a.iter().sum::<f64>() + 1e-30;
            for q in 0..a.len() {
                part[q][m] = p[m] * a[q] / sum;
                shape[q][m] = turns[q][m] * part[q][m].sqrt();
            }
        }
        let (z, _) = beats(&line(*i), p, &shape);
        // what two steady partials do not explain goes to each by its size
        let weight = |q: usize, m: usize| {
            let z = z[q].iter().map(|z| z.power()).sum::<f64>() / z[q].len() as f64;
            z * shape[q][m].power() + 0.05 * part[q][m] + 1e-30
        };
        let mut each: Vec<Vec<Vec<C>>> = shape.iter().map(|_| Vec::new()).collect();
        for (ch, c) in line(*i).iter().enumerate() {
            let mut out: Vec<Vec<C>> = shape.iter().map(|_| Vec::with_capacity(n)).collect();
            for m in 0..n {
                let mut left = c[m];
                for q in 0..shape.len() {
                    left -= shape[q][m] * z[q][ch];
                }
                let sum: f64 = (0..shape.len()).map(|q| weight(q, m)).sum();
                for (q, out) in out.iter_mut().enumerate() {
                    out.push(shape[q][m] * z[q][ch] + left * (weight(q, m) / sum));
                }
            }
            each.iter_mut().zip(out).for_each(|(e, o)| e.push(o));
        }
        for (c, &(note, _, _)) in each.into_iter().zip(&fit.lines[*i].members) {
            parts.push(Part { line: *i, note, c });
        }
    }
    parts
}
