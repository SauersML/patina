// What a change of the text does to the music, in bars.
//
// Who writes a song with a text editor sees lines, and what sounds are bars. A note
// put into the middle of a line moves all that comes after it, also what somebody else
// wrote there, and a line that has grown longer than the round loses its end. None of
// that is an error, so the song reader says nothing. Here it is said (join.rs):
//
//   floor: bars 1-7 are new, bar 8 is empty
//   hum: wren's D5 was in bar 7 and is in bar 8 now
//   hum is 36 beats long now, 4 beats more than before, and the round has 32: its last
//   note is in bar 9, where nobody hears it
//
// Bars are counted as in a wish (wish.rs), from 1. A note is in every bar it sounds in.
// It is the same note as before if its characters are, so one that was written anew has
// not moved.

use super::called;
use super::words::differences;
use crate::bars::Bars;
use crate::hand::Hand;
use crate::song::places::{By, Place, What};
use crate::song::strip_comment;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// Beats closer than this are the same place.
const SAME: f64 = 1e-3;
/// So many lines are said about one kind of thing.
const MOST: usize = 4;

/// Who had a hand in what is new, and who wrote what stands there.
pub(super) struct Hands<'a> {
    pub me: &'a str,
    pub mine: bool,
    pub others: bool,
    /// Where I have changed something, in the text as it is now.
    pub at: Vec<Range<usize>>,
    pub written: &'a [(Range<usize>, String)],
}

struct Note {
    place: Place,
    beat: f64,
    end: f64,
    /// All that makes it sound as it does.
    sound: String,
}

#[derive(Default)]
struct Track {
    notes: Vec<Note>,
    /// The beat its last line ends on, rests included.
    end: f64,
}

/// What each track plays, by its name.
fn tracks(hand: &Hand) -> BTreeMap<&str, Track> {
    let lines: Vec<&str> = hand.text.lines().collect();
    let name = |part: usize| strip_comment(lines.get(part.wrapping_sub(1))?).split_whitespace().nth(1);
    let mut all: BTreeMap<&str, Track> = BTreeMap::new();
    for (i, step) in hand.steps.iter().enumerate().filter(|(_, step)| step.by != By::Lane) {
        let Some(name) = name(step.part) else { continue };
        let track = all.entry(name).or_default();
        let end = if step.end.is_finite() { step.end } else { step.beat };
        track.end = track.end.max(end);
        if hand.is_grip(i) {
            let sound = match &step.what {
                What::Other => hand.text.get(step.place.from..step.place.to).unwrap_or("").to_string(),
                what => format!("{what:?}"),
            };
            track.notes.push(Note { place: step.place, beat: step.beat, end, sound });
        }
    }
    all
}

/// The bar this beat is in.
fn bar(bars: &Bars, beat: f64) -> u32 {
    bars.line_after(bars.line_before(beat)).0
}

/// What sounds in each bar of a track.
fn by_bar<'a>(track: Option<&'a Track>, bars: &Bars) -> BTreeMap<u32, Vec<(i64, i64, &'a str)>> {
    let tidy = |beat: f64| (beat / SAME).round() as i64;
    let mut all: BTreeMap<u32, Vec<(i64, i64, &str)>> = BTreeMap::new();
    for note in track.into_iter().flat_map(|track| &track.notes) {
        let first = bar(bars, note.beat);
        for bar in first..bars.line_after(note.end).0.max(first + 1) {
            all.entry(bar).or_default().push((tidy(note.beat), tidy(note.end), note.sound.as_str()));
        }
    }
    all.values_mut().for_each(|notes| notes.sort_unstable());
    all
}

/// `bars 2-4, 7 are`
fn these(bars: &[u32]) -> String {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for bar in bars {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == *bar => *last = *bar,
            _ => runs.push((*bar, *bar)),
        }
    }
    let run = |(a, b): &(u32, u32)| if a == b { a.to_string() } else { format!("{a}-{b}") };
    let all: Vec<String> = runs.iter().map(run).collect();
    format!("{} {}", if bars.len() == 1 { "bar" } else { "bars" }, all.join(", "))
}

/// How a token begins: `D5` of `D5:1@0.5`, `[E4 G4]` of `[E4 G4]:2`, `BD` of `BD=x..`.
fn head(token: &str) -> &str {
    match token.find(']') {
        Some(end) => &token[..=end],
        None => token.split([':', '@', '~', '=']).next().unwrap_or(token),
    }
}

fn beats(n: f64) -> String {
    let n = (n * 1000.0).round() / 1000.0;
    format!("{n} {}", if n == 1.0 { "beat" } else { "beats" })
}

/// `keys, hum: bars 3-4 are different`: tracks of which the same is to be said are said
/// together.
fn together(all: Vec<(&str, String)>) -> Vec<String> {
    let mut lines: Vec<(Vec<&str>, String)> = Vec::new();
    for (track, what) in all {
        match lines.iter_mut().find(|(_, said)| *said == what) {
            Some((tracks, _)) => tracks.push(track),
            None => lines.push((vec![track], what)),
        }
    }
    let more: usize = lines.iter().skip(MOST).map(|(tracks, _)| tracks.len()).sum();
    let line = |(tracks, what): &(Vec<&str>, String)| format!("{}: {what}", tracks.join(", "));
    let mut said: Vec<String> = lines.iter().take(MOST).map(line).collect();
    if more > 0 {
        said.push(format!("and {more} more tracks sound different"));
    }
    said
}

/// Where these characters of the old text are in the new one, if they still stand there.
struct Moved {
    changes: Vec<(Range<usize>, isize)>,
}

impl Moved {
    fn new(old: &str, new: &str) -> Self {
        let mut by = 0;
        let changes = differences(old, new).into_iter().map(|(range, new)| {
            by += new.len() as isize - range.len() as isize;
            (range, by)
        });
        Self { changes: changes.collect() }
    }

    fn place(&self, place: Place) -> Option<Place> {
        let next = self.changes.partition_point(|(range, _)| range.end <= place.from);
        if self.changes.get(next).is_some_and(|(range, _)| range.start < place.to) {
            return None;
        }
        let by = next.checked_sub(1).map_or(0, |last| self.changes[last].1);
        let to = |at: usize| at.checked_add_signed(by);
        Some(Place { from: to(place.from)?, to: to(place.to)? })
    }
}

/// What is worth a line about the song as it is `now`, after it `was` another one.
pub(super) fn said(was: &Hand, now: &Hand, hands: &Hands) -> Vec<String> {
    let (old, new) = (tracks(was), tracks(now));
    let mut say = Vec::new();
    if hands.mine {
        say.extend(together(sounds(was, now, &old, &new, hands)));
    }
    say.extend(slipped(was, now, &old, &new, hands));
    say
}

/// In which bars something else sounds than before.
fn sounds<'a>(
    was: &Hand,
    now: &Hand,
    old: &BTreeMap<&'a str, Track>,
    new: &BTreeMap<&'a str, Track>,
    hands: &Hands,
) -> Vec<(&'a str, String)> {
    let bars = &now.song.clock.bars;
    let round = now.song.clock.round.map(|round| bars.line_after(round.beats).0 - 1);
    // (what others did in the same moment is theirs to hear)
    let is_mine = |track: &Track| {
        let touched = |place: Place| hands.at.iter().any(|at| at.start <= place.to && place.from <= at.end);
        !hands.others || track.notes.iter().any(|note| touched(note.place))
    };
    let mut names: Vec<&str> = new.keys().chain(old.keys()).copied().collect();
    names.sort_unstable();
    names.dedup();
    let mut all = Vec::new();
    for name in names {
        let (before, after) = (old.get(name), new.get(name));
        if !after.map_or(!hands.others, is_mine) {
            continue;
        }
        let (before, after) = (by_bar(before, &was.song.clock.bars), by_bar(after, bars));
        let last = before.keys().chain(after.keys()).max().copied().unwrap_or(0);
        let (mut fresh, mut other, mut empty) = (Vec::new(), Vec::new(), Vec::new());
        for bar in 1..=round.unwrap_or(last) {
            match (before.get(&bar), after.get(&bar)) {
                (None, Some(_)) => fresh.push(bar),
                (Some(a), Some(b)) if a != b => other.push(bar),
                (Some(_), None) => empty.push(bar),
                // (who has just begun a track may have wanted to fill the round)
                (None, None) if before.is_empty() && round.is_some() => empty.push(bar),
                _ => {}
            }
        }
        if fresh.is_empty() && other.is_empty() && (empty.is_empty() || before.is_empty()) {
            continue;
        }
        let part = |(bars, what): (&Vec<u32>, &str)| {
            let is = if bars.len() == 1 { "is" } else { "are" };
            (!bars.is_empty()).then(|| format!("{} {is} {what}", these(bars)))
        };
        let parts = [(&fresh, "new"), (&other, "different"), (&empty, "empty")];
        all.push((name, parts.into_iter().filter_map(part).collect::<Vec<_>>().join(", ")));
    }
    all
}

/// Notes that come at another time although nobody has changed them. Who did it hears
/// that, and whose note it is.
fn slipped<'a>(
    was: &Hand,
    now: &Hand,
    old: &BTreeMap<&'a str, Track>,
    new: &BTreeMap<&'a str, Track>,
    hands: &Hands,
) -> Vec<String> {
    let moved = Moved::new(&was.text, &now.text);
    let writer = |place: Place| {
        let k = hands.written.partition_point(|(at, _)| at.end <= place.from);
        hands.written.get(k).filter(|(at, _)| at.start <= place.from).map_or("", |(_, who)| called(who))
    };
    let bars = |hand: &Hand, beat: f64| bar(&hand.song.clock.bars, beat);
    let me = called(hands.me);
    let mut say = Vec::new();
    for (name, track) in new {
        // (a note in a repeat is there several times, and the first is compared with the first)
        let mut then: HashMap<Place, Vec<f64>> = HashMap::new();
        for note in old.get(name).into_iter().flat_map(|track| &track.notes) {
            if let Some(place) = moved.place(note.place) {
                then.entry(place).or_default().push(note.beat);
            }
        }
        let mut seen: HashMap<Place, usize> = HashMap::new();
        // Whose it is, and when it was before. One that nobody has signed stands behind
        let mut first: Option<(&str, &Note, f64)> = None;
        let mut many = 0;
        for note in &track.notes {
            let nth = seen.entry(note.place).or_default();
            *nth += 1;
            let Some(before) = then.get(&note.place).and_then(|all| all.get(*nth - 1)) else { continue };
            let who = writer(note.place);
            let is_told = if who == me { hands.others } else { hands.mine };
            if is_told && (note.beat - before).abs() > SAME {
                many += 1;
                if first.map_or(true, |(whose, ..)| whose.is_empty() && !who.is_empty()) {
                    first = Some((who, note, *before));
                }
            }
        }
        let Some((who, note, before)) = first else { continue };
        let whose = match who {
            "" => "the".to_string(),
            who if who == me => "your".to_string(),
            who => format!("{who}'s"),
        };
        let written = head(now.text.get(note.place.from..note.place.to).unwrap_or("note"));
        let (from, to) = (bars(was, before), bars(now, note.beat));
        let what = if from == to {
            let way = if note.beat > before { "later" } else { "earlier" };
            format!("{whose} {written} in bar {to} comes {} {way} now", beats((note.beat - before).abs()))
        } else {
            format!("{whose} {written} was in bar {from} and is in bar {to} now")
        };
        let rest = match many - 1 {
            0 => String::new(),
            1 => ", and one more note has moved with it".to_string(),
            more => format!(", and {more} more notes have moved with it"),
        };
        say.push(format!("{name}: {what}{rest}"));
    }
    let more = say.len().saturating_sub(MOST);
    say.truncate(MOST);
    if more > 0 {
        say.push(format!("and notes on {more} more tracks have moved too"));
    }
    say
}

/// A track that is longer than the round, and what nobody hears of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Over {
    beats: f64,
    round: f64,
    unheard: usize,
    bar: u32,
    /// Some of that I wrote.
    pub mine: bool,
}

/// The tracks that are longer than the round, by name.
pub(super) fn over(now: &Hand, me: &str, written: &[(Range<usize>, String)]) -> BTreeMap<String, Over> {
    let Some(round) = now.song.clock.round else { return BTreeMap::new() };
    let is_mine = |note: &&Note| {
        let here = |at: &Range<usize>| at.start <= note.place.from && note.place.from < at.end;
        written.iter().any(|(at, who)| here(at) && called(who) == called(me))
    };
    let of = |(name, track): (&str, Track)| {
        let unheard: Vec<&Note> = track.notes.iter().filter(|note| note.beat > round.beats - SAME).collect();
        let first = unheard.iter().map(|note| note.beat).min_by(f64::total_cmp)?;
        let over = Over {
            beats: track.end,
            round: round.beats,
            unheard: unheard.len(),
            bar: bar(&now.song.clock.bars, first),
            mine: unheard.iter().copied().any(|note| is_mine(&note)),
        };
        Some((name.to_string(), over))
    };
    tracks(now).into_iter().filter_map(of).collect()
}

impl Over {
    /// `before`: how long the track was, if that is known.
    pub fn say(&self, name: &str, before: Option<f64>) -> String {
        let longer = before.map(|before| self.beats - before).filter(|by| *by > SAME);
        let now = longer.map_or(String::new(), |by| format!(" now, {} more than before,", beats(by)));
        let (last, bar) = (self.unheard, self.bar);
        let end = match last {
            1 => format!("its last note is in bar {bar}, where nobody hears it"),
            _ => format!("its last {last} notes come from bar {bar} on, where nobody hears them"),
        };
        format!("{name} is {} long{now} and the round has {}: {end}", beats(self.beats), self.round)
    }
}

/// How long each track is, in beats.
pub(super) fn lengths(hand: &Hand) -> BTreeMap<String, f64> {
    tracks(hand).into_iter().map(|(name, track)| (name.to_string(), track.end)).collect()
}
