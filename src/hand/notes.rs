// A new note, and a note taken out.
//
//   C4:1 R:4 D4:1     E4 in the rest      C4:1 R:1 E4:0.5 R:2.5 D4:1
//   C4:1 >8 D4:1      before a `>`        C4:1 >2 E4:0.5 >8 D4:1
//   C4:1 D4:1         behind the last     C4:1 D4:1 R:2 E4:0.5
//   (C4:1 D4:1)x8     and behind a repeat (C4:1 D4:1)x8 E4:0.5
//
// A new note takes its time from the rest it begins in, and ends with it at
// the latest. One that is taken out gives its time to the rests beside it on
// its line, or leaves one behind.

use super::text::{named, number, round, seek_by, Splice, Token};
use super::{Beside, Edit, Hand, Side, Why, SAME};
use crate::song::places::{By, Place, What};
use crate::song::strip_comment;

/// Less than this is no time at all, as it is written.
const NONE: f64 = 1e-6;

impl Hand {
    /// The step in which a new note can begin at `beat` on the track of line
    /// `part`: a rest, the way to a `>`, or the last step, if it ends before.
    pub fn room_at(&self, part: usize, beat: f64) -> Option<usize> {
        let mut all = 0..self.steps.len();
        let around = |&k: &usize| {
            let step = &self.steps[k];
            step.part == part && step.beat < beat + SAME && beat + SAME < step.end && self.is_room(k)
        };
        all.clone().find(around).or_else(|| {
            let last = all.rfind(|&k| self.steps[k].part == part)?;
            (self.steps[last].end < beat + SAME).then_some(last)
        })
    }

    /// Whether step `i` is time in which nothing plays.
    pub fn is_room(&self, i: usize) -> bool {
        let step = &self.steps[i];
        step.by != By::Lane && ((step.what == What::Seek && step.end > step.beat) || self.is_pause(i))
    }

    /// Whether the new note `edit` comes after everything on its track, of
    /// which `i` is the last step.
    pub(super) fn is_behind(&self, i: usize, edit: Edit) -> bool {
        let Edit::Note { after, .. } = edit else { return false };
        let step = &self.steps[i];
        let is_last = self.steps.get(i + 1).map_or(true, |next| next.part != step.part);
        is_last && after > step.end - step.beat - SAME
    }

    /// The new note `edit` in step `i` and its copies, as long as there is
    /// room for it.
    pub(super) fn new_note(&self, i: usize, edit: Edit) -> Result<(Edit, Vec<Splice>), Why> {
        let Edit::Note { after, beats, key, level } = edit else { return Err(Why::Nothing) };
        let step = &self.steps[i];
        let Place { from, to } = step.place;
        let all = step.end - step.beat;
        let behind = self.is_behind(i, edit);
        if step.by == By::Lane || !(behind || self.is_room(i)) {
            return Err(Why::NoRest);
        }
        if !level.map_or(true, |l| (0.0..=1.0).contains(&l)) {
            return Err(Why::Level);
        }
        // In beats as they are written: before the note, for it, and left
        let lead = round((if behind { after - all } else { after }) / step.stretch, 1e6);
        let room = if behind { f64::INFINITY } else { all / step.stretch - lead };
        if !(lead >= 0.0 && room > NONE && beats.is_finite()) {
            return Err(Why::NoRest);
        }
        let beats = round(beats / step.stretch, 1e6).min(room);
        if beats < NONE {
            return Err(Why::TooShort);
        }
        let left = room - beats;

        let line = strip_comment(self.line_around(from)).trim_end();
        let name = named(step.by, key - step.higher, self.name_near(i), line)?;
        let mut note = format!("{name}:{}", number(beats));
        if let Some(level) = level {
            note += &format!("@{}", number(round(level as f64 / step.louder as f64, 1e3)));
        }
        let insert = |at: usize, new: String| Splice { at, old: String::new(), new };
        let written = &self.text[from..to];
        let splices = if behind {
            let way = match step.by {
                _ if lead < NONE => String::new(),
                // (a rest lifts the bow, and the last note would end with it)
                By::Violin | By::Section => format!(" >{}", number(step.beat + after)),
                _ => format!(" R:{}", number(lead)),
            };
            // (at the end of the line: the last step may be in a repeat)
            let end = line.as_ptr() as usize - self.text.as_ptr() as usize + line.len();
            vec![insert(end, format!("{way} {note}"))]
        } else if step.what == What::Seek {
            let way = match seek_by(written, after - all) {
                _ if lead < NONE => String::new(),
                Some(seek) => seek + " ",
                None => return Err(Why::Elsewhere),
            };
            vec![insert(from, format!("{way}{note} "))]
        } else {
            let rest = Token::cut(written, from, step.by);
            match (lead > NONE, left > NONE) {
                (true, true) => {
                    vec![rest.with_beats(lead), insert(to, format!(" {note} R:{}", number(left)))]
                }
                (true, false) => vec![rest.with_beats(lead), insert(to, format!(" {note}"))],
                (false, true) => vec![insert(from, format!("{note} ")), rest.with_beats(left)],
                (false, false) => vec![Splice { at: from, old: written.to_string(), new: note }],
            }
        };
        Ok((Edit::Note { after, beats: beats * step.stretch, key, level }, splices))
    }

    /// How the note nearest to step `i` on its track is written, for a new
    /// one to look like it.
    fn name_near(&self, i: usize) -> &str {
        let here = |k: &usize| self.steps[*k].part == self.steps[i].part;
        let name = |k: usize| {
            let body = self.token(k).ok().filter(|_| self.is_grip(k))?.body();
            body.split(|c: char| matches!(c, '[' | ']' | '>') || c.is_whitespace()).find(|n| !n.is_empty())
        };
        let before = (0..i).rev().take_while(here).find_map(|k| Some((i - k, name(k)?)));
        let after = (i..self.steps.len()).take_while(here).find_map(|k| Some((k - i, name(k)?)));
        before.into_iter().chain(after).min_by_key(|(far, _)| *far).map_or("C", |(_, name)| name)
    }

    /// Takes step `i` out with its copies, or only one `note` of its chord.
    pub(super) fn take_out(
        &self,
        i: usize,
        copies: &[usize],
        note: Option<usize>,
    ) -> Result<(Edit, Vec<Splice>), Why> {
        let step = &self.steps[i];
        let token = self.token(i)?;
        let many = matches!(&step.what, What::Notes { pitches, .. } | What::Played { pitches, .. } if pitches.len() > 1);
        match note {
            Some(note) if token.names().count() > 1 => {
                return Ok((Edit::Out { note: Some(note) }, vec![token.without_name(self.name_of(i, &token, note)?)?]));
            }
            // (`Am` is one name for all its notes)
            Some(_) if many => return Err(Why::Shape),
            Some(1..) => return Err(Why::Nothing),
            _ => {}
        }
        let own = step.place;
        // (what stands on another line, or behind a bracket or a bar line,
        // is left as it is)
        let touch = |a: Place, b: Place| {
            let between = self.text.get(a.to..b.from);
            between.is_some_and(|t| t.bytes().all(|b| matches!(b, b' ' | b'\t')))
        };
        let after = match self.beside(copies, Side::After) {
            Beside::Time { place, beats, goes } if touch(own, place) => Some((place, beats, goes)),
            _ => None,
        };
        let before = match self.beside(copies, Side::Before) {
            // (the next point of a lane keeps its way, and the rest stays)
            _ if matches!(after, Some((.., false))) => None,
            Beside::Time { place, beats, .. } if touch(place, own) => Some((place, beats)),
            _ => None,
        };
        let seek = self.steps.get(i + 1).filter(|next| {
            // (a bow would not be lifted any more)
            let bowed = matches!(step.by, By::Violin | By::Section);
            next.what == What::Seek && next.part == step.part && !bowed && touch(own, next.place)
        });

        let beats = (step.end - step.beat) / step.stretch;
        let sum = beats + before.map_or(0.0, |b| b.1) + after.map_or(0.0, |a| a.1);
        let rest = |at: Place| Token::cut(&self.text[at.from..at.to], at.from, By::Lane).with_beats(sum);
        let cut = |from: usize, to: usize| Splice {
            at: from,
            old: self.text[from..to].to_string(),
            new: String::new(),
        };
        let splices = match (before, after) {
            _ if seek.is_some() => {
                let to = seek.map_or(own.to, |s| s.place.from);
                vec![cut(before.map_or(own.from, |b| b.0.from), to)]
            }
            (Some((first, _)), _) => {
                vec![rest(first), cut(first.to, after.map_or(own.to, |a| a.0.to))]
            }
            (None, Some((next, ..))) => vec![cut(own.from, next.from), rest(next)],
            (None, None) if beats < NONE => vec![self.without(own)],
            (None, None) => token.as_rest(),
        };
        Ok((Edit::Out { note: None }, splices))
    }
}
