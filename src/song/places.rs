// Where every note and every point of a song stands in its text.
//
// The song reader (song.rs) spells a line out before it plays it: comments
// go, `(C4 D4)x8` becomes sixteen notes, `riff+5` becomes the riff. A token
// carries its place in the text through all of that, so afterwards each note
// knows the characters it comes from, and notes from the same characters
// (the eight C4) know the same ones. A list of them is kept for whoever
// edits a song (hand.rs), and only then: to play one, nothing is written down.

use super::{seek_target, AutoToken, Fine};
use crate::compose::Played;

/// The bytes `from..to` of a song's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub from: usize,
    pub to: usize,
}

/// Who plays a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Keys,
    Drums,
    Slices,
    Guitar,
    Violin,
    /// Violins (or violas, cellos, basses) that play together.
    Section,
    Lane,
}

/// What the reader took a step for.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Notes that begin together (none: a rest). `on` is when they sound,
    /// with swing and `~`; pitches are MIDI notes, in fractions if need be.
    Notes { on: f64, vel: f32, pitches: Vec<f64> },
    /// A lane arrives at `value` where the step ends.
    Point { value: f32 },
    /// A lane stays where it is.
    Hold,
    Seek,
    BarLine,
    /// What a guitar or a violin begins to play with it: MIDI notes from low
    /// to high, however they are written.
    Played { vel: f32, pitches: Vec<f64> },
    /// A slice, a harmonic, a damp, a formula: only its player knows more.
    Other,
}

/// One token as it was played.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub place: Place,
    /// The line of the `track` or `automate` it plays on.
    pub part: usize,
    pub by: By,
    /// Where the part stood before and after it, in beats.
    pub beat: f64,
    pub end: f64,
    /// How a phrase plays it: times its length, times its velocity, and so
    /// many semitones up.
    pub stretch: f64,
    pub louder: f32,
    pub higher: i32,
    pub channel: u16,
    pub what: What,
}

/// The steps of a song, in the order of its lines.
#[derive(Default)]
pub(crate) struct Places {
    /// Off unless somebody asks: then nothing below does anything.
    pub on: bool,
    pub part: usize,
    pub steps: Vec<Step>,
}

impl Places {
    /// The step before this ended at `beat`.
    pub fn end(&mut self, beat: f64) {
        if let Some(last) = self.steps.last_mut().filter(|s| s.end.is_nan()) {
            last.end = beat;
        }
    }

    /// `token` is played next, from `beat` on.
    pub fn step(&mut self, token: &str, played: &Played, by: By, channel: u16, beat: f64) {
        if !self.on {
            return;
        }
        self.end(beat);
        let what = match token {
            "|" => What::BarLine,
            _ if seek_target(token).is_some() => What::Seek,
            _ => What::Other,
        };
        self.steps.push(Step {
            place: played.place,
            part: self.part,
            by,
            beat,
            end: f64::NAN,
            stretch: played.stretch,
            louder: played.vel,
            higher: played.semitones,
            channel,
            what,
        });
    }

    /// The step is these notes.
    pub(super) fn notes(&mut self, on: f64, vel: f32, keys: &[u8], fine: &[Fine]) {
        if let Some(step) = self.steps.last_mut() {
            let pitch = |(key, fine): (&u8, &Fine)| match fine {
                Fine::Key => *key as f64,
                Fine::Cents(c) => *key as f64 + c / 100.0,
                Fine::Hz(hz) => 69.0 + 12.0 * (hz / 440.0).log2(),
            };
            step.what = What::Notes { on, vel, pitches: keys.iter().zip(fine).map(pitch).collect() };
        }
    }

    /// The step is what its player has made of it.
    pub(super) fn played(&mut self, heard: Option<(f32, Vec<f64>)>) {
        if let (Some(step), Some((vel, pitches))) = (self.steps.last_mut(), heard) {
            step.what = What::Played { vel, pitches };
        }
    }

    /// The step is this piece of a lane.
    pub(super) fn lane(&mut self, token: &AutoToken) {
        if let Some(step) = self.steps.last_mut() {
            step.what = match token {
                AutoToken::Hold(_) => What::Hold,
                AutoToken::Set(value) | AutoToken::Ramp { to: value, .. } => What::Point { value: *value },
            };
        }
    }
}

/// A line on its way to its tokens, and where each of its bytes stands in
/// the song's text (nowhere, if nobody asks).
#[derive(Clone)]
pub(crate) struct Piece {
    pub text: String,
    at: Option<Vec<u32>>,
}

impl Piece {
    /// `line`, which is a slice of `text`.
    pub fn of(line: &str, text: &str, places: &Places) -> Self {
        let from = (line.as_ptr() as usize).wrapping_sub(text.as_ptr() as usize) as u32;
        let at = places.on.then(|| (from..).take(line.len()).collect());
        Self { text: line.to_string(), at }
    }

    /// An empty one, to put parts of this one into.
    pub fn like(&self) -> Self {
        Self { text: String::new(), at: self.at.as_ref().map(|_| Vec::new()) }
    }

    /// Goes on with the bytes `range` of `other`.
    pub fn push(&mut self, other: &Piece, range: std::ops::Range<usize>) {
        self.text.push_str(&other.text[range.clone()]);
        if let (Some(at), Some(from)) = (&mut self.at, &other.at) {
            at.extend_from_slice(&from[range]);
        }
    }

    /// Goes on with `new`, which stands in for the byte `i` of `other`.
    pub fn write(&mut self, new: &str, other: &Piece, i: usize) {
        self.text.push_str(new);
        if let (Some(at), Some(from)) = (&mut self.at, &other.at) {
            at.resize(at.len() + new.len(), from[i]);
        }
    }

    /// The place of the bytes `range`, from the first to the last of them.
    pub fn place(&self, range: std::ops::Range<usize>) -> Place {
        match &self.at {
            Some(at) if !range.is_empty() => {
                Place { from: at[range.start] as usize, to: at[range.end - 1] as usize + 1 }
            }
            _ => Place::default(),
        }
    }
}
