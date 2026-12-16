// How far off its written pitch each note sounds.
//
// While a note is held, the lowest three of its partials that the spectra of
// listen.rs can tell apart are looked up where they should be, and read where
// they are: the top of the line, by a parabola through its three strongest
// bins, good to a cent or two. A partial that another note of the same track
// sits on is left alone, and so is one near a note let go a moment ago. Those
// higher up don't stand in for it: a stiff string has them sharp, and other
// strings ring there. A vibrato averages out; a note that bends, or ends
// before a spectrum fits inside it, is not read, nor one whose partials do not
// agree: a strong line of something else may lie nearer to a partial's place
// than a semitone.

use super::score::Note;
use super::{HOP, N, RATE};

const BIN: f32 = RATE / N as f32;
/// Partials are read from here up: below, a semitone is less than a bin.
const LOWEST_HZ: f32 = 180.0;
/// A note lower than this has them too close together to tell apart.
const LOWEST_NOTE_HZ: f32 = 65.0;
const HIGHEST_HZ: f32 = 4000.0;
const PARTIALS: usize = 3;
/// How far from its place a partial is looked for.
const REACH_CENTS: f32 = 60.0;
/// A line stands this far (in power) over what is four bins beside it.
const LINE: f32 = 10.0;
/// Spectra a note needs to be read at all, and how far its readings may
/// scatter.
const LOOKS: usize = 4;
const SCATTER_CENTS: f64 = 20.0;
/// A note with a single partial to read is not believed to be further off.
const ALONE_CENTS: f64 = 25.0;
/// A note let go may ring on this long.
const RINGS_S: f64 = 0.7;

/// The notes of one track, and what has been read of them.
#[derive(Default)]
pub(super) struct Tuner {
    /// Which of the song's notes, and the note.
    notes: Vec<(usize, Note)>,
    first: usize,
    /// Of each, its partials from LOWEST_HZ up.
    read: Vec<[Reading; PARTIALS]>,
}

/// Sums over what was read of a partial: the weights, the cents and their
/// squares, weighted, and the number of spectra.
#[derive(Clone, Copy, Default)]
struct Reading {
    weight: f64,
    cents: f64,
    squares: f64,
    looks: usize,
}

pub(super) fn hz(pitch: f32) -> f32 {
    440.0 * ((pitch - 69.0) / 12.0).exp2()
}

impl Tuner {
    /// For the notes of `channel`, out of all of the song's.
    pub fn new(all: &[Note], channel: u16) -> Self {
        let mine = |n: &Note| n.channel == channel && n.pitch.is_some();
        let notes: Vec<_> = all.iter().enumerate().filter(|(_, n)| mine(n)).map(|(i, n)| (i, n.clone())).collect();
        Self { read: vec![Default::default(); notes.len()], notes, first: 0 }
    }

    /// Spectrum `f` of the track; `power` gives that of one bin, both sides
    /// added up.
    pub fn look(&mut self, f: usize, power: impl Fn(usize) -> f32) {
        let half = 0.5 * N as f64 / RATE as f64;
        let t = f as f64 * HOP as f64 / RATE as f64;
        while self.notes.get(self.first).is_some_and(|(_, n)| n.end + RINGS_S < t) {
            self.first += 1;
        }
        let sounding = |n: &Note| n.start <= t + half && n.end + RINGS_S >= t - half;
        let near: Vec<usize> = (self.first..self.notes.len())
            .take_while(|&i| self.notes[i].1.start <= t + half)
            .filter(|&i| sounding(&self.notes[i].1))
            .collect();
        for &i in &near {
            let n = &self.notes[i].1;
            // (the attack is not in tune yet)
            if n.moves || t - half < n.start + 0.03 || t + half > n.end {
                continue;
            }
            let own = hz(n.pitch.unwrap_or(69.0));
            if own < LOWEST_NOTE_HZ {
                continue;
            }
            let others: Vec<f32> =
                near.iter().filter(|&&j| j != i).filter_map(|&j| self.notes[j].1.pitch).map(hz).collect();
            let first = (LOWEST_HZ / own).ceil().max(1.0) as usize;
            for k in first..first + PARTIALS {
                let at = own * k as f32;
                if at > HIGHEST_HZ {
                    break;
                }
                let reach = (at * ((REACH_CENTS / 1200.0).exp2() - 1.0)).max(1.5 * BIN);
                let taken = |o: &f32| (at / o).round() >= 1.0 && ((at / o).round() * o - at).abs() < reach + 3.0 * BIN;
                if others.iter().any(taken) {
                    continue;
                }
                let Some((bin, weight)) = line(at, reach, &power) else { continue };
                let (weight, cents) = (weight as f64, 1200.0 * (bin * BIN / at).log2() as f64);
                // (low down a semitone is less than the bins looked through:
                // a guitar's open G rings beside its F#)
                if cents.abs() > REACH_CENTS as f64 {
                    continue;
                }
                let read = &mut self.read[i][k - first];
                read.weight += weight;
                read.cents += weight * cents;
                read.squares += weight * cents * cents;
                read.looks += 1;
            }
        }
    }

    /// Each note that could be read: which of the song's, and how many cents
    /// off its pitch it sounds.
    pub fn readings(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        let good = |((i, _), all): (&(usize, Note), &[Reading; PARTIALS])| {
            let all: Vec<&Reading> = all.iter().filter(|r| r.looks >= LOOKS).collect();
            let sum = |of: fn(&Reading) -> f64| all.iter().map(|r| of(r)).sum::<f64>();
            let weight = sum(|r| r.weight).max(1e-30);
            let mean = sum(|r| r.cents) / weight;
            let scatter = (sum(|r| r.squares) / weight - mean * mean).max(0.0).sqrt();
            // (by number, not by power: the strongest one may be the wrong one)
            let agree = all.iter().filter(|r| (r.cents / r.weight.max(1e-30) - mean).abs() < SCATTER_CENTS).count();
            let sure = agree >= 2 || (all.len() == 1 && mean.abs() < ALONE_CENTS);
            (sure && scatter < SCATTER_CENTS).then_some((*i, mean as f32))
        };
        self.notes.iter().zip(&self.read).filter_map(good)
    }
}

/// The spectral line within `reach` of `at` Hz: its place in bins, and its
/// power.
fn line(at: f32, reach: f32, power: &impl Fn(usize) -> f32) -> Option<(f32, f32)> {
    let (lo, hi) = (((at - reach) / BIN).floor() as usize, ((at + reach) / BIN).ceil() as usize);
    let top = (lo..=hi).max_by(|&a, &b| power(a).total_cmp(&power(b)))?;
    // (at the edge, the line is something else's)
    if top == lo || top == hi || top < 5 {
        return None;
    }
    let [a, b, c] = [top - 1, top, top + 1].map(|k| power(k).max(1e-30));
    if b < LINE * power(top - 4).max(power(top + 4)) {
        return None;
    }
    let (a, b2, c) = (a.ln(), b.ln(), c.ln());
    let bend = a - 2.0 * b2 + c;
    let off = if bend < 0.0 { 0.5 * (a - c) / bend } else { 0.0 };
    Some((top as f32 + off, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two seconds of `sound`, read as the notes given (start, end, pitch).
    fn read(sound: impl Fn(f32) -> f32, notes: &[(f64, f64, f32)]) -> Vec<(usize, f32)> {
        let all: Vec<Note> = notes
            .iter()
            .map(|&(start, end, pitch)| Note {
                channel: 1,
                start,
                end,
                pitch: Some(pitch),
                moves: false,
                held: true,
                kick: false,
            })
            .collect();
        let mut tuner = Tuner::new(&all, 1);
        let window = super::super::hann(N);
        for f in 1..(2.0 * RATE) as usize / HOP {
            let mut re: Vec<f32> =
                (0..N).map(|i| window[i] * sound(((f * HOP + i) as f32 - N as f32 / 2.0) / RATE)).collect();
            let mut im = vec![0.0; N];
            crate::spectral::fft(&mut re, &mut im, false);
            tuner.look(f, |k| re[k] * re[k] + im[k] * im[k]);
        }
        tuner.readings().collect()
    }

    /// A tone with five partials, `cents` off its key.
    fn tone(pitch: f32, cents: f32, t: f32) -> f32 {
        let f = hz(pitch + cents / 100.0);
        (1..=5).map(|k| 0.1 / k as f32 * (std::f32::consts::TAU * f * k as f32 * t).sin()).sum()
    }

    #[test]
    fn a_note_is_read_to_a_cent_or_two() {
        for pitch in [38.0, 50.0, 57.0, 69.0, 81.0, 93.0] {
            for cents in [-35.0, 0.0, 14.0] {
                let got = read(|t| tone(pitch, cents, t), &[(0.0, 2.0, pitch)]);
                assert!(got.len() == 1 && (got[0].1 - cents).abs() < 2.0, "{pitch} {cents}: {got:?}");
            }
        }
    }

    /// Two notes at once are read apart, a vibrato has its middle, and a
    /// short note and silence say nothing.
    #[test]
    fn chords_vibrato_and_silence() {
        let got = read(|t| tone(50.0, 12.0, t) + tone(57.0, -9.0, t), &[(0.0, 2.0, 50.0), (0.0, 2.0, 57.0)]);
        assert!((got[0].1 - 12.0).abs() < 3.0 && (got[1].1 + 9.0).abs() < 3.0, "{got:?}");
        let wide = |t: f32| {
            let phase = 440.0 * t + 440.0 * 0.0145 / 5.5 / std::f32::consts::TAU * (1.0 - (std::f32::consts::TAU * 5.5 * t).cos());
            0.1 * (std::f32::consts::TAU * phase).sin()
        };
        let got = read(wide, &[(0.0, 2.0, 69.0)]);
        assert!(got[0].1.abs() < 6.0, "{got:?}");
        assert!(read(|t| tone(69.0, 0.0, t), &[(0.0, 0.15, 69.0)]).is_empty());
        assert!(read(|_| 0.0, &[(0.0, 2.0, 69.0)]).is_empty());
        // a strong line 87 cents over the key is another's: the note's own
        // two partials are read
        let sine = |f: f32, t: f32| (std::f32::consts::TAU * f * t).sin();
        let other = |t: f32| 0.3 * sine(hz(66.87), t) + 0.02 * (sine(hz(78.0), t) + sine(3.0 * hz(66.0), t));
        let got = read(other, &[(0.0, 2.0, 66.0)]);
        assert!(got.len() == 1 && got[0].1.abs() < 3.0, "{got:?}");
        // an open string a semitone over it, twice as strong: what can be read
        // of the note is its own
        let ringing = |t: f32| tone(66.0, 5.0, t) + 0.2 * sine(hz(67.0), t);
        let got = read(ringing, &[(0.0, 2.0, 66.0)]);
        assert!(got.len() == 1 && (got[0].1 - 5.0).abs() < 4.0, "{got:?}");
    }

    /// A guitar's low F# under F#, D and F#, which lie on its lowest partials:
    /// its fifth is a little sharp, and near its seventh another string rings
    /// at E. It is not read, not even as 27 cents sharp. Never run.
    #[test]
    fn a_covered_note_is_not_read_by_its_upper_partials() {
        let sine = |f: f32, t: f32| (std::f32::consts::TAU * f * t).sin();
        let upper = |t: f32| 0.02 * sine(5.0 * hz(42.1), t) + 0.04 * sine(hz(76.0), t);
        let lower = |t: f32| (1..=4).map(|k| 0.1 * sine(k as f32 * hz(42.0), t)).sum::<f32>();
        let over = [54.0, 62.0, 66.0];
        let chord = |t: f32| lower(t) + upper(t) + over.iter().map(|p| 0.1 * sine(hz(*p), t)).sum::<f32>();
        let notes: Vec<(f64, f64, f32)> = [42.0].iter().chain(&over).map(|p| (0.0, 2.0, *p)).collect();
        let got = read(chord, &notes);
        assert!(got.iter().all(|(note, _)| *note != 0), "{got:?}");
        // the same string by itself is in tune
        let got = read(|t| lower(t) + upper(t), &notes[..1]);
        assert!(got.len() == 1 && got[0].1.abs() < 3.0, "{got:?}");
    }
}
