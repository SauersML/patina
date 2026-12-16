// src/tune/follow.rs
//
// Which written note is each sung one? One by one that can't be told: a singer
// who is late by half a short note overlaps the next one more than their own.
// So all notes are read together and in order, the way one follows a singer in
// the score (dynamic programming, as in Dannenberg, "An On-Line Algorithm for
// Real-Time Accompaniment", ICMC 1984). A written note is begun once at most.
// It may be sung in several pieces, two may be heard as one, nobody may have
// sung it, and a sung note may be written nowhere: each has its price, and the
// cheapest reading of the whole take counts.
//
// The prices are natural logarithms of odds: a reading that costs 1 more is
// about three times less likely. What every other reading costs for a note
// says how clear its own is.

use super::notes::Note;
use super::Written;

/// A singer is at most about this far from the beat, seconds, ...
const LATE_S: f64 = 0.1;
/// ... and at best about this far, ...
const PROMPT_S: f64 = 0.04;
/// ... and this far from the pitch, cents.
const OFF_CENTS: f64 = 50.0;
/// A wrong pitch costs no more than this: the tuner is there to correct it.
const WRONG_PITCH: f64 = 3.0;
/// A shorter note hardly shows its pitch, seconds.
const SHORT_S: f64 = 0.15;
/// A sung note that is written nowhere; one shorter than `SHORT_S` is cheaper,
/// down to half.
const UNWRITTEN: f64 = 3.5;
/// A written note that nobody sang, or that the tuner didn't hear.
const UNSUNG: f64 = 3.0;
/// Two written notes heard as one; if one of them is shorter than `SHORT_S`
/// this is cheaper, down to half.
const TWO_IN_ONE: f64 = 2.0;
/// One more piece of a written note, and one that doesn't follow it legato.
const PIECE: f64 = 1.2;
const APART: f64 = 0.4;
/// Something is clear if every reading that says otherwise costs so much more.
const CLEAR: f64 = 1.0;
/// Nobody is this far off, seconds.
const REACH_S: f64 = 1.0;
/// So many clear notes tell a singer's habits.
const ENOUGH: usize = 8;

/// What a sung note is in the written melody.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// It begins this written note.
    Begins(usize),
    /// It is one more piece of this one.
    Goes(usize),
    Unwritten,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub part: Part,
    /// The written note whose pitch it has: that one, or the next if it was
    /// heard as one with it and is the longer part.
    pub tone: Option<usize>,
    /// No reading that would put it elsewhere is nearly as good, ...
    pub place: bool,
    /// ... and none that would give it another pitch.
    pub pitch: bool,
    /// If one would: the written note it is sung over, if it may be that one.
    pub over: Option<usize>,
}

/// What a sung note is, and the written note whose pitch it has.
type Reading = (Part, Option<usize>);

/// Whether the written note begun last may go on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Over,
    /// The last sung note was part of it.
    Sung,
    /// Something unwritten came since.
    Paused,
}

/// How many written notes are over or begun, and whether the last may go on.
type State = (usize, Held);

/// (Lab only: prices from outside, by number; NaN is the one in the code.
/// 9: the singer's lateness, 10: their tuning, 11: the next note's start,
/// 12: unclear goes to what is written there: 0 never, 1 always, 2 if it
/// is best read as a written one, 13: two in one.)
pub static KNOBS: [std::sync::atomic::AtomicU64; 14] = {
    const UNSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(f64_nan());
    [UNSET; 14]
};

const fn f64_nan() -> u64 {
    0x7ff8_0000_0000_0000
}

pub fn set(k: usize, price: f64) {
    KNOBS[k].store(price.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn knob(k: usize, price: f64) -> f64 {
    let v = f64::from_bits(KNOBS[k].load(std::sync::atomic::Ordering::Relaxed));
    if v.is_nan() {
        price
    } else {
        v
    }
}

/// Half the square up to 1, then straight on: far off is not absurd.
fn rising(x: f64) -> f64 {
    let x = x.abs();
    if x <= 1.0 {
        0.5 * x * x
    } else {
        x - 0.5
    }
}

/// (Sung in another octave a melody is still the same.)
fn off_pitch(cents: f64) -> f64 {
    rising(fold(cents) / knob(2, OFF_CENTS)).min(knob(3, WRONG_PITCH))
}

/// The same interval within half an octave, up or down.
fn fold(cents: f64) -> f64 {
    (cents + 600.0).rem_euclid(1200.0) - 600.0
}

struct Score<'a> {
    notes: &'a [Note],
    melody: &'a [Written],
    /// This singer's habits: how far from the beat, seconds, and how far
    /// above or below the written pitch as a whole, cents.
    late: f64,
    tuned: f64,
}

impl Score<'_> {
    /// How much of its pitch a sung note shows, 0..1.
    fn shows(&self, i: usize) -> f64 {
        (self.notes[i].len() / SHORT_S).min(1.0)
    }

    fn pitch(&self, i: usize, j: usize) -> f64 {
        self.shows(i) * off_pitch(self.notes[i].center - self.tuned - self.melody[j].cents)
    }

    /// Sung note `i` begins written note `j`: what its time costs.
    fn begins(&self, i: usize, j: usize) -> f64 {
        // (who is always in time is less likely to be off by chance)
        (self.late / knob(0, LATE_S)).ln() + rising((self.notes[i].start - self.melody[j].start) / self.late)
    }

    /// It is one more piece of written note `j`, and holds all up to `last`.
    fn goes(&self, i: usize, j: usize, last: usize) -> f64 {
        let n = &self.notes[i];
        // it can go on until the next one begins, but not start after its end
        let next = self.melody.get(last + 1).map_or(f64::INFINITY, |w| w.start);
        let over = (n.start - self.melody[j].end).max(if knob(11, 1.0) > 0.0 { n.end - next.max(self.melody[last].end) } else { 0.0 }).max(0.0);
        knob(6, PIECE) + if n.joined { 0.0 } else { knob(7, APART) } + rising(over / self.late)
    }

    /// Sung note `i`, which starts at `from` in written note `j`, may be the
    /// next one too: whose pitch it has then, and what that costs.
    fn two_in_one(&self, i: usize, j: usize, from: f64) -> Option<(usize, f64)> {
        let (w, next) = (&self.melody[j], self.melody.get(j + 1)?);
        let first = next.start - from;
        let second = self.notes[i].len() - first;
        let shorter = first.min(next.end - next.start);
        // (it has to go on well into the next, and nobody holds a rest)
        let both = first > 0.0 && second >= 0.5 * shorter && next.start - w.end < SHORT_S;
        let tone = if second > first { j + 1 } else { j };
        both.then(|| (tone, 0.5 * knob(13, TWO_IN_ONE) * (1.0 + (shorter / SHORT_S).min(1.0))))
    }

    fn unwritten(&self, i: usize) -> f64 {
        0.5 * knob(4, UNWRITTEN) * (1.0 + self.shows(i))
    }

    /// What sung note `i` can be in a state: its price, and the state after it.
    fn choices(&self, i: usize, (j, held): State) -> impl Iterator<Item = (Reading, f64, State)> {
        let mut all = [None; 5];
        if j < self.melody.len() {
            let (part, time) = (Part::Begins(j), self.begins(i, j));
            all[0] = Some(((part, Some(j)), time + self.pitch(i, j), (j + 1, Held::Sung)));
            all[1] = self.two_in_one(i, j, self.melody[j].start).map(|(tone, more)| {
                ((part, Some(tone)), time + more + self.pitch(i, tone), (j + 2, Held::Sung))
            });
        }
        if let (true, true, Some(j)) = (held != Held::Over, i > 0, j.checked_sub(1)) {
            let pitch = |tone: usize| {
                let own = self.pitch(i, tone);
                if held == Held::Sung && tone == j {
                    // (pieces of one note have the same pitch, right or wrong)
                    own.min(self.shows(i) * off_pitch(self.notes[i].center - self.notes[i - 1].center))
                } else {
                    own
                }
            };
            let part = Part::Goes(j);
            all[2] = Some(((part, Some(j)), self.goes(i, j, j) + pitch(j), (j + 1, Held::Sung)));
            all[3] = self.two_in_one(i, j, self.notes[i].start).map(|(tone, more)| {
                ((part, Some(tone)), self.goes(i, j, j + 1) + more + pitch(tone), (j + 2, Held::Sung))
            });
        }
        let after = if held == Held::Over { Held::Over } else { Held::Paused };
        all[4] = Some(((Part::Unwritten, None), self.unwritten(i), (j, after)));
        all.into_iter().flatten()
    }

    /// The states between sung note `i - 1` and `i`, all at an infinite price:
    /// only written notes within `REACH_S` of the two can be begun or missed.
    fn row(&self, i: usize) -> Row {
        let from = match i {
            0 => 0,
            _ => self.melody.partition_point(|w| w.start < self.notes[i - 1].start - REACH_S),
        };
        let to = match self.notes.get(i) {
            None => self.melody.len(),
            Some(n) => self.melody.partition_point(|w| w.start <= n.start + REACH_S),
        };
        Row { from, prices: vec![[f64::INFINITY; 3]; to - from + 1] }
    }
}

/// The best price for every state.
struct Row {
    from: usize,
    prices: Vec<[f64; 3]>,
}

impl Row {
    fn states(&self) -> impl DoubleEndedIterator<Item = State> {
        let from = self.from;
        let held = [Held::Over, Held::Sung, Held::Paused];
        (0..3 * self.prices.len()).map(move |k| (from + k / 3, held[k % 3]))
    }

    fn at(&self, (j, held): State) -> f64 {
        self.prices.get(j.wrapping_sub(self.from)).map_or(f64::INFINITY, |p| p[held as usize])
    }

    fn offer(&mut self, (j, held): State, price: f64) {
        if let Some(p) = self.prices.get_mut(j.wrapping_sub(self.from)) {
            p[held as usize] = p[held as usize].min(price);
        }
    }
}

fn median(mut of: Vec<f64>) -> f64 {
    of.sort_by(f64::total_cmp);
    of[of.len() / 2]
}

/// Read `notes` in `melody`; both are in order of their starts.
pub fn follow(notes: &[Note], melody: &[Written]) -> Vec<Found> {
    let first = read(&Score { notes, melody, late: knob(0, LATE_S), tuned: 0.0 });
    // then once more, knowing the singer from the notes that are clear
    let clear: Vec<(&Note, &Written, &Written)> = notes
        .iter()
        .zip(&first)
        .filter_map(|(n, f)| match (f.part, f.tone) {
            (Part::Begins(j), Some(tone)) if f.place => Some((n, &melody[j], &melody[tone])),
            _ => None,
        })
        .collect();
    if clear.len() < ENOUGH {
        return first;
    }
    // (1.48 times the median distance is the spread of a bell curve)
    let late = 1.48 * median(clear.iter().map(|(n, w, _)| (n.start - w.start).abs()).collect());
    let tuned = median(clear.iter().map(|(n, _, w)| fold(n.center - w.cents)).collect());
    let late = if knob(9, 1.0) > 0.0 { late } else { 1.0 };
    let tuned = tuned * knob(10, 1.0);
    read(&Score { notes, melody, late: late.clamp(knob(1, PROMPT_S), knob(0, LATE_S)), tuned: tuned.clamp(-50.0, 50.0) })
}

fn read(score: &Score) -> Vec<Found> {
    let (notes, melody) = (score.notes, score.melody);
    let n = notes.len();
    // up to every state from the beginning, and from there to the end
    let mut come: Vec<Row> = (0..=n).map(|i| score.row(i)).collect();
    let mut rest: Vec<Row> = (0..=n).map(|i| score.row(i)).collect();
    come[0].offer((0, Held::Over), 0.0);
    for i in 0..=n {
        let row = &mut come[i];
        for state in row.states() {
            let price = row.at(state) + knob(5, UNSUNG);
            row.offer((state.0 + 1, Held::Over), price);
        }
        if i < n {
            for state in come[i].states() {
                let price = come[i].at(state);
                for (_, more, next) in score.choices(i, state) {
                    come[i + 1].offer(next, price + more);
                }
            }
        }
    }
    for i in (0..=n).rev() {
        for state in rest[i].states().rev() {
            if i < n {
                for (_, more, next) in score.choices(i, state) {
                    let price = more + rest[i + 1].at(next);
                    rest[i].offer(state, price);
                }
            } else if state.0 == melody.len() {
                rest[i].offer(state, 0.0);
            }
            let price = knob(5, UNSUNG) + rest[i].at((state.0 + 1, Held::Over));
            rest[i].offer(state, price);
        }
    }
    (0..n)
        .map(|i| {
            // the cheapest reading of the take for each thing this note can be
            let mut readings: Vec<(Reading, f64)> = Vec::new();
            for state in come[i].states() {
                for (reading, more, next) in score.choices(i, state) {
                    let price = come[i].at(state) + more + rest[i + 1].at(next);
                    match readings.iter_mut().find(|r| r.0 == reading) {
                        Some(r) => r.1 = r.1.min(price),
                        None => readings.push((reading, price)),
                    }
                }
            }
            judge(&readings, melody, sung_over(&notes[i], melody))
        })
        .collect()
}

/// The written note that this one overlaps most.
fn sung_over(n: &Note, melody: &[Written]) -> Option<usize> {
    let over = |j: usize| n.end.min(melody[j].end) - n.start.max(melody[j].start);
    (0..melody.len()).filter(|&j| over(j) > 0.0).max_by(|&a, &b| over(a).total_cmp(&over(b)))
}

/// The cheapest of a note's readings, and what is clear about it.
fn judge(readings: &[(Reading, f64)], melody: &[Written], over: Option<usize>) -> Found {
    let &((part, tone), price) = readings.iter().min_by(|a, b| a.1.total_cmp(&b.1)).expect("a note can be unwritten");
    let near = || readings.iter().filter(move |r| r.1 < price + knob(8, CLEAR)).map(|r| r.0);
    // (a piece and an unwritten note have no place of their own)
    let place = |p: Part| match p {
        Part::Begins(j) => Some(j),
        _ => None,
    };
    let pitch = |tone: Option<usize>| tone.map(|j| melody[j].cents);
    let clear = near().all(|r| pitch(r.1) == pitch(tone));
    // (what is best read as unwritten is not pulled to what is written there)
    let over = over.filter(|_| !clear && (knob(12, 2.0) == 1.0 || knob(12, 2.0) == 2.0 && part != Part::Unwritten));
    Found {
        part,
        tone,
        place: near().all(|r| place(r.0) == place(part)),
        pitch: clear,
        over: over.filter(|&j| near().any(|r| r.1 == Some(j))),
    }
}

// (Lab only: open, so that the search can ask the tests.)
pub mod tests {
    use super::*;
    use crate::rng::Rng;
    use Part::*;

    /// A sung note: from, to, cents; joined to the one before if they touch.
    fn sung(notes: &[(f64, f64, f64)]) -> Vec<Note> {
        let note = |k: usize| {
            let (start, end, center) = notes[k];
            Note {
                a: (200.0 * start) as usize,
                b: (200.0 * end) as usize,
                start,
                end,
                center,
                drift: 0.0,
                vibrato: None,
                level_db: -20.0,
                joined: k > 0 && start - notes[k - 1].1 < 1e-9,
            }
        };
        (0..notes.len()).map(note).collect()
    }

    fn written(notes: &[(f64, f64, f64)]) -> Vec<Written> {
        notes.iter().map(|&(start, end, cents)| Written { start, end, cents }).collect()
    }

    fn parts(found: &[Found]) -> Vec<Part> {
        assert!(found.iter().all(|f| f.place), "{:?}", found);
        found.iter().map(|f| f.part).collect()
    }

    #[cfg_attr(test, test)]
    pub fn a_late_run_is_read_note_for_note() {
        // each of them overlaps the written note after its own the most
        let melody = [(0.0, 0.2, 6000.0), (0.2, 0.4, 6200.0), (0.4, 0.6, 6400.0), (0.6, 0.8, 6500.0)];
        let late = melody.map(|(a, b, c)| (a + 0.13, b + 0.13, c - 20.0));
        let all = vec![Begins(0), Begins(1), Begins(2), Begins(3)];
        assert_eq!(parts(&follow(&sung(&late), &written(&melody))), all);
        // an octave lower, too
        let low = late.map(|(a, b, c)| (a, b, c - 1200.0));
        assert_eq!(parts(&follow(&sung(&low), &written(&melody))), all);
        // and on one pitch, where only the order can tell
        let flat = melody.map(|(a, b, _)| (a, b, 6000.0));
        let late = late.map(|(a, b, _)| (a, b, 6000.0));
        assert_eq!(parts(&follow(&sung(&late), &written(&flat))), all);
    }

    #[cfg_attr(test, test)]
    pub fn a_note_in_two_pieces_is_one_and_a_ghost_is_none() {
        let melody = written(&[(0.0, 1.0, 6000.0), (1.0, 2.0, 6300.0)]);
        // the first is heard as two, and between them and the second squeaks
        // something short
        let notes = sung(&[(0.05, 0.4, 6010.0), (0.4, 0.7, 5985.0), (0.78, 0.82, 7600.0), (1.06, 1.9, 6290.0)]);
        assert_eq!(parts(&follow(&notes, &melody)), vec![Begins(0), Goes(0), Unwritten, Begins(1)]);
        // a wrong pitch held in two pieces is one wrong note, but a semitone
        // up from the right one can be meant
        let wrong = follow(&sung(&[(0.05, 0.4, 6310.0), (0.4, 0.9, 6300.0)]), &melody[..1]);
        assert!(parts(&wrong) == [Begins(0), Goes(0)] && wrong.iter().all(|f| f.pitch), "{:?}", wrong);
        let up = follow(&sung(&[(0.05, 0.4, 6000.0), (0.4, 0.9, 6100.0)]), &melody[..1]);
        assert!(up[0].pitch && !up[1].pitch && up[1].over == Some(0), "{:?}", up);
    }

    /// Twelve notes of 0.4 s that go up and down by whole tones.
    fn scale_run() -> Vec<(f64, f64, f64)> {
        let note = |k: usize| (0.4 * k as f64, 0.4 * k as f64 + 0.4, 6000.0 + 200.0 * (k % 3) as f64);
        (0..12).map(note).collect()
    }

    #[cfg_attr(test, test)]
    pub fn a_slide_up_to_a_note_belongs_to_it() {
        // the singer is in time; two notes begin a semitone and a half too
        // low, in a piece of its own that is nearer to the note before
        let melody = scale_run();
        let (mut notes, mut want) = (Vec::new(), Vec::new());
        for (k, &(from, to, cents)) in melody.iter().enumerate() {
            let slides = k == 4 || k == 8;
            if slides {
                notes.push((from, from + 0.12, cents - 150.0));
                want.push(Begins(k));
            }
            notes.push((if slides { from + 0.12 } else { from }, to, cents - 10.0));
            want.push(if slides { Goes(k) } else { Begins(k) });
        }
        let found = follow(&sung(&notes), &written(&melody));
        assert_eq!(parts(&found), want);
        assert!(found.iter().all(|f| f.pitch), "{:?}", found);
    }

    #[cfg_attr(test, test)]
    pub fn two_written_notes_heard_as_one_keep_their_place_and_pitch() {
        // a short note leads into a long one a semitone up, and another short
        // one ends a long one; the tuner heard neither by itself
        let mut melody = scale_run();
        (melody[4], melody[5]) = ((1.6, 1.68, 6300.0), (1.68, 2.4, 6400.0));
        (melody[8], melody[9]) = ((3.2, 3.9, 6400.0), (3.9, 4.0, 6500.0));
        let mut notes = melody.clone();
        notes[4] = (1.6, 2.4, 6350.0);
        (notes[8], notes[9]) = ((3.2, 3.7, 6400.0), (3.7, 4.0, 6420.0));
        notes.remove(5);
        let found = follow(&sung(&notes), &written(&melody));
        let clear = |part: Part, tone: usize| Found { part, tone: Some(tone), place: true, pitch: true, over: None };
        assert_eq!(found[4], clear(Begins(4), 5));
        assert_eq!((found[7], found[8]), (clear(Begins(8), 8), clear(Goes(8), 8)));
        assert_eq!((found[5], found[9]), (clear(Begins(6), 6), clear(Begins(10), 10)));
    }

    #[cfg_attr(test, test)]
    pub fn a_singer_who_is_flat_as_a_whole_is_understood() {
        // the last note is as far from one written note as from the other,
        // and 45 cents flat like all the rest: then it is the higher one
        let (mut melody, mut notes) = (scale_run(), scale_run());
        melody.extend([(6.0, 6.2, 6000.0), (6.4, 6.6, 6100.0)]);
        notes.push((6.2, 6.4, 6100.0));
        notes.iter_mut().for_each(|n| n.2 -= 45.0);
        let found = follow(&sung(&notes), &written(&melody));
        assert_eq!(found[12], Found { part: Begins(13), tone: Some(13), place: true, pitch: true, over: None });
        // alone it could be either
        let alone = follow(&sung(&notes[12..]), &written(&melody[12..]));
        assert!(!alone[0].pitch, "{:?}", alone);
    }

    #[cfg_attr(test, test)]
    pub fn a_missing_note_shifts_nobody() {
        let melody = [(0.0, 0.25, 6000.0), (0.25, 0.5, 6000.0), (0.5, 0.75, 6200.0), (0.75, 1.0, 6000.0)];
        // the tuner heard the first two as one
        let notes = sung(&[(0.04, 0.55, 6000.0), (0.55, 0.8, 6190.0), (0.8, 1.05, 6005.0)]);
        assert_eq!(parts(&follow(&notes, &written(&melody))), vec![Begins(0), Begins(2), Begins(3)]);
        // nothing sung, nothing written, and a verse that nobody wrote down
        assert!(follow(&[], &written(&melody)).is_empty());
        assert_eq!(parts(&follow(&notes, &[])), vec![Unwritten; 3]);
        let later = melody.map(|(a, b, c)| (a + 60.0, b + 60.0, c));
        assert_eq!(parts(&follow(&notes, &written(&later))), vec![Unwritten; 3]);
    }

    #[cfg_attr(test, test)]
    pub fn a_note_between_two_is_not_clear() {
        let melody = written(&[(0.0, 0.2, 6000.0), (0.4, 0.6, 6000.0)]);
        let one = |start: f64| follow(&sung(&[(start, start + 0.2, 6000.0)]), &melody)[0];
        // (both have the same pitch)
        assert!(!one(0.2).place && one(0.2).pitch);
        assert_eq!(one(0.05), Found { part: Begins(0), tone: Some(0), place: true, pitch: true, over: None });
        assert_eq!(one(0.35), Found { part: Begins(1), tone: Some(1), place: true, pitch: true, over: None });
        let melody = written(&[(0.0, 0.2, 6000.0), (0.4, 0.6, 6200.0)]);
        let between = follow(&sung(&[(0.2, 0.4, 6100.0)]), &melody)[0];
        assert!(!between.place && !between.pitch, "{:?}", between);
    }

    /// Every reading there is, tried one after another.
    fn try_all(
        score: &Score,
        state: State,
        price: f64,
        so_far: &mut Vec<Reading>,
        all: &mut Vec<(Vec<Reading>, f64)>,
    ) {
        let i = so_far.len();
        if i == score.notes.len() {
            all.push((so_far.clone(), price + knob(5, UNSUNG) * (score.melody.len() - state.0) as f64));
            return;
        }
        for j in state.0..=score.melody.len() {
            let missed = knob(5, UNSUNG) * (j - state.0) as f64;
            let state = if j == state.0 { state } else { (j, Held::Over) };
            for (reading, more, next) in score.choices(i, state) {
                so_far.push(reading);
                try_all(score, next, price + missed + more, so_far, all);
                so_far.pop();
            }
        }
    }

    #[cfg_attr(test, test)]
    pub fn no_reading_is_better_than_the_one_found() {
        let mut rng = Rng::new(5);
        let mut unclear = 0;
        for _ in 0..200 {
            let mut some = |most: f64| -> Vec<(f64, f64, f64)> {
                let mut at = 0.0;
                let count = (most * (0.5 + 0.5 * rng.bipolar() as f64)).round() as usize;
                (0..count)
                    .map(|_| {
                        // (half of them slurred)
                        let start = at + 0.1 * (rng.bipolar() as f64).max(0.0);
                        at = start + 0.17 + 0.13 * rng.bipolar() as f64;
                        (start, at, 6000.0 + 100.0 * (3.0 * rng.bipolar() as f64).round())
                    })
                    .collect()
            };
            let (notes, melody) = (sung(&some(4.0)), written(&some(4.0)));
            let score = Score { notes: &notes, melody: &melody, late: knob(0, LATE_S), tuned: 0.0 };
            let mut all = Vec::new();
            try_all(&score, (0, Held::Over), 0.0, &mut Vec::new(), &mut all);
            for (i, found) in read(&score).iter().enumerate() {
                let mut readings: Vec<(Reading, f64)> = Vec::new();
                for (each, price) in &all {
                    match readings.iter_mut().find(|r| r.0 == each[i]) {
                        Some(r) => r.1 = r.1.min(*price),
                        None => readings.push((each[i], *price)),
                    }
                }
                let price = |f: &Found| readings.iter().find(|r| r.0 == (f.part, f.tone)).unwrap().1;
                let best = judge(&readings, &melody, None);
                // (two readings can cost the same)
                assert!((price(found) - price(&best)).abs() < 1e-9, "{:?} {:?}", notes, melody);
                let same = (found.place, found.pitch) == (best.place, best.pitch);
                assert!(same, "{:?} {:?} {:?}", found, best, readings);
                unclear += !(found.place && found.pitch) as usize;
            }
        }
        assert!(unclear > 10, "only clear ones");
    }
}
