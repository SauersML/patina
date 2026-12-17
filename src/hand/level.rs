// A track's level: `gain=` on its line, or written there if it is missing.
//
//   track pad patch=aurora gain=0.6  # soft      gain=0.75, and no more

use super::text::{number, round, tidy, Splice};
use super::{put, Also, Edit, Hand, Moved, Refused, Why};
use crate::song::places::By;
use crate::song::{strip_comment, words, EventKind, Param, SongEvent};

fn is_level(e: &SongEvent, of: u16) -> bool {
    matches!(e.kind, EventKind::Param { param: Param::TrackGain, channel, .. } if channel == of)
}

impl Hand {
    /// How loud the track of line `part` is set (1 is as it is), or why a
    /// hand can't set it.
    pub fn level(&self, part: usize) -> Result<f32, Why> {
        let note = self.steps.iter().find(|s| s.part == part && s.by != By::Lane);
        let channel = note.ok_or(Why::Nothing)?.channel;
        let mut level = 1.0;
        for e in self.song.events.iter().filter(|e| is_level(e, channel)) {
            match e.kind {
                EventKind::Param { value, .. } if e.time <= 0.0 => level = value,
                _ => return Err(Why::LevelMoves),
            }
        }
        if crate::macros::of_channel(&self.song, channel).has(Param::TrackGain) {
            return Err(Why::LevelMoves);
        }
        Ok(level)
    }

    /// Sets the level of the track that step `i` plays on.
    pub(super) fn set_level(&self, i: usize, to: f32) -> Result<Moved, Refused> {
        let step = &self.steps[i];
        let refused = |why| Refused { line: step.part, why };
        if step.by == By::Lane || !to.is_finite() {
            return Err(refused(Why::Nothing));
        }
        self.level(step.part).map_err(refused)?;
        let (least, most) = Param::TrackGain.accepts();
        let to = round(to.clamp(least, most) as f64, 1e3);

        let line = self.text.lines().nth(step.part - 1).map_or("", |l| strip_comment(l).trim_end());
        let from = |part: &str| part.as_ptr() as usize - self.text.as_ptr() as usize;
        // (written twice, the last one counts)
        let written = words(line).skip(2).filter_map(|o| o.strip_prefix("gain=")).last();
        let splice = match written {
            Some(old) => Splice { at: from(old), old: old.to_string(), new: number(to) },
            None => Splice { at: from(line) + line.len(), old: String::new(), new: format!(" gain={}", number(to)) },
        };
        let splices = tidy(vec![splice]);
        let text = put(&self.text, &splices).ok_or_else(|| refused(Why::Elsewhere))?;
        let hand = Self::read(&text, self.folder.as_deref()).map_err(|said| refused(Why::Reader(said)))?;
        let edit = Edit::Level(to as f32);
        let (steps, mut also) = self.check(&hand, i, &[], edit).map_err(refused)?;
        // A lane that begins with the song has the last word, or the line of
        // another track on the same strip
        if hand.level(step.part).map_or(true, |level| (level as f64 - to).abs() > 1e-5) {
            return Err(refused(Why::LevelMoves));
        }
        // Whatever else is sent, is sent when it was
        let others = |hand: &Hand| -> Vec<_> {
            let events = hand.song.events.iter().filter(|e| !is_level(e, step.channel));
            events.map(|e| (e.time, std::mem::discriminant(&e.kind))).collect()
        };
        if others(self) != others(&hand) {
            return Err(refused(Why::Elsewhere));
        }
        if self.song.tracks.iter().filter(|(_, channel)| *channel == step.channel).count() > 1 {
            also.push(Also::SharedLevel);
        }
        Ok(Moved { hand, steps, edit, splices, also })
    }
}
