// src/tune/meant.rs
//
// Which note was meant, and how sure is that? All notes of a take are read
// together, with a model of how people sing:
//
//     sung = the note meant + the singer's slow drift + an error,
//
// and the error is larger on short notes. The notes meant lie on semitones,
// follow each other in usual steps and belong to a key. A pass forward and
// one backward give every note its chances. The parts are known: a hidden
// melody under a sung line (Nishikimi et al. 2020), and a reference that
// wanders slowly while people sing (Mauch, Frieler and Dixon 2014).
//
// The size of the errors, of the walk and of the start, how often a slip
// happens and how much lies in the key were learned on the odd takes of
// vocadito (singers alone, Bittner et al. 2021); a note of its even takes is as
// likely under them. A wider search fitted slightly better and found fewer
// notes that we had put wrong, so the first numbers stay. The usual steps,
// the time after which the drift is forgotten and the two halves of `doubt`
// were set by hand.

use super::notes::{name_of, Note};
use super::Scale;

/// Cents: a slip, and how often one happens.
const WIDE: f64 = 90.0;
const SLIPS: f64 = 0.3;
/// The drift: cents in the first second of a walk, how far from the
/// semitones a singer starts, and after how many seconds it is forgotten.
const WALK: f64 = 2.0;
const START: f64 = 20.0;
const FORGET_S: f64 = 20.0;
/// How much of a melody lies in its key.
const IN_KEY: f64 = 0.985;
/// How often a sung line steps by 0, 1, 2 .. 7 semitones, up or down.
const STEPS: [f64; 8] = [0.24, 0.10, 0.17, 0.07, 0.045, 0.035, 0.01, 0.02];
const LEAP: f64 = 0.004;

/// Candidates: the notes nearest to the sung one. Drifts: -70 to 70 cents.
const NOTES: usize = 5;
const DRIFTS: usize = 29;
const MAJOR: [i64; 7] = [0, 2, 4, 5, 7, 9, 11];

fn drift(d: usize) -> f64 {
    5.0 * d as f64 - 70.0
}

fn bell(x: f64, wide: f64) -> f64 {
    (-0.5 * (x / wide).powi(2)).exp() / wide
}

/// How likely an error of `x` cents is where `usual` is the usual one.
fn error(x: f64, usual: f64) -> f64 {
    (1.0 - SLIPS) * bell(x, usual) + SLIPS * bell(x, WIDE)
}

/// What a sung note probably was.
#[derive(Clone, Copy, Debug)]
pub struct Meant {
    /// The likeliest note, cents, and its chance; then the next likely one.
    pub note: f64,
    pub sure: f64,
    pub or: f64,
    /// Where the singer was then: cents beside the semitones.
    pub drift: f64,
}

impl Meant {
    /// How far the voice was from this note, for a singer who was where this
    /// one was: 1 is the usual error at the note's length.
    fn off(&self, n: &Note) -> f64 {
        (n.center - self.note - self.drift) / n.usual_error()
    }

    /// How much there is to look at. Half of it: another note than the
    /// nearest one was meant. The other half: too far off for its length,
    /// where one note in twenty gets to 2.
    fn doubt(&self, n: &Note) -> f64 {
        let nearest = 100.0 * (n.center / 100.0).round();
        let other = if self.note == nearest { 1.0 - self.sure } else { self.sure };
        other + 0.5 * self.off(n).abs()
    }
}

/// The notes to look at first: the most doubtful tenth of the take, by time.
pub fn unsure(notes: &[Note], scale: Option<&Scale>) -> Vec<(usize, Meant)> {
    let mut all: Vec<(usize, Meant)> = meant(notes, scale).into_iter().enumerate().collect();
    all.sort_by(|a, b| b.1.doubt(&notes[b.0]).total_cmp(&a.1.doubt(&notes[a.0])));
    all.truncate(notes.len() / 10);
    all.sort_by_key(|a| a.0);
    all
}

/// That list, a line for each note.
pub fn report(notes: &[Note], scale: Option<&Scale>) -> String {
    let line = |(k, m): (usize, Meant)| {
        let n = &notes[k];
        format!(
            "? @{:.2}s {}, or {} ({:.0} % sure), sung {}\n",
            0.5 * (n.start + n.end),
            name_of(m.note),
            name_of(m.or),
            100.0 * m.sure,
            name_of(n.center)
        )
    };
    unsure(notes, scale).into_iter().map(line).collect()
}

type Grid = [[f64; DRIFTS]; NOTES];

/// Divide by the sum.
fn even_out(g: &mut Grid) {
    let sum: f64 = g.iter().flatten().sum();
    g.iter_mut().flatten().for_each(|x| *x /= sum);
}

/// The chance of each pitch class: the twelve keys, weighed by how well the
/// whole take fits them.
fn classes(notes: &[Note]) -> [f64; 12] {
    let in_key = |key: i64, class: i64| {
        if MAJOR.contains(&(class - key).rem_euclid(12)) {
            IN_KEY / 7.0
        } else {
            (1.0 - IN_KEY) / 5.0
        }
    };
    let fits: Vec<f64> = (0..12)
        .map(|key| {
            let one = |n: &Note| {
                let near = (n.center / 100.0).round() as i64;
                let fit = |t: i64| error(n.center - 100.0 * t as f64, n.usual_error().hypot(START)) * in_key(key, t);
                (near - 2..=near + 2).map(fit).sum::<f64>().ln()
            };
            notes.iter().map(one).sum()
        })
        .collect();
    let best = fits.iter().copied().fold(f64::MIN, f64::max);
    let share: Vec<f64> = fits.iter().map(|f| (f - best).exp()).collect();
    let all: f64 = share.iter().sum();
    std::array::from_fn(|c| (0..12).map(|k| share[k as usize] / all * in_key(k, c as i64)).sum())
}

/// How the drift goes on after `secs`: from each drift to each other.
fn walk(secs: f64) -> Vec<[f64; DRIFTS]> {
    let secs = secs.max(0.05);
    let back = (-secs / FORGET_S).exp();
    let wide = (WALK * WALK * secs + (1.0 - back * back) * START * START).sqrt();
    (0..DRIFTS)
        .map(|a| {
            let mut to: [f64; DRIFTS] = std::array::from_fn(|b| bell(drift(b) - back * drift(a), wide));
            let sum: f64 = to.iter().sum();
            to.iter_mut().for_each(|x| *x /= sum);
            to
        })
        .collect()
}

/// The notes one may go to, as semitones: those of the scale, or all.
fn goals(n: &Note, scale: Option<&Scale>) -> [i64; NOTES] {
    let near = (n.center / 100.0).round() as i64;
    let allowed = |t: &i64| {
        scale.map_or(true, |s| s.classes.contains(&(t.rem_euclid(12) as i32)))
    };
    // an octave has one of them at least
    let mut all: Vec<i64> = (near - 36..=near + 36).filter(allowed).collect();
    all.sort_by(|a, b| {
        let far = |t: &i64| (n.center - 100.0 * *t as f64).abs();
        far(a).total_cmp(&far(b))
    });
    std::array::from_fn(|c| all[c])
}

/// Read all notes of a take together. In a scale only its notes are meant;
/// without one, or with `auto` or `chromatic`, the key is weighed from what
/// is sung.
pub fn meant(notes: &[Note], scale: Option<&Scale>) -> Vec<Meant> {
    if notes.is_empty() {
        return Vec::new();
    }
    let scale = scale.filter(|s| (1..12).contains(&s.classes.len()));
    let class = if scale.is_some() { [1.0; 12] } else { classes(notes) };
    let to: Vec<[i64; NOTES]> = notes.iter().map(|n| goals(n, scale)).collect();
    let semitone = |k: usize, c: usize| to[k][c];
    let sung: Vec<Grid> = (0..notes.len())
        .map(|k| {
            std::array::from_fn(|c| {
                let t = semitone(k, c);
                std::array::from_fn(|d| {
                    let off = notes[k].center - 100.0 * t as f64 - drift(d);
                    error(off, notes[k].usual_error()) * class[t.rem_euclid(12) as usize]
                })
            })
        })
        .collect();
    let step = |k: usize, a: usize, b: usize| {
        let far = (semitone(k, b) - semitone(k - 1, a)).unsigned_abs() as usize;
        STEPS.get(far).copied().unwrap_or(LEAP)
    };
    let walks: Vec<_> =
        notes.windows(2).map(|w| walk(w[1].start - w[0].start)).collect();
    // forward: what the notes up to here say
    let mut ahead: Vec<Grid> = Vec::with_capacity(notes.len());
    let mut g: Grid = std::array::from_fn(|c| std::array::from_fn(|d| sung[0][c][d] * bell(drift(d), START)));
    even_out(&mut g);
    ahead.push(g);
    for k in 1..notes.len() {
        let last = &ahead[k - 1];
        let stepped: Grid = std::array::from_fn(|c| {
            std::array::from_fn(|d| (0..NOTES).map(|a| last[a][d] * step(k, a, c)).sum())
        });
        let mut g: Grid = std::array::from_fn(|c| {
            std::array::from_fn(|d| {
                let come: f64 = (0..DRIFTS).map(|a| stepped[c][a] * walks[k - 1][a][d]).sum();
                sung[k][c][d] * come
            })
        });
        even_out(&mut g);
        ahead.push(g);
    }
    // backward: what the notes after it say
    let mut after: Grid = [[1.0; DRIFTS]; NOTES];
    let mut out = vec![Meant { note: 0.0, sure: 0.0, or: 0.0, drift: 0.0 }; notes.len()];
    for k in (0..notes.len()).rev() {
        let mut g: Grid = std::array::from_fn(|c| std::array::from_fn(|d| ahead[k][c][d] * after[c][d]));
        even_out(&mut g);
        let chance = |c: usize| g[c].iter().sum::<f64>();
        let mut order: [usize; NOTES] = std::array::from_fn(|c| c);
        order.sort_by(|&a, &b| chance(b).total_cmp(&chance(a)));
        let [best, next, ..] = order;
        let sure = chance(best);
        out[k] = Meant {
            note: 100.0 * semitone(k, best) as f64,
            sure,
            or: 100.0 * semitone(k, next) as f64,
            drift: (0..DRIFTS).map(|d| drift(d) * g[best][d]).sum::<f64>() / sure,
        };
        if k > 0 {
            let heard: Grid = std::array::from_fn(|c| {
                std::array::from_fn(|d| {
                    (0..DRIFTS).map(|b| walks[k - 1][d][b] * sung[k][c][b] * after[c][b]).sum()
                })
            });
            after = std::array::from_fn(|a| {
                std::array::from_fn(|d| (0..NOTES).map(|c| step(k, a, c) * heard[c][d]).sum())
            });
            even_out(&mut after);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tune::{analyze, tests::sing};

    fn line(cents: &[f64]) -> Vec<Note> {
        let one = analyze(&sing(&|_| 6000.0, 0.5, 24000.0), 24000).notes[0].clone();
        let note = |(k, &c): (usize, &f64)| {
            let start = 0.5 * k as f64;
            Note { start, end: start + 0.45, center: c, joined: false, ..one.clone() }
        };
        cents.iter().enumerate().map(note).collect()
    }

    #[test]
    fn a_singer_who_sinks_is_not_wrong() {
        // C D E F G F E D C, each note 5 cents lower than the one before
        let scale = [0.0, 200.0, 400.0, 500.0, 700.0, 500.0, 400.0, 200.0, 0.0];
        let sung: Vec<f64> =
            scale.iter().enumerate().map(|(k, c)| 6000.0 + c - 5.0 * k as f64).collect();
        for (m, (c, k)) in meant(&line(&sung), None).iter().zip(scale.iter().zip(0..)) {
            assert_eq!(m.note, 6000.0 + c, "note {}: {:?}", k, m);
            assert!(m.sure > 0.6, "note {}: {:?}", k, m);
        }
        let last = meant(&line(&sung), None)[8];
        assert!(last.drift < -15.0, "{:?}", last);
    }

    #[test]
    fn a_note_between_two_belongs_to_the_key() {
        // 40 cents over F#, in C major: nearer to F#, but G was meant
        let notes = line(&[6000.0, 6200.0, 6400.0, 6500.0, 6640.0, 6900.0, 7100.0, 7200.0]);
        let m = meant(&notes, None);
        assert_eq!((m[4].note, m[4].or), (6700.0, 6600.0), "{:?}", m[4]);
        assert!(meant(&[], None).is_empty());
        // the list names it, and nothing else of these eight
        assert!(unsure(&notes, None).is_empty());
        let mut long = notes.clone();
        long.extend(line(&[7100.0, 6900.0, 6700.0, 6500.0]));
        for (k, n) in long.iter_mut().enumerate() {
            (n.start, n.end) = (0.5 * k as f64, 0.5 * k as f64 + 0.45);
        }
        let said = report(&long, None);
        assert!(said.lines().count() == 1 && said.starts_with("? @2.23s G4, or "), "{}", said);
        assert!(said.ends_with("% sure), sung F#4+40c\n"), "{}", said);
        // in a scale only its notes are meant, however far they are
        let only = |s: &str| meant(&notes, Some(&Scale::parse(s).unwrap()))[4].note;
        assert_eq!((only("D:major"), only("C:major"), only("C,D")), (6600.0, 6700.0, 6200.0));
        assert_eq!((only("auto"), only("chromatic")), (6700.0, 6700.0));
    }
}
