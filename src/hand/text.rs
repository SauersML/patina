// The characters the hand changes: the parts of one token, how a note's name
// and a number are written, and the splices that put them into the song.

use super::Why;
use crate::drums::DrumVoice;
use crate::song::note_from_text;
use crate::song::places::By;
use std::ops::Range;

/// `old`, at byte `at` of a text, becomes `new`.
#[derive(Clone, Debug, PartialEq)]
pub struct Splice {
    pub at: usize,
    pub old: String,
    pub new: String,
}

/// `text` with the splices made, or None if it says something else there by
/// now. They are in order and all count from the text as it was.
pub fn put(text: &str, splices: &[Splice]) -> Option<String> {
    let mut out = String::with_capacity(text.len() + 16);
    let mut done = 0;
    for s in splices {
        out.push_str(text.get(done..s.at)?);
        done = s.at + s.old.len();
        if text.get(s.at..done)? != s.old {
            return None;
        }
        out.push_str(&s.new);
    }
    out.push_str(text.get(done..)?);
    Some(out)
}

/// The splices that take these back.
pub fn back(splices: &[Splice]) -> Vec<Splice> {
    let mut longer = 0isize;
    let turned = |s: &Splice| {
        let at = s.at.wrapping_add_signed(longer);
        longer += s.new.len() as isize - s.old.len() as isize;
        Splice { at, old: s.new.clone(), new: s.old.clone() }
    };
    splices.iter().map(turned).collect()
}

/// In order, without those that change nothing, and two that touch as one:
/// what somebody else writes between two splices is never in doubt.
pub(super) fn tidy(mut splices: Vec<Splice>) -> Vec<Splice> {
    splices.retain(|s| s.old != s.new);
    splices.sort_by_key(|s| s.at);
    let mut out: Vec<Splice> = Vec::with_capacity(splices.len());
    for s in splices {
        match out.last_mut() {
            Some(last) if last.at + last.old.len() == s.at => {
                last.old += &s.old;
                last.new += &s.new;
            }
            _ => out.push(s),
        }
    }
    out
}

/// A token cut where a hand can take hold of it: `[C4 E4]` `:2` `@0.5`.
#[derive(Debug, PartialEq)]
pub(super) struct Token<'a> {
    text: &'a str,
    /// Where it starts in the song.
    at: usize,
    by: By,
    /// Up to here it says what is played.
    body: usize,
    /// The digits after `:` and after `@`.
    beats: Option<Range<usize>>,
    level: Option<Range<usize>>,
}

impl<'a> Token<'a> {
    pub fn cut(text: &'a str, at: usize, by: By) -> Self {
        let body = match text.find(']') {
            Some(i) if text.starts_with('[') => i + 1,
            _ => text.find([':', '@', '~', '>', '=', '\'', '!']).unwrap_or(text.len()),
        };
        // (a lyric and a guitar's pattern have marks of their own; a
        // guitar's velocity may stand behind its pattern)
        let before = text[body..].find('=').map_or(text.len(), |i| body + i);
        let digits = |mark: char, end: usize| {
            let from = body + text[body..end].find(mark)? + 1;
            let n = number_at(&text[from..end]);
            (n > 0).then_some(from..from + n)
        };
        let beats = digits(':', before);
        let level = digits('@', if by == By::Guitar { text.len() } else { before });
        Self { text, at, by, body, beats, level }
    }

    pub fn body(&self) -> &'a str {
        &self.text[..self.body]
    }

    pub fn has_beats(&self) -> bool {
        self.beats.is_some()
    }

    fn splice(&self, range: Range<usize>, new: String) -> Splice {
        Splice { at: self.at + range.start, old: self.text[range].to_string(), new }
    }

    /// The place for something new: before the first of `marks`.
    fn before(&self, marks: &[char]) -> Range<usize> {
        let at = self.text[self.body..].find(marks).map_or(self.text.len(), |i| self.body + i);
        at..at
    }

    pub fn with_body(&self, new: String) -> Splice {
        self.splice(0..self.body, new)
    }

    pub fn with_beats(&self, beats: f64) -> Splice {
        match &self.beats {
            Some(digits) => self.splice(digits.clone(), number(beats)),
            None => self.splice(self.before(&['@', '~', '=', '\'', '!']), format!(":{}", number(beats))),
        }
    }

    pub fn with_level(&self, level: f64) -> Splice {
        let marks: &[char] = if self.by == By::Guitar { &['~', '!'] } else { &['~', '='] };
        match &self.level {
            Some(digits) => self.splice(digits.clone(), number(level)),
            None => self.splice(self.before(marks), format!("@{}", number(level))),
        }
    }

    /// A rest as long as this.
    pub fn as_rest(&self) -> Vec<Splice> {
        let end = self.text.len();
        let (colon, rest) = self.beats.as_ref().map_or((end, end), |digits| (digits.start - 1, digits.end));
        vec![self.splice(0..colon, "R".into()), self.splice(rest..end, String::new())]
    }

    /// `C4` and `E4>D4` in `[C4 E4>D4]:2`.
    pub fn names(&self) -> impl Iterator<Item = &'a str> {
        self.body().trim_matches(|c: char| c == '[' || c == ']').split_whitespace()
    }

    /// The chord without its note `k`.
    pub fn without_name(&self, k: usize) -> Result<Splice, Why> {
        let from = |name: &str| name.as_ptr() as usize - self.text.as_ptr() as usize;
        let names: Vec<Range<usize>> = self.names().map(|n| from(n)..from(n) + n.len()).collect();
        let name = names.get(k).ok_or(Why::Nothing)?;
        let range = match k {
            0 => name.start..names.get(1).ok_or(Why::Nothing)?.start,
            _ => names[k - 1].end..name.end,
        };
        Ok(self.splice(range, String::new()))
    }

    /// Its note `k`, `by` semitones up, spelled the way it was (a note
    /// without a sharp or a flat: the way the rest of `line` is).
    pub fn up(&self, k: usize, by: i32, line: &str) -> Result<Splice, Why> {
        let body = self.body();
        let whole = self.names().nth(k).ok_or(Why::Nothing)?;
        let from = whole.as_ptr() as usize - body.as_ptr() as usize;
        let name = whole.split('>').next().unwrap_or(whole);
        if name.to_ascii_lowercase().ends_with("hz") {
            return Err(Why::Frequency);
        }
        let player = matches!(self.by, By::Guitar | By::Violin | By::Section);
        let is_digit = |c: char| c.is_ascii_digit();
        if player && name.starts_with(is_digit) {
            // `3/5`: a string, and how far up on it
            let fret = name.find('/').ok_or(Why::Shape)? + 1;
            let end = fret + number_at(&name[fret..]);
            let to = name[fret..end].parse::<f64>().map_err(|_| Why::Shape)? + by as f64;
            if to < 0.0 {
                return Err(Why::OffKeyboard);
            }
            return Ok(self.splice(from + fret..from + end, number(to)));
        }
        let end = if player {
            pitch_at(name).ok_or(Why::Shape)?
        } else {
            // (`A4+13.7c` keeps its cents)
            let cents = name.strip_suffix('c').and_then(|n| n.rfind(['+', '-'])).filter(|i| *i > 0);
            cents.unwrap_or(name.len())
        };
        let name = &name[..end];
        let old = note_from_text(name).map_err(Why::Reader)?.round() as i32;
        if self.by == By::Guitar && old >= CHORDS_FROM {
            return Err(Why::Shape);
        }
        let new = named(self.by, old + by, name, line)?;
        if self.names().enumerate().any(|(i, other)| i != k && other == new) {
            return Err(Why::InChord);
        }
        Ok(self.splice(from..from + end, new))
    }
}

const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const FLATS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

/// From this key on a guitar reads a chord: E6, A7.
const CHORDS_FROM: i32 = 84;

const DRUMS: [&str; 14] = ["BD", "SD", "RS", "CP", "CH", "OH", "PH", "LT", "MT", "HT", "CR", "RD", "RB", "CX"];

/// What a note at `key` is called beside a note called `like`, in `line`: a
/// drum has a name of its own, a slice its number.
pub(super) fn named(by: By, key: i32, like: &str, line: &str) -> Result<String, Why> {
    if !(0..=127).contains(&key) || (by == By::Guitar && key >= CHORDS_FROM) {
        return Err(Why::OffKeyboard);
    }
    let hits = |name: &&&str| DrumVoice::from_name(name).is_some_and(|voice| voice.gm_note() as i32 == key);
    let drum = DRUMS.iter().find(hits).filter(|_| by == By::Drums);
    let is_number = by == By::Slices || like.chars().all(|c| c.is_ascii_digit());
    Ok(match drum {
        _ if is_number => key.to_string(),
        Some(name) => name.to_string(),
        None => spelled(key, like, line),
    })
}

/// The name of `key` as the writer of `name`, in `line`, would put it.
fn spelled(key: i32, name: &str, line: &str) -> String {
    let (sharp, flat) = accidentals(name);
    let (sharps, flats) = accidentals(line);
    let names = if flat || (!sharp && flats && !sharps) { FLATS } else { SHARPS };
    let (letter, rest) = names[key as usize % 12].split_at(1);
    let small = name.starts_with(|c: char| c.is_ascii_lowercase());
    let letter = if small { letter.to_ascii_lowercase() } else { letter.to_string() };
    format!("{letter}{rest}{}", key / 12 - 1)
}

/// Whether a sharp and whether a flat note is written in `text`.
fn accidentals(text: &str) -> (bool, bool) {
    let has = |mark: u8| {
        text.as_bytes().windows(3).any(|w| {
            let octave = w[2].is_ascii_digit() || w[2] == b'-' || w[2] == mark;
            w[0].is_ascii_alphabetic() && w[1] == mark && octave
        })
    };
    (has(b'#'), has(b'b'))
}

/// The MIDI note a player reads in a chord: `E4` in `E4>D4`.
pub(super) fn key_at(name: &str) -> Option<f64> {
    note_from_text(&name[..pitch_at(name)?]).ok()
}

/// The length of the pitch `text` starts with: `E4` in `E4h7`.
fn pitch_at(text: &str) -> Option<usize> {
    let letter = text.starts_with(|c: char| matches!(c.to_ascii_uppercase(), 'A'..='G'));
    let marks = text.bytes().skip(1).take_while(|b| matches!(b, b'#' | b'b')).count();
    let octave = text.bytes().skip(1 + marks).take_while(u8::is_ascii_digit).count();
    (letter && octave == 1).then_some(marks + 2)
}

/// The length of the number `text` starts with.
fn number_at(text: &str) -> usize {
    text.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count()
}

/// `>16`, `>m17+2`, `>CH1`: the same place, `by` beats on.
pub(super) fn seek_by(seek: &str, by: f64) -> Option<String> {
    let target = seek.strip_prefix('>')?;
    if let Ok(beat) = target.parse::<f64>() {
        return (beat + by > -1e-6).then(|| format!(">{}", number(beat + by)));
    }
    let added = |i: usize| Some((&target[..i], target[i..].parse::<f64>().ok()?));
    let (name, beats) = target.rfind(['+', '-']).and_then(added).unwrap_or((target, 0.0));
    let beats = beats + by;
    Some(match number(beats).as_str() {
        "0" => format!(">{name}"),
        less if beats < 0.0 => format!(">{name}{less}"),
        more => format!(">{name}+{more}"),
    })
}

pub(super) fn round(x: f64, steps: f64) -> f64 {
    (x * steps).round() / steps
}

/// As few digits as say it.
pub(super) fn number(x: f64) -> String {
    let text = format!("{:.9}", x);
    match text.trim_end_matches('0').trim_end_matches('.') {
        "-0" => "0".into(),
        text => text.into(),
    }
}
