// The last word on an edit: the new text is read again, and every note,
// point, formula and bar line in it is compared with what was there before.
// Only the edited note and its copies may be played differently.

use super::text::round;
use super::{Also, Edit, Hand, Why, SAME};
use crate::song::places::{By, Step, What};

impl Hand {
    /// Where the steps `edit` was for are in `new`, if it is all that has
    /// changed.
    pub(super) fn check(
        &self,
        new: &Hand,
        i: usize,
        copies: &[usize],
        edit: Edit,
    ) -> Result<(Vec<usize>, Vec<Also>), Why> {
        let (said, says) = (&self.song.warnings, &new.song.warnings);
        if let Some(warning) = says.iter().find(|w| !said.contains(w)).filter(|_| says.len() > said.len()) {
            return Err(Why::Reader(warning.clone()));
        }
        // A sung recording begins with the first note of its track
        let sung = self.song.vox_wav.is_some() || self.song.vox_pitch.is_some();
        if sung && self.first_sung() != new.first_sung() {
            return Err(Why::Recording);
        }
        let is_heard = |hand: &Hand, k: usize| hand.is_grip(k) || hand.steps[k].what == What::BarLine;
        let mut now = (0..new.steps.len()).filter(|&k| is_heard(new, k));
        let (mut steps, mut also) = (Vec::with_capacity(copies.len()), Vec::new());
        let meant = &self.steps[i];
        for (a, step) in self.steps.iter().enumerate() {
            let is_copy = copies.binary_search(&a).is_ok();
            if is_heard(self, a) && !(is_copy && edit == Edit::Out { note: None }) {
                let b = now.next().ok_or(Why::Elsewhere)?;
                let changed = is_copy && !matches!(edit, Edit::Note { .. });
                let (mut want, got) = (step.clone(), &new.steps[b]);
                if changed {
                    want.change(edit, meant);
                    steps.push(b);
                }
                // A formula without a length runs to wherever the song ends
                let open = want.by == By::Lane && self.written(a).ends_with('}');
                if open && (want.end - got.end).abs() > SAME {
                    also.push(Also::LongerFormula { line: self.line(a) });
                    want.end = got.end;
                }
                // (the point after a moved one has another way to go)
                let as_written = changed || want.by == By::Lane || self.written(a) == new.written(b);
                if !as_written || !want.is_like(got, changed) {
                    return Err(Why::Elsewhere);
                }
            }
            if let (true, Edit::Note { after, beats, key, level }) = (is_copy, edit) {
                let b = now.next().ok_or(Why::Elsewhere)?;
                if !step.with_note(meant, after, beats, key, level).is_like(&new.steps[b], true) {
                    return Err(Why::Elsewhere);
                }
                steps.push(b);
            }
        }
        if now.next().is_some() {
            return Err(Why::Elsewhere);
        }
        Ok((steps, also))
    }

    /// The beat of the first note on the voice's track.
    fn first_sung(&self) -> Option<i64> {
        let sung = self.steps.iter().filter(|s| s.channel == crate::vox::VOX_CHANNEL);
        let beats = sung.filter_map(|s| match &s.what {
            What::Notes { on, pitches, .. } if !pitches.is_empty() => Some((on / SAME).round() as i64),
            _ => None,
        });
        beats.min()
    }
}

/// How loud a copy that is played times `louder` is, if `meant` was to have
/// this `level`.
fn level_of(louder: f32, meant: &Step, level: f32) -> f32 {
    let written = round(level as f64 / meant.louder as f64, 1e3) as f32;
    (written * louder).clamp(0.0, 1.0)
}

impl Step {
    /// This step after `edit`, which was for its copy `meant`.
    fn change(&mut self, edit: Edit, meant: &Step) {
        let (scale, louder) = (self.stretch / meant.stretch, self.louder);
        match (edit, &mut self.what) {
            (Edit::Later(by), what) => {
                self.end += by * scale;
                if !matches!(what, What::Point { .. }) {
                    self.beat += by * scale;
                }
            }
            (Edit::Longer(by), _) => self.end += by * scale,
            (Edit::Pitch { note, by }, What::Notes { pitches, .. } | What::Played { pitches, .. }) => {
                pitches[note] += by as f64;
            }
            (Edit::Out { note: Some(note) }, What::Notes { pitches, .. } | What::Played { pitches, .. }) => {
                pitches.remove(note);
            }
            (Edit::Velocity(to), What::Notes { vel, .. }) => *vel = level_of(louder, meant, to),
            (Edit::Value(to), What::Point { value }) => *value = to,
            _ => {}
        }
    }

    /// The new note that begins in this step. Without a `level` it is as
    /// loud as the track has it.
    fn with_note(&self, meant: &Step, after: f64, beats: f64, key: i32, level: Option<f32>) -> Step {
        let scale = self.stretch / meant.stretch;
        let beat = self.beat + after * scale;
        let vel = level.map_or(f32::NAN, |l| level_of(self.louder, meant, l));
        let pitches = vec![(key + self.higher - meant.higher) as f64];
        let what = match self.by {
            By::Keys | By::Drums => What::Notes { on: beat, vel, pitches },
            By::Guitar | By::Violin | By::Section => What::Played { vel, pitches },
            By::Slices | By::Lane => What::Other,
        };
        Step { beat, end: beat + beats * scale, what, ..self.clone() }
    }

    /// Whether both play the same. `changed`: swing may lean on it
    /// differently now.
    fn is_like(&self, other: &Step, changed: bool) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < SAME;
        let same = (self.part, self.by, self.channel) == (other.part, other.by, other.channel)
            && near(self.end, other.end);
        same && match (&self.what, &other.what) {
            // (where the way to it begins is another point's place)
            (What::Point { value: a }, What::Point { value: b }) => a == b,
            (
                What::Notes { on: on_a, vel: vel_a, pitches: a },
                What::Notes { on: on_b, vel: vel_b, pitches: b },
            ) => {
                near(self.beat, other.beat)
                    && (changed || near(*on_a, *on_b))
                    && (vel_a.is_nan() || (vel_a - vel_b).abs() < 1e-5)
                    && a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| near(*a, *b))
            }
            // (a player has its own idea of how hard an accent is)
            (What::Played { vel: vel_a, pitches: a }, What::Played { vel: vel_b, pitches: b }) => {
                let mut a = a.clone();
                a.sort_by(f64::total_cmp);
                near(self.beat, other.beat)
                    && (changed || vel_a == vel_b)
                    && a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
            }
            (a, b) => a == b && near(self.beat, other.beat),
        }
    }
}
