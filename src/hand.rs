// The hand: changes one note, or one point of a lane, in a song's text.
//
// The song file is the song, so a window that lets go of a note changes the
// characters of that note and leaves every other one alone:
//
//   C4:1 R:1 D4     C4 half a beat longer    C4:1.5 R:0.5 D4
//   >16 E4:2        E4 a beat later          >17 E4:2
//   (C4 R:1)x8      C4 up a tone             (D4 R:1)x8, all eight of them
//   C4:1 R:3 D4     E4 a beat behind C4      C4:1 R:1 E4:1 R:1 D4
//
// New notes and those taken out are in hand/notes.rs, a track's level in
// hand/level.rs, the characters in hand/text.rs, what it says when it can't
// in hand/words.rs.
//
// Where a note stands is the song reader's own word (song/places.rs), and so
// is the last check (hand/check.rs): the new text is read again, and if
// anything but this note and its copies is played differently, the edit is
// refused. What
// follows a note stays where it is. A longer or later note takes its time
// from the rest behind it and stops at its neighbour.

mod check;
mod level;
mod line;
mod notes;
mod text;
mod words;

pub use line::{Line, Tone};
pub use text::{back, put, Splice};
pub use words::{Also, Refused, Why};

use crate::song::places::{By, Place, Step, What};
use crate::song::recordings::Recordings;
use crate::song::{read_with_places, strip_comment, Song};
use std::path::{Path, PathBuf};
use text::{number, round, seek_by, tidy, Token};

/// Beats closer than this are the same place.
const SAME: f64 = 1e-5;

/// What to do to a step, in beats and semitones as it is heard: inside a
/// phrase that plays twice as long, half as much is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    /// So many semitones up, for one of the step's notes.
    Pitch { note: usize, by: i32 },
    Later(f64),
    /// Down to nothing, the note is taken out.
    Longer(f64),
    Velocity(f32),
    /// A lane's point.
    Value(f32),
    /// In a rest, or in the way to a `>` (see `room_at`): a new note, so
    /// many beats after that begins. Without a level it is as loud as the
    /// track has it.
    Note { after: f64, beats: f64, key: i32, level: Option<f32> },
    /// The step is taken out, or only one of its notes.
    Out { note: Option<usize> },
    /// The level of the track the step plays on (see `level`).
    Level(f32),
}

/// A song's text, and every step it plays.
pub struct Hand {
    pub text: String,
    /// The song as the text says it: no vocal tuned yet, nothing bounced.
    pub song: Song,
    /// In the order they are read: line by line, and a phrase where it is
    /// played.
    pub steps: Vec<Step>,
    folder: Option<PathBuf>,
    recordings: Recordings,
}

/// An edit that was made.
pub struct Moved {
    /// The song now.
    pub hand: Hand,
    /// The steps in it that changed: the one that was meant, and its copies
    /// in the same order (none, if it was taken out or the track was meant).
    pub steps: Vec<usize>,
    /// What was done: as asked, or as far as there was room.
    pub edit: Edit,
    pub splices: Vec<Splice>,
    /// What else that brings with it, for a window to say.
    pub also: Vec<Also>,
}

/// What stands beside a step, the same for each of its copies.
enum Beside {
    /// Nothing that would move along, and so many beats to the next note.
    Free(f64),
    /// Beats that can be given and taken: a rest, a hold, the way to the next
    /// point. Only the first two can go altogether.
    Time { place: Place, beats: f64, goes: bool },
    /// `>16`, and the beats back to where the note before it ends.
    Seek { place: Place, room: f64 },
    Wall(Why),
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Before,
    After,
}

impl Hand {
    /// `folder` is where the song lies: the files it names are looked for
    /// there first.
    pub fn read(text: &str, folder: Option<&Path>) -> Result<Self, String> {
        Self::read_on(text, folder, Recordings::default())
    }

    /// The song after a change, whoever made it. A recording that it still
    /// names is only opened again if its file is another one now.
    pub fn again(&self, text: &str) -> Result<Self, String> {
        Self::read_on(text, self.folder.as_deref(), self.recordings.clone())
    }

    fn read_on(text: &str, folder: Option<&Path>, mut recordings: Recordings) -> Result<Self, String> {
        let (song, steps) = read_with_places(text, folder, &mut recordings)?;
        Ok(Self { text: text.to_string(), song, steps, folder: folder.map(Path::to_path_buf), recordings })
    }

    /// Every step written with the same characters as step `i`, itself too.
    pub fn copies(&self, i: usize) -> Vec<usize> {
        let place = self.steps[i].place;
        (0..self.steps.len()).filter(|&k| self.steps[k].place == place).collect()
    }

    /// The line a step is written on.
    pub fn line(&self, i: usize) -> usize {
        1 + self.text.as_bytes()[..self.steps[i].place.from].iter().filter(|b| **b == b'\n').count()
    }

    /// Whether step `i` is a note or a point: something to take hold of.
    pub fn is_grip(&self, i: usize) -> bool {
        match &self.steps[i].what {
            What::Notes { pitches, .. } => !pitches.is_empty(),
            What::Point { .. } | What::Played { .. } => true,
            What::Other => !self.is_pause(i),
            What::Hold | What::Seek | What::BarLine => false,
        }
    }

    /// Change step `i` and its copies, and nothing else. A note that would
    /// run into its neighbour goes as far as there is room.
    pub fn edit(&self, i: usize, edit: Edit) -> Result<Moved, Refused> {
        if let Edit::Level(to) = edit {
            return self.set_level(i, to);
        }
        let refused = |why| Refused { line: self.line(i), why };
        // (behind the last step there is one new note, whatever its copies do)
        let behind = self.is_behind(i, edit);
        let copies = if behind { vec![i] } else { self.copies(i) };
        let (edit, splices) = self.splices(i, &copies, edit).map_err(refused)?;
        let splices = tidy(splices);
        let text = put(&self.text, &splices).ok_or_else(|| refused(Why::Elsewhere))?;
        let hand = self.again(&text).map_err(|said| refused(Why::Reader(said)))?;
        let (steps, mut also) = self.check(&hand, i, &copies, edit).map_err(|why| match why {
            Why::Elsewhere if behind && self.copies(i).len() > 1 => refused(Why::Phrase),
            why => refused(why),
        })?;
        let pitches = matches!(edit, Edit::Pitch { .. } | Edit::Note { .. } | Edit::Out { .. });
        if pitches && matches!(self.steps[i].by, By::Guitar | By::Violin) {
            also.push(Also::Strings);
        }
        Ok(Moved { hand, steps, edit, splices, also })
    }

    /// The characters of step `i`. (A repeat can end a chord before it
    /// begins; that is no token a hand could change.)
    fn written(&self, i: usize) -> &str {
        let place = self.steps[i].place;
        self.text.get(place.from..place.to).unwrap_or("()")
    }

    /// The same, cut into its parts, or why that can't be done.
    fn token(&self, i: usize) -> Result<Token<'_>, Why> {
        let Step { place, by, .. } = self.steps[i];
        let text = self.written(i);
        match text {
            _ if text.contains(['{', '}']) => Err(Why::Formula),
            _ if text.contains(['(', ')']) => Err(Why::RepeatInChord),
            _ if crate::grid::is_row(text) => Err(Why::GridRow),
            _ => Ok(Token::cut(text, place.from, by)),
        }
    }

    /// Which of the names in `token`, step `i`, its `note` is written as.
    fn name_of(&self, i: usize, token: &Token, note: usize) -> Result<usize, Why> {
        let What::Played { pitches, .. } = &self.steps[i].what else { return Ok(note) };
        let pitch = pitches.get(note).ok_or(Why::Nothing)?;
        if token.names().count() == 1 {
            return Ok(0);
        }
        let is_it = |name| text::key_at(name).is_some_and(|key| (key - pitch).abs() < 1e-3);
        token.names().position(is_it).ok_or(Why::Shape)
    }

    fn is_pause(&self, i: usize) -> bool {
        self.token(i).is_ok_and(|t| matches!(t.body(), "R" | "r" | "."))
    }

    /// The edit as far as there is room for it, and what it does to the text.
    fn splices(&self, i: usize, copies: &[usize], edit: Edit) -> Result<(Edit, Vec<Splice>), Why> {
        let step = &self.steps[i];
        let point = matches!(step.what, What::Point { .. });
        match edit {
            Edit::Note { .. } => self.new_note(i, edit),
            Edit::Level(_) => Err(Why::Nothing),
            _ if !self.is_grip(i) => Err(Why::Nothing),
            Edit::Out { note } => self.take_out(i, copies, note),
            Edit::Pitch { note, by } => {
                let token = self.token(i)?;
                match step.by {
                    By::Lane => return Err(Why::Nothing),
                    By::Drums | By::Slices => return Err(Why::NoPitch),
                    By::Keys | By::Guitar | By::Violin | By::Section => {}
                }
                if let What::Notes { pitches, .. } | What::Played { pitches, .. } = &step.what {
                    let to = pitches.get(note).ok_or(Why::Nothing)? + by as f64;
                    if pitches.iter().enumerate().any(|(k, p)| k != note && (p - to).abs() < 1e-6) {
                        return Err(Why::InChord);
                    }
                }
                let line = strip_comment(self.line_around(step.place.from));
                Ok((edit, vec![token.up(self.name_of(i, &token, note)?, by, line)?]))
            }
            Edit::Velocity(level) => {
                let token = self.token(i)?;
                if step.by == By::Lane {
                    return Err(Why::Nothing);
                }
                if !(0.0..=1.0).contains(&level) {
                    return Err(Why::Level);
                }
                let written = round(level as f64 / step.louder as f64, 1e3);
                Ok((edit, vec![token.with_level(written)]))
            }
            Edit::Value(value) => {
                let token = self.token(i)?;
                if !point || !value.is_finite() {
                    return Err(Why::Nothing);
                }
                Ok((edit, vec![token.with_body(value.to_string())]))
            }
            Edit::Later(by) | Edit::Longer(by) => {
                let token = self.token(i)?;
                let longer = matches!(edit, Edit::Longer(_));
                if !by.is_finite() || (longer && point) {
                    return Err(Why::Nothing);
                }
                let beats = (step.end - step.beat) / step.stretch;
                let after = self.beside(copies, Side::After);
                // A point with a way to it moves by the length of that way
                let own = longer || (point && token.has_beats());
                let before = if own { Beside::Free(f64::INFINITY) } else { self.beside(copies, Side::Before) };
                let ahead = if by > 0.0 { &after } else { &before };
                let room = ahead.room(step.stretch);
                let by = round(by.clamp(-room, room) / step.stretch, 1e6);
                if by == 0.0 {
                    return Err(match ahead {
                        Beside::Wall(why) => why.clone(),
                        _ => Why::Touches,
                    });
                }
                let mut out = Vec::new();
                if own {
                    if beats + by < 1e-6 {
                        return if longer { self.take_out(i, copies, None) } else { Err(Why::Touches) };
                    }
                    out.push(token.with_beats(beats + by));
                } else {
                    self.give(&before, Side::Before, step.place, by, &mut out)?;
                }
                self.give(&after, Side::After, step.place, -by, &mut out)?;
                let by = by * step.stretch;
                Ok((if longer { Edit::Longer(by) } else { Edit::Later(by) }, out))
            }
        }
    }

    /// What stands on one side of every copy.
    fn beside(&self, copies: &[usize], side: Side) -> Beside {
        let next = |c: usize| {
            let k = if side == Side::Before { c.checked_sub(1)? } else { c + 1 };
            (self.steps.get(k)?.part == self.steps[c].part).then_some(k)
        };
        let nexts: Vec<Option<usize>> = copies.iter().map(|&c| next(c)).collect();
        let is_seek = |k: usize| self.steps[k].what == What::Seek;
        // How far step `c` is from where the seek `k` goes, or comes from:
        // no limit if that lies behind it, for then they sound together
        let ahead = |c: usize, k: usize| {
            let (step, seek) = (&self.steps[c], &self.steps[k]);
            let (gap, most) = match side {
                Side::Before => (step.beat - seek.beat, step.beat),
                Side::After => (seek.end - step.end, f64::INFINITY),
            };
            if gap > -SAME { gap.max(0.0) } else { most }
        };
        if side == Side::After && nexts.iter().all(|k| k.map_or(true, is_seek)) {
            let rooms = copies.iter().zip(&nexts).filter_map(|(&c, k)| Some(ahead(c, (*k)?)));
            return Beside::Free(rooms.fold(f64::INFINITY, f64::min));
        }
        if nexts.contains(&None) && side == Side::Before {
            return Beside::Wall(Why::Start);
        }
        let all: Vec<usize> = nexts.into_iter().flatten().collect();
        let lane = self.steps[copies[0]].by == By::Lane;
        let way = |k: usize| {
            let point = side == Side::After && matches!(self.steps[k].what, What::Point { .. });
            point && self.token(k).is_ok_and(|t| t.has_beats())
        };
        // Something else stands beside another copy: the last note of a
        // repeat has the first one behind it, until the last round
        let (own, place) = (self.steps[copies[0]].place, self.steps[all[0]].place);
        if all.len() < copies.len() || all.iter().any(|&k| self.steps[k].place != place) {
            let places = || all.iter().map(|&k| self.steps[k].place);
            return Beside::Wall(match side {
                Side::Before if places().any(|p| p >= own) => Why::RoundBefore,
                Side::After if places().any(|p| p <= own) => Why::NextRound,
                _ => Why::Phrase,
            });
        }
        if self.steps[all[0]].what == What::BarLine {
            return Beside::Wall(Why::BarLine);
        }
        if !(is_seek(all[0]) || self.is_pause(all[0]) || (lane && way(all[0]))) {
            return Beside::Wall(Why::Touches);
        }
        // It may be changed if it stands beside these copies and nowhere else
        let alike = |(&k, &c): (&usize, &usize)| self.steps[k].stretch == self.steps[c].stretch;
        if !all.iter().zip(copies).all(alike) || self.copies(all[0]).len() != copies.len() {
            return Beside::Wall(Why::SharedRest);
        }
        if is_seek(all[0]) {
            let rooms = copies.iter().zip(&all).map(|(&c, &k)| ahead(c, k));
            return Beside::Seek { place, room: rooms.fold(f64::INFINITY, f64::min) };
        }
        let step = &self.steps[all[0]];
        Beside::Time { place, beats: (step.end - step.beat) / step.stretch, goes: self.is_pause(all[0]) }
    }

    /// Give what stands beside `note` so many beats more, or less.
    fn give(&self, beside: &Beside, side: Side, note: Place, by: f64, out: &mut Vec<Splice>) -> Result<(), Why> {
        match beside {
            Beside::Free(_) => {}
            Beside::Time { place, beats, goes } => {
                let text = &self.text[place.from..place.to];
                let left = beats + by;
                if left > 1e-6 {
                    out.push(Token::cut(text, place.from, By::Lane).with_beats(left));
                } else if *goes {
                    out.push(self.without(*place));
                } else {
                    return Err(Why::Touches);
                }
            }
            Beside::Seek { place, .. } => {
                let old = &self.text[place.from..place.to];
                let new = seek_by(old, by).ok_or(Why::Elsewhere)?;
                out.push(Splice { at: place.from, old: old.to_string(), new });
            }
            Beside::Wall(_) if by > 0.0 => {
                let (at, new) = match side {
                    Side::Before => (note.from, format!("R:{} ", number(by))),
                    Side::After => (note.to, format!(" R:{}", number(by))),
                };
                out.push(Splice { at, old: String::new(), new });
            }
            Beside::Wall(why) => return Err(why.clone()),
        }
        Ok(())
    }

    /// A rest that is used up goes, with the space before it (or after it,
    /// where it stands first).
    fn without(&self, rest: Place) -> Splice {
        let is_space = |b: &u8| matches!(b, b' ' | b'\t');
        let bytes = self.text.as_bytes();
        let spaces = bytes[..rest.from].iter().rev().take_while(|b| is_space(b)).count();
        let first = matches!(bytes[..rest.from - spaces].last(), None | Some(b'\n' | b'('));
        let range = if first {
            rest.from..rest.to + bytes[rest.to..].iter().take_while(|b| is_space(b)).count()
        } else {
            rest.from - spaces..rest.to
        };
        Splice { at: range.start, old: self.text[range].to_string(), new: String::new() }
    }

    /// The line that byte `at` stands on.
    fn line_around(&self, at: usize) -> &str {
        let from = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
        self.text[from..].lines().next().unwrap_or("")
    }
}

impl Beside {
    /// The beats a note can take from it, as they are heard.
    fn room(&self, stretch: f64) -> f64 {
        match self {
            Beside::Free(room) | Beside::Seek { room, .. } => *room,
            Beside::Time { beats, .. } => beats * stretch,
            Beside::Wall(_) => 0.0,
        }
    }
}

#[cfg(test)]
mod tests;
