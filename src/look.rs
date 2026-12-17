// `patina look x.song`: what sounds in which bar, and how loud beside what.
//
//   hum (line 12): 36 beats, 9 bars
//      1    D5  -     C5  .
//      2-4  E5  -,G5  -   .
//      5-8  as 1-4
//      9    D5  -     -   -
//   hum is 4 beats longer than the round. Nobody hears its bar 9: D5
//
// A track is written as a row of lengths, and in which bar a note stands is their
// sum. Here it is worked out: a bar has a column for each beat, with what begins on
// it. The steps are the song reader's own (song/places.rs), so a phrase, a repeat, a
// `>m9` and a grid stand where they are played.
//
// The same is said to those who write a song together (live/join.rs): where the
// notes of a changed line sound, and what else has moved with them.

use crate::bars::Bars;
use crate::drums::DrumVoice;
use crate::hand::Hand;
use crate::song::places::{By, Place, Step, What};
use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::path::Path;

const USAGE: &str = "\
patina look <song> [TRACK ...] [--bars <A-B>] [--fast]
    what sounds in which bar, track by track, and how loud each is beside the others

    --bars 7-8   only these bars, to see what sounds together there
    --fast       without the loudness, which has to play the song first

A bar has a column for each beat: what stands there begins on it, - is held, . is a
rest, and commas cut the beat into equal parts.";

/// So close is on it, beats.
const NEAR: f64 = 0.02;
/// Into how many equal parts a beat is cut: the fewest that fit.
const CUTS: [usize; 7] = [1, 2, 3, 4, 6, 8, 12];
/// So many rows of a changed line are shown, and so many notes named.
const ROWS: usize = 4;
const NAMED: usize = 6;

struct Note {
    on: f64,
    /// Where it ends, in beats. A drum ends where it begins.
    off: f64,
    name: String,
    place: Place,
}

/// What one `track` line plays.
pub struct Part {
    pub name: String,
    /// The line of the text it begins on, from 1.
    pub line: usize,
    notes: Vec<Note>,
    /// How far its lines go, rests too.
    beats: f64,
}

/// A row of the table: the first bar and the last, and what they hold.
type Row = (u32, u32, String);

pub fn cli(args: &[String]) -> Result<(), String> {
    let (mut path, mut tracks, mut bars, mut fast) = (None, Vec::new(), None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--fast" => fast = true,
            "--bars" => bars = Some(args.next().and_then(|s| span(s)).ok_or("--bars needs bars, e.g. --bars 7-8")?),
            _ if arg.starts_with('-') => return Err(format!("look has no {arg}\n\n{USAGE}")),
            _ if path.is_none() => path = Some(Path::new(arg)),
            _ => tracks.push(arg.as_str()),
        }
    }
    let path = path.ok_or(USAGE)?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let hand = Hand::read(&text, path.parent())?;
    print!("{}", table(&hand, &tracks, bars)?);
    if !fast && bars.is_none() && tracks.is_empty() {
        let song = crate::song::load_song(&path.to_string_lossy())?;
        println!("\nHow loud, each beside the loudest there:");
        crate::listen::beside(&song).iter().for_each(|line| println!("  {line}"));
    }
    Ok(())
}

/// `7-8`, `7`, or `m7-m8`.
fn span(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once('-').unwrap_or((s, s));
    let bar = |s: &str| s.trim_start_matches('m').parse::<u32>().ok().filter(|bar| *bar > 0);
    Some((bar(a)?, bar(b)?)).filter(|(a, b)| a <= b)
}

/// The whole song, or some of it, bar by bar.
pub fn table(hand: &Hand, tracks: &[&str], only: Option<(u32, u32)>) -> Result<String, String> {
    let parts = parts(hand);
    if let Some(none) = tracks.iter().find(|name| !parts.iter().any(|p| p.name == **name)) {
        let there: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
        return Err(format!("there is no track {none}. There are: {}", there.join(", ")));
    }
    let bars = &hand.song.clock.bars;
    let mut out = String::new();
    if let Some(round) = hand.song.clock.round {
        out.push_str(&format!("The song goes round every {}.\n\n", length(round.beats, bars)));
    }
    for part in parts.iter().filter(|p| tracks.is_empty() || tracks.contains(&p.name.as_str())) {
        out.push_str(&format!("{} (line {}): {}\n", part.name, part.line, length(part.beats, bars)));
        let last = part.last_bar(bars);
        let (from, to) = only.map_or((1, last), |(a, b)| (a, b));
        for (a, b, says) in part.rows(bars, from..=to) {
            out.push_str(&format!("   {:<7}{says}\n", named(a, b)));
        }
    }
    let wrong = lengths(hand);
    if !wrong.is_empty() {
        out.push_str(&format!("\n{}\n", wrong.join("\n")));
    }
    Ok(out)
}

fn named(a: u32, b: u32) -> String {
    if a == b { a.to_string() } else { format!("{a}-{b}") }
}

/// `36 beats, 9 bars`
fn length(beats: f64, bars: &Bars) -> String {
    let (bar, from) = bar_at(beats, bars);
    let over = beats - from;
    let whole = match bar - 1 {
        1 => "1 bar".to_string(),
        n => format!("{n} bars"),
    };
    match over > NEAR {
        true => format!("{}, {whole} and {}", many(beats), many(over)),
        false => format!("{}, {whole}", many(beats)),
    }
}

fn many(beats: f64) -> String {
    let beats = (beats * 100.0).round() / 100.0;
    if beats == 1.0 { "1 beat".to_string() } else { format!("{beats} beats") }
}

/// The bar this beat is in, and the beat that bar starts on.
fn bar_at(beat: f64, bars: &Bars) -> (u32, f64) {
    bars.line_after(bars.line_before(beat))
}

fn start(bar: u32, bars: &Bars) -> f64 {
    bars.beat(&format!("m{bar}")).unwrap_or(0.0)
}

/// `bar 7`, or `bar 7, beat 3`
fn whereabouts(beat: f64, bars: &Bars) -> String {
    let (bar, from) = bar_at(beat, bars);
    match beat - from {
        into if into > NEAR => format!("bar {bar}, beat {}", ((into + 1.0) * 100.0).round() / 100.0),
        _ => format!("bar {bar}"),
    }
}

/// Everything in the song that plays notes, in the order of its lines.
pub fn parts(hand: &Hand) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for step in hand.steps.iter().filter(|step| step.by != By::Lane) {
        if parts.last().map_or(true, |part| part.line != step.part) {
            let line = hand.text.lines().nth(step.part.max(1) - 1).unwrap_or("");
            let name = line.split_whitespace().nth(1).unwrap_or("").to_string();
            parts.push(Part { name, line: step.part, notes: Vec::new(), beats: 0.0 });
        }
        let Some(part) = parts.last_mut() else { continue };
        if step.end.is_finite() && !matches!(step.what, What::Seek) {
            part.beats = part.beats.max(step.end);
        }
        let off = if step.by == By::Drums { step.beat } else { step.end.max(step.beat) };
        let names = names(hand, step);
        part.notes.extend(names.into_iter().map(|name| Note { on: step.beat, off, name, place: step.place }));
    }
    parts
}

/// What a step plays. A strummed chord, a bowed note or a slice is called what its
/// line calls it.
fn names(hand: &Hand, step: &Step) -> Vec<String> {
    let key = |pitch: &f64| crate::listen::note_name(*pitch as f32);
    match &step.what {
        What::Notes { pitches, .. } if step.by == By::Drums => {
            pitches.iter().map(|p| DrumVoice::for_note(p.round() as u8).map_or_else(|| key(p), |d| short(d).to_string())).collect()
        }
        What::Notes { pitches, .. } => pitches.iter().map(key).collect(),
        What::Played { .. } | What::Other => {
            let token = hand.text.get(step.place.from..step.place.to).unwrap_or("");
            let head = token.split([':', '@', '=']).next().unwrap_or("").trim_matches(['[', ']', '(', ')']);
            match head {
                "" | "R" | "r" | "." => Vec::new(),
                head => head.split_whitespace().map(str::to_string).collect(),
            }
        }
        What::Point { .. } | What::Hold | What::Seek | What::BarLine => Vec::new(),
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

impl Part {
    fn last_bar(&self, bars: &Bars) -> u32 {
        let (bar, from) = bar_at(self.beats, bars);
        if self.beats - from > NEAR { bar } else { bar.max(2) - 1 }
    }

    /// Bars that are alike are said once.
    fn rows(&self, bars: &Bars, which: RangeInclusive<u32>) -> Vec<Row> {
        let first = *which.start();
        let all: Vec<Vec<String>> = which.map(|bar| self.bar(bar, bars)).collect();
        let columns = all.iter().map(Vec::len).max().unwrap_or(0);
        let width = |c: usize| all.iter().filter_map(|bar| bar.get(c)).map(|s| s.chars().count()).max().unwrap_or(0);
        let widths: Vec<usize> = (0..columns).map(width).collect();
        let bar = |k: usize| first + k as u32;
        let mut rows = Vec::new();
        let mut k = 0;
        while k < all.len() {
            let same = all[k..].iter().take_while(|bar| **bar == all[k]).count();
            let from = |j: usize| (j..k).zip(k..all.len()).take_while(|(j, k)| all[*j] == all[*k]).count();
            // (of two that are as long, the one nearer)
            let (j, long) = (0..k).map(|j| (j, from(j))).max_by_key(|(j, long)| (*long, *j)).unwrap_or((0, 0));
            if long >= 2 && long > same {
                rows.push((bar(k), bar(k + long - 1), format!("as {}", named(bar(j), bar(j + long - 1)))));
                k += long;
                continue;
            }
            let says = if all[k].iter().all(|cell| cell == ".") {
                "silent".to_string()
            } else {
                let cells = all[k].iter().zip(&widths).map(|(cell, &w)| format!("{cell:<w$}"));
                cells.collect::<Vec<_>>().join("  ").trim_end().to_string()
            };
            rows.push((bar(k), bar(k + same - 1), says));
            k += same;
        }
        rows
    }

    /// What stands under each beat of a bar.
    fn bar(&self, bar: u32, bars: &Bars) -> Vec<String> {
        let (from, to) = (start(bar, bars), start(bar + 1, bars));
        let beats = (to - from - NEAR).ceil().max(1.0) as usize;
        (0..beats).map(|k| self.beat(from + k as f64, (from + k as f64 + 1.0).min(to))).collect()
    }

    fn beat(&self, from: f64, to: f64) -> String {
        let at = |x: f64, t: f64| (x - t).abs() < NEAR;
        let is_in = |t: f64| t > from - NEAR && t < to - NEAR;
        let held = |t: f64| self.notes.iter().any(|n| n.on < t - NEAR && n.off > t + NEAR);
        let starts = self.notes.iter().map(|n| n.on).filter(|t| is_in(*t));
        // (a note that ends into silence is as good to know)
        let ends = self.notes.iter().map(|n| n.off).filter(|t| is_in(*t) && !held(*t));
        let points: Vec<f64> = starts.chain(ends).map(|t| t - from).collect();
        let fits = |n: &&usize| points.iter().all(|p| at((p * **n as f64).round() / **n as f64, *p));
        let Some(&cut) = CUTS.iter().find(fits) else {
            // Off every grid: in order, but not when
            let names: Vec<&str> = self.notes.iter().filter(|n| is_in(n.on)).map(|n| n.name.as_str()).collect();
            return format!("~{}", names.join(","));
        };
        let slots = (0..cut).map(|k| from + k as f64 / cut as f64).filter(|t| *t < to - NEAR);
        let says = slots.map(|t| {
            let names: Vec<&str> = self.notes.iter().filter(|n| at(n.on, t)).map(|n| n.name.as_str()).collect();
            match names.is_empty() {
                false => names.join("+"),
                true if held(t) => "-".to_string(),
                true => ".".to_string(),
            }
        });
        says.collect::<Vec<_>>().join(",")
    }
}

/// Which tracks are as long as nobody can have meant them.
pub fn lengths(hand: &Hand) -> Vec<String> {
    let (parts, clock) = (parts(hand), &hand.song.clock);
    let bars = &clock.bars;
    let plays: Vec<&Part> = parts.iter().filter(|p| !p.notes.is_empty()).collect();
    let Some(round) = clock.round else {
        // One that ends elsewhere than all the others, if those agree
        let odd = |part: &&&Part| {
            let mut others = plays.iter().filter(|p| p.line != part.line).map(|p| p.beats);
            let first = others.next()?;
            let agree = plays.len() > 2 && others.all(|beats| (beats - first).abs() < NEAR);
            (agree && (part.beats - first).abs() > NEAR).then_some((part.name.clone(), part.beats, first))
        };
        let odd = plays.iter().filter_map(|part| odd(&part));
        return odd.map(|(name, own, all)| format!("{name} is {} long, all the others {}", many(own), many(all))).collect();
    };
    let long = plays.iter().filter_map(|part| {
        let behind: Vec<&Note> = part.notes.iter().filter(|n| n.on > round.beats - NEAR).collect();
        let first = behind.first()?;
        let more = many(part.beats - round.beats);
        let heard = format!("{} is {more} longer than the round. Nobody hears what comes after it", part.name);
        Some(format!("{heard}: {}, from {} on", some(behind.iter().map(|n| n.name.as_str())), whereabouts(first.on, bars)))
    });
    long.collect()
}

fn some<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let all: Vec<&str> = names.collect();
    let more = all.len().saturating_sub(NAMED);
    let first = all[..all.len() - more].join(" ");
    if more > 0 { format!("{first} and {more} more") } else { first }
}

/// Where the notes on these lines of the text sound, a row for each bar.
pub fn sounding(hand: &Hand, lines: RangeInclusive<usize>) -> Vec<String> {
    let mut starts = vec![0];
    starts.extend(hand.text.match_indices('\n').map(|(i, _)| i + 1));
    let line = |at: usize| starts.partition_point(|start| *start <= at);
    let bars = &hand.song.clock.bars;
    let mut said = Vec::new();
    for part in parts(hand) {
        let here = part.notes.iter().filter(|n| lines.contains(&line(n.place.from)));
        let mut own: Vec<u32> = here.map(|n| bar_at(n.on, bars).0).collect();
        own.dedup();
        let (Some(first), Some(last)) = (own.iter().min(), own.iter().max()) else { continue };
        let own: HashSet<u32> = own.iter().copied().collect();
        let rows = part.rows(bars, *first..=*last);
        let rows = rows.into_iter().filter(|(a, b, _)| (*a..=*b).any(|bar| own.contains(&bar)));
        said.extend(rows.map(|(a, b, says)| {
            let bar = if a == b { "bar" } else { "bars" };
            format!("{}, {bar} {}:  {says}", part.name, named(a, b))
        }));
    }
    if said.len() > ROWS {
        let more = said.len() - ROWS;
        said.truncate(ROWS);
        said.push(format!("and {more} more: `patina look` shows them all"));
    }
    said
}

/// What has moved in time though nobody touched it: a rest that is too long pushes
/// everything behind it along.
pub fn moved(before: &Hand, now: &Hand) -> Vec<String> {
    let bars = &now.song.clock.bars;
    let old = parts(before);
    let mut said = Vec::new();
    for part in parts(now) {
        let Some(was) = old.iter().find(|p| p.name == part.name) else { continue };
        let (a, b) = (&was.notes, &part.notes);
        let same = |(x, y): &(&Note, &Note)| x.name == y.name && (x.on - y.on).abs() < NEAR;
        let front = a.iter().zip(b).take_while(same).count();
        let (Some(x), Some(y)) = (a.last(), b.last()) else { continue };
        let by = y.on - x.on;
        if by.abs() < NEAR {
            continue;
        }
        let along = |(x, y): &(&Note, &Note)| x.name == y.name && (y.on - x.on - by).abs() < NEAR;
        let tail = a.iter().rev().zip(b.iter().rev()).take_while(along).count();
        // (of notes that are all alike, one more at the end has moved none)
        let tail = tail.min(a.len() - front).min(b.len() - front);
        if tail == 0 {
            continue;
        }
        let (x, y) = (&a[a.len() - tail], &b[b.len() - tail]);
        let how = if by > 0.0 { "later" } else { "earlier" };
        let old_bars = &before.song.clock.bars;
        said.push(format!(
            "{}: everything from {} on comes {} {how} now. It was in {} and is in {}",
            part.name,
            x.name,
            many(by.abs()),
            whereabouts(x.on, old_bars),
            whereabouts(y.on, bars)
        ));
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hand(text: &str) -> Hand {
        Hand::read(text, None).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn look(text: &str) -> String {
        table(&hand(text), &[], None).unwrap()
    }

    #[test]
    fn a_bar_has_a_column_for_each_beat() {
        let song = "bpm 120\ntrack a\nC4:1 D4:0.5 E4:0.5 F4:2\nR:1 [C4 E4]:1.5 R:0.5 G4:0.25 A4:0.75\n";
        assert_eq!(
            look(song),
            "a (line 2): 8 beats, 2 bars\n   1      C4  D4,E4  F4   -\n   2      .   C4+E4  -,.  G4,A4,-,-\n"
        );
        // three in a beat, and what fits no grid
        assert!(look("track a\n(C4:0.3333)x3 R:3\n").contains("C4,C4,C4  .  .  ."));
        assert!(look("track a\nC4:0.29 D4:0.29 E4:0.42 R:3\n").contains("~C4,D4,E4"));
    }

    #[test]
    fn a_phrase_a_repeat_a_place_and_a_grid_stand_where_they_play() {
        let song = "bpm 120\nphrase p\nC4 D4\ntrack a\np p+2 >m4 (E4)x4\ntrack k kit=909\n(BD=x...x...x...x... CH=..x.)x4\n";
        assert_eq!(
            look(song),
            "a (line 4): 16 beats, 4 bars\n   1      C4  D4  D4  E4\n   2-3    silent\n   4      E4  E4  E4  E4\n\
             k (line 6): 16 beats, 4 bars\n   1-4    BD,CH  BD,CH  BD,CH  BD,CH\n"
        );
        assert!(look("track a\n((C4 D4)x2 (E4 F4)x2)x4\n").contains("   3-4    as 1-2\n   5-8    as 1-4\n"));
    }

    #[test]
    fn a_bar_of_another_meter_has_other_beats() {
        let odd = look("meter 7/8\ntrack a\nC4:1 D4 E4 F4:0.5 | G4:3.5\n");
        assert!(odd.contains("7 beats, 2 bars\n   1      C4  D4  E4  F4\n   2      G4  -   -   -\n"), "{odd}");
    }

    #[test]
    fn what_comes_after_the_round_is_said() {
        let round = "bpm 120\nround 2 bars\ntrack a\nC4:4 D4:4\ntrack hum\nR:4 C4:4 D5:4\n";
        assert_eq!(
            lengths(&hand(round)),
            ["hum is 4 beats longer than the round. Nobody hears what comes after it: D5, from bar 3 on"]
        );
        assert!(lengths(&hand(&round.replace(" D5:4", " R:4"))).is_empty(), "a rest can't be missed");
        // without a round all the others have to agree
        let three = "track a\nC4:8\ntrack b\nC4:8\ntrack c\nC4:9\n";
        assert_eq!(lengths(&hand(three)), ["c is 9 beats long, all the others 8 beats"]);
        assert!(lengths(&hand("track a\nC4:8\ntrack c\nC4:9\n")).is_empty());
    }

    #[test]
    fn a_changed_line_says_where_it_sounds() {
        let song = hand("bpm 120\ntrack a\nC4:4 D4:4\nR:8 D5:2 C5:2 E5:4\n");
        assert_eq!(sounding(&song, 4..=4), ["a, bar 5:  D5  -  C5  -", "a, bar 6:  E5  -  -   -"]);
        assert!(sounding(&song, 1..=1).is_empty());
        let long = hand("track a\nC4:4 D4:4 E4:4 F4:4 G4:4 A4:4\n");
        assert_eq!(sounding(&long, 2..=2)[4..], ["and 2 more: `patina look` shows them all"]);
    }

    /// A rest that is four beats too long moves what is behind it, on lines nobody
    /// touched.
    #[test]
    fn what_was_pushed_along_is_said() {
        let (before, now) = ("track a\nC4:4 R:4\nD5:4 E5:4\n", "track a\nC4:4 R:8\nD5:4 E5:4\n");
        let said = |a: &str, b: &str| moved(&hand(a), &hand(b));
        assert_eq!(
            said(before, now),
            ["a: everything from D5 on comes 4 beats later now. It was in bar 3 and is in bar 4"]
        );
        assert!(said(now, before)[0].contains("4 beats earlier"));
        // another note, one more at the end, one more of the same: none of these moves any
        for now in ["track a\nC4:4 R:4\nD5:4 F5:4\n", "track a\nC4:4 R:4\nD5:4 E5:4 G5:1\n"] {
            assert!(said(before, now).is_empty(), "{now}");
        }
        assert!(said("track a\n(C4)x4\n", "track a\n(C4)x5\n").is_empty());
        assert!(said(before, "track a\nC4:2 B3:2 R:4\nD5:4 E5:4\n").is_empty());
    }
}
