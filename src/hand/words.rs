// What the hand says: why something stays as it is, and what else an edit
// brings with it.

use std::fmt;

/// Why something stays as it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Nothing,
    Formula,
    GridRow,
    RepeatInChord,
    NoPitch,
    Shape,
    Frequency,
    OffKeyboard,
    InChord,
    Level,
    TooShort,
    Start,
    Touches,
    /// A new note finds no time here.
    NoRest,
    BarLine,
    SharedRest,
    /// In a repeat, another round is what comes next (or came before).
    NextRound,
    RoundBefore,
    /// A phrase stands in places that go on differently.
    Phrase,
    Recording,
    /// The track's gain is not only set on its line.
    LevelMoves,
    Elsewhere,
    /// The song reader's own words.
    Reader(String),
}

/// An edit that was not made, and the line it was for.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub line: usize,
    pub why: Why,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let why = match &self.why {
            Why::Nothing => "there is nothing here that this could change",
            Why::Formula => "a formula writes this, so there is no single point to change",
            Why::GridRow => "this hit is one character of a drum row, and those can't be changed yet",
            Why::RepeatInChord => "this chord has a repeat inside, so its notes have no place of their own",
            Why::NoPitch => "a drum hit or a slice has no pitch to move",
            Why::Shape => "a chord's name, a shape or a harmonic has no single note to move",
            Why::Frequency => "this note is written in hertz",
            Why::OffKeyboard => "that is off the keyboard, or off the string",
            Why::InChord => "the chord has that note already",
            Why::Level => "a velocity lies between 0 and 1",
            Why::TooShort => "a note needs some length",
            Why::Start => "it stands at the very start",
            Why::Touches => "its neighbour is right beside it, with no rest between them",
            Why::NoRest => "there is no rest here that a new note could take its time from",
            Why::BarLine => "a bar line stands between it and the rest",
            Why::SharedRest => "the rest beside it is not only its own: a repeat or a phrase plays it elsewhere too",
            Why::NextRound => "taken by the next round; write this round out by itself to make it longer",
            Why::RoundBefore => "taken by the round before; write this round out by itself to move it earlier",
            Why::Phrase => "this phrase goes on differently each time; write it out here to change it here alone",
            Why::Recording => "the sung recording starts with this note and would move with it",
            Why::LevelMoves => "a lane, a macro or another track on the same strip sets this track's gain",
            Why::Elsewhere => "something else in the song would change with it",
            Why::Reader(said) => return write!(f, "line {}: then the song would say: {said}", self.line),
        };
        write!(f, "line {}: {why}", self.line)
    }
}

/// What an edit that was made brings with it, besides the note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Also {
    /// A guitar or a violin finds its strings by the pitches.
    Strings,
    /// The formula on this line runs to the end of the song.
    LongerFormula { line: usize },
    /// Another track plays through the same strip.
    SharedLevel,
}

impl fmt::Display for Also {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Also::Strings => write!(f, "the player looks for the strings anew, so notes after it may be fingered differently"),
            Also::SharedLevel => write!(f, "another track plays through the same strip, and its level changes too"),
            Also::LongerFormula { line } => {
                write!(f, "line {line}: this formula runs to the end of the song, and the end has moved")
            }
        }
    }
}
