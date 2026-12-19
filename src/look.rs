// What each track of a song plays, note by note and bar by bar.
//
// A track is written as a row of lengths, and in which bar a note stands is their sum.
// Here that is worked out from the song reader's own steps (song/places.rs), so a
// phrase, a repeat, a `>m9` and a grid stand where they are played.
//
// `patina listen` prints it (listen/say.rs), with a column for each beat:
//
//   hum, 36 beats
//     bar 1     D5  -     C5  .
//     bars 2-4  E5  -,G5  -   .
//     bars 5-8  as 1-4
//     bar 9     D5  -     -   -
//   hum is 36 beats long, 4 more than the round has: from bar 9 on it isn't heard
//
// And those who write a song together are told what a change does to it (live/effect.rs).

use crate::bars::Bars;
use crate::drums::DrumVoice;
use crate::hand::Hand;
use crate::listen::note_name;
use crate::song::places::{By, Place, Step, What};
use crate::song::strip_comment;
use std::ops::RangeInclusive;

/// Beats closer than this are the same place.
pub(crate) const SAME: f64 = 1e-3;
/// Into how many equal parts a beat is cut: the fewest that fit.
const CUTS: [usize; 7] = [1, 2, 3, 4, 6, 8, 12];
/// A third is written 0.3333, and after a few of them that adds up, in beats.
const NEAR: f64 = 0.02;

/// Notes that begin together.
pub(crate) struct Note {
    pub place: Place,
    pub beat: f64,
    /// Where it ends. A drum ends where it begins.
    pub end: f64,
    /// `D5`, `C4+E4`, `BD`
    pub name: String,
    /// All that makes it sound as it does.
    pub sound: String,
}

pub(crate) struct Track {
    pub name: String,
    pub notes: Vec<Note>,
    /// The beat its last line ends on, rests included.
    pub end: f64,
}

/// Everything in the song that plays notes, in the order of its lines.
pub(crate) fn tracks(hand: &Hand) -> Vec<Track> {
    let lines: Vec<&str> = hand.text.lines().collect();
    let name = |part: usize| strip_comment(lines.get(part.wrapping_sub(1))?).split_whitespace().nth(1);
    let mut all: Vec<Track> = Vec::new();
    for (i, step) in hand.steps.iter().enumerate().filter(|(_, step)| step.by != By::Lane) {
        let Some(name) = name(step.part) else { continue };
        let k = all.iter().position(|track| track.name == name).unwrap_or_else(|| {
            all.push(Track { name: name.to_string(), notes: Vec::new(), end: 0.0 });
            all.len() - 1
        });
        let end = if step.end.is_finite() { step.end } else { step.beat };
        if step.what != What::Seek {
            all[k].end = all[k].end.max(end);
        }
        if hand.is_grip(i) {
            let sound = match &step.what {
                What::Other => written(hand, step).to_string(),
                what => format!("{what:?}"),
            };
            let end = if step.by == By::Drums { step.beat } else { end };
            all[k].notes.push(Note { place: step.place, beat: step.beat, end, name: called(hand, step), sound });
        }
    }
    all
}

fn written<'a>(hand: &'a Hand, step: &Step) -> &'a str {
    hand.text.get(step.place.from..step.place.to).unwrap_or("")
}

/// What a step plays. A strum, a bowed note or a slice is called what its line calls it.
fn called(hand: &Hand, step: &Step) -> String {
    let name = |pitch: &f64| match DrumVoice::for_note(pitch.round() as u8).filter(|_| step.by == By::Drums) {
        Some(drum) => short(drum).to_string(),
        None => note_name(*pitch as f32),
    };
    match &step.what {
        What::Notes { pitches, .. } => pitches.iter().map(name).collect::<Vec<_>>().join("+"),
        _ => {
            let token = written(hand, step);
            let head = token.split([':', '@', '=']).next().unwrap_or(token);
            head.split(['[', ']', '(', ')', ' ']).filter(|word| !word.is_empty()).collect::<Vec<_>>().join("+")
        }
    }
}

/// A drum as a song writes it.
fn short(drum: DrumVoice) -> &'static str {
    match drum {
        DrumVoice::Kick => "BD",
        DrumVoice::Snare => "SD",
        DrumVoice::Rim => "RS",
        DrumVoice::Clap => "CP",
        DrumVoice::ClosedHat => "CH",
        DrumVoice::OpenHat => "OH",
        DrumVoice::LowTom => "LT",
        DrumVoice::MidTom => "MT",
        DrumVoice::HighTom => "HT",
        DrumVoice::Crash => "CR",
        DrumVoice::Ride => "RD",
        DrumVoice::RideBell => "RB",
        DrumVoice::CrashChoke => "CX",
        DrumVoice::PedalHat => "PH",
    }
}

/// The bar this beat is in.
pub(crate) fn bar(bars: &Bars, beat: f64) -> u32 {
    bars.line_after(bars.line_before(beat)).0
}

/// The last bar of something that ends on this beat.
fn last_bar(bars: &Bars, end: f64) -> u32 {
    let last = bar(bars, end);
    if end - start(bars, last) > NEAR {
        last
    } else {
        last.max(2) - 1
    }
}

fn start(bars: &Bars, bar: u32) -> f64 {
    bars.beat(&format!("m{bar}")).unwrap_or(0.0)
}

/// `1 beat`, `4.5 beats`
pub(crate) fn beats(n: f64) -> String {
    let n = tidy(n);
    format!("{n} {}", if n == 1.0 { "beat" } else { "beats" })
}

fn tidy(beats: f64) -> f64 {
    (beats * 1000.0).round() / 1000.0
}

/// What sounds in which bar, if that is no more than `most` bars from bar `from` to `to`
/// (None: to the end). Only of the tracks that `wanted` lets through.
pub(crate) fn table(
    hand: &Hand,
    (from, to): (u32, Option<u32>),
    most: u32,
    wanted: impl Fn(&str) -> bool,
) -> Option<String> {
    let bars = &hand.song.clock.bars;
    let mut all = tracks(hand);
    all.retain(|track| !track.notes.is_empty() && wanted(&track.name));
    let last = |track: &Track| last_bar(bars, track.end).min(to.unwrap_or(u32::MAX));
    if all.is_empty() || all.iter().any(|track| last(track) >= from + most) {
        return None;
    }
    let mut out = String::new();
    for track in all.iter().filter(|track| last(track) >= from) {
        out.push_str(&format!("{}, {}\n", track.name, beats(track.end)));
        for (a, b, says) in track.rows(bars, from..=last(track)) {
            out.push_str(&format!("  {:<11}{says}\n", named(a, b)));
        }
    }
    all.iter().filter_map(|track| track.too_long(hand)).for_each(|long| out.push_str(&format!("{long}\n")));
    Some(out)
}

/// `bar 7`, `bars 7-8`
fn named(a: u32, b: u32) -> String {
    if a == b {
        format!("bar {a}")
    } else {
        format!("bars {a}-{b}")
    }
}

impl Track {
    /// What comes only after the song has gone round.
    pub fn unheard<'a>(&'a self, hand: &Hand) -> impl Iterator<Item = &'a Note> {
        let round = hand.song.clock.round.map_or(f64::INFINITY, |round| round.beats);
        self.notes.iter().filter(move |note| note.beat > round - SAME)
    }

    /// `hum is 36 beats long, 4 more than the round has: from bar 9 on it isn't heard`
    pub fn too_long(&self, hand: &Hand) -> Option<String> {
        let round = hand.song.clock.round?.beats;
        let first = self.unheard(hand).map(|note| note.beat).min_by(f64::total_cmp)?;
        let (long, more, bar) = (beats(self.end), tidy(self.end - round), bar(&hand.song.clock.bars, first));
        Some(format!("{} is {long} long, {more} more than the round has: from bar {bar} on it isn't heard", self.name))
    }

    /// The first bar, the last, and what they hold. Bars that are alike are said once.
    fn rows(&self, bars: &Bars, which: RangeInclusive<u32>) -> Vec<(u32, u32, String)> {
        let first = *which.start();
        let all: Vec<Vec<String>> = which.map(|bar| self.bar(bars, bar)).collect();
        let columns = all.iter().map(Vec::len).max().unwrap_or(0);
        let width =
            |c: usize| all.iter().filter_map(|bar| bar.get(c)).map(|cell| cell.chars().count()).max().unwrap_or(0);
        let widths: Vec<usize> = (0..columns).map(width).collect();
        let bar = |k: usize| first + k as u32;
        let mut rows = Vec::new();
        let mut k = 0;
        while k < all.len() {
            let same = all[k..].iter().take_while(|bar| **bar == all[k]).count();
            let alike = |j: usize| (j..k).zip(k..all.len()).take_while(|(j, k)| all[*j] == all[*k]).count();
            // (of two that are as long, the nearer one)
            let (j, long) = (0..k).map(|j| (j, alike(j))).max_by_key(|(j, long)| (*long, *j)).unwrap_or((0, 0));
            if long >= 2 && long > same {
                rows.push((bar(k), bar(k + long - 1), format!("as {}-{}", bar(j), bar(j + long - 1))));
                k += long;
                continue;
            }
            let says = match all[k].iter().all(|cell| cell == ".") {
                true => "silent".to_string(),
                false => {
                    let cells = all[k].iter().zip(&widths).map(|(cell, &w)| format!("{cell:<w$}"));
                    cells.collect::<Vec<_>>().join("  ").trim_end().to_string()
                }
            };
            rows.push((bar(k), bar(k + same - 1), says));
            k += same;
        }
        rows
    }

    /// What stands under each beat of a bar.
    fn bar(&self, bars: &Bars, bar: u32) -> Vec<String> {
        let (from, to) = (start(bars, bar), start(bars, bar + 1));
        let beats = (to - from - NEAR).ceil().max(1.0) as usize;
        (0..beats).map(|k| self.beat(from + k as f64, (from + k as f64 + 1.0).min(to))).collect()
    }

    fn beat(&self, from: f64, to: f64) -> String {
        let is_in = |beat: f64| beat > from - NEAR && beat < to - NEAR;
        let held = |beat: f64| self.notes.iter().any(|note| note.beat < beat - NEAR && note.end > beat + NEAR);
        let starts = self.notes.iter().map(|note| note.beat).filter(|beat| is_in(*beat));
        // (a note that ends into silence is as good to know)
        let ends = self.notes.iter().map(|note| note.end).filter(|beat| is_in(*beat) && !held(*beat));
        let points: Vec<f64> = starts.chain(ends).map(|beat| beat - from).collect();
        let fits = |cut: &&usize| {
            let cut = **cut as f64;
            points.iter().all(|point| ((point * cut).round() / cut - point).abs() < NEAR)
        };
        let names = |at: &dyn Fn(f64) -> bool| {
            let here = self.notes.iter().filter(|note| at(note.beat));
            here.map(|note| note.name.as_str()).collect::<Vec<_>>()
        };
        let Some(&cut) = CUTS.iter().find(fits) else {
            // Off every grid: in order, but not when
            return format!("~{}", names(&is_in).join(","));
        };
        let parts = (0..cut).map(|k| from + k as f64 / cut as f64).filter(|beat| *beat < to - NEAR);
        let says = parts.map(|part| match names(&|beat| (beat - part).abs() < NEAR).join("+") {
            none if none.is_empty() && held(part) => "-".to_string(),
            none if none.is_empty() => ".".to_string(),
            names => names,
        });
        says.collect::<Vec<_>>().join(",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hand(text: &str) -> Hand {
        Hand::read(text, None).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn look(text: &str) -> String {
        table(&hand(text), (1, None), 16, |_| true).unwrap()
    }

    #[test]
    fn a_bar_has_a_column_for_each_beat() {
        let song = "bpm 120\ntrack a\nC4:1 D4:0.5 E4:0.5 F4:2\nR:1 [C4 E4]:1.5 R:0.5 G4:0.25 A4:0.75\n";
        let is = "a, 8 beats\n  bar 1      C4  D4,E4  F4   -\n  bar 2      .   C4+E4  -,.  G4,A4,-,-\n";
        assert_eq!(look(song), is);
        // three in a beat, and what fits no grid
        assert!(look("track a\n(C4:0.3333)x3 R:3\n").contains("C4,C4,C4  .  .  ."));
        assert!(look("track a\nC4:0.29 D4:0.29 E4:0.42 R:3\n").contains("~C4,D4,E4"));
    }

    #[test]
    fn a_phrase_a_repeat_a_place_and_a_grid_stand_where_they_play() {
        let song =
            "bpm 120\nphrase p\nC4 D4\ntrack a\np p+2 >m4 (E4)x4\ntrack k kit=909\n(BD=x...x...x...x... CH=..x.)x4\n";
        assert_eq!(
            look(song),
            "a, 16 beats\n  bar 1      C4  D4  D4  E4\n  bars 2-3   silent\n  bar 4      E4  E4  E4  E4\n\
             k, 16 beats\n  bars 1-4   BD,CH  BD,CH  BD,CH  BD,CH\n"
        );
        assert!(look("track a\n((C4 D4)x2 (E4 F4)x2)x4\n").contains("  bars 3-4   as 1-2\n  bars 5-8   as 1-4\n"));
    }

    #[test]
    fn a_bar_of_another_meter_has_other_beats() {
        let odd = look("meter 7/8\ntrack a\nC4:1 D4 E4 F4:0.5 | G4:3.5\n");
        assert_eq!(odd, "a, 7 beats\n  bar 1      C4  D4  E4  F4\n  bar 2      G4  -   -   -\n");
    }

    #[test]
    fn only_what_is_asked_for_and_only_if_it_is_short() {
        let song = hand("track a\n(C4)x4 (D4)x4\ntrack b\n(E4)x80\n");
        assert_eq!(table(&song, (1, None), 16, |_| true), None);
        assert_eq!(
            table(&song, (2, Some(2)), 16, |name| name == "a").unwrap(),
            "a, 8 beats\n  bar 2      D4  D4  D4  D4\n"
        );
        assert_eq!(table(&song, (1, None), 16, |name| name == "c"), None);
    }

    #[test]
    fn what_comes_after_the_round_is_said() {
        let round = "bpm 120\nround 8 bars\ntrack hum\n(G3:4)x7 A3:4 D5:4\n";
        let long = |text: &str| tracks(&hand(text))[0].too_long(&hand(text));
        let says = "hum is 36 beats long, 4 more than the round has: from bar 9 on it isn't heard";
        assert_eq!(long(round).as_deref(), Some(says));
        assert!(look(round).ends_with(&format!("  bar 9      D5  -  -  -\n{says}\n")));
        assert_eq!(long(&round.replace(" D5:4", " R:4")), None, "a rest can't be missed");
        assert_eq!(long(&round.replace("round 8 bars\n", "")), None);
    }
}
