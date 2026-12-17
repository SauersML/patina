// What a change of the text does to the music, in bars.
//
// Who writes a song with a text editor sees lines, and what sounds are bars. A note
// put into the middle of a line moves all that comes after it, also what somebody else
// wrote there, and a line that has grown longer than the round loses its end. None of
// that is an error, so the song reader says nothing. Here it is said (join.rs):
//
//   bass: bar 3 is different
//   floor: bars 1-7 are new, bar 8 is empty
//   hum: wren's D5 was in bar 7 and is in bar 8 now
//
// Of what the others do every bar is said. Whoever saves something knows what they wrote,
// and hears only where it sounds in other bars than before.
//
// Bars are counted as in a wish (wish.rs), from 1. A note is in every bar it sounds in.
// It is the same note as before if its characters are, so one that was written anew has
// not moved.

use super::called;
use super::words::differences;
use crate::bars::Bars;
use crate::hand::Hand;
use crate::look::{bar, beats, tracks, Note, Track, SAME};
use crate::song::places::Place;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// So many lines are said about one kind of thing.
const MOST: usize = 4;

/// Who had a hand in what is new, and who wrote what stands there.
pub(super) struct Hands<'a> {
    pub me: &'a str,
    pub mine: bool,
    pub others: bool,
    /// Where I have changed something, in the text as it is now, and where the others have.
    pub my_places: Vec<Range<usize>>,
    pub their_places: Vec<Range<usize>>,
    pub written: &'a [(Range<usize>, String)],
}

impl<'a> Hands<'a> {
    /// Who wrote what stands here (empty: nobody has signed it).
    fn writer(&self, place: Place) -> &'a str {
        let k = self.written.partition_point(|(at, _)| at.end <= place.from);
        self.written.get(k).filter(|(at, _)| at.start <= place.from).map_or("", |(_, who)| called(who))
    }

    pub fn wrote(&self, note: &Note) -> bool {
        self.writer(note.place) == called(self.me)
    }

    /// Is it only my doing that this track is another one? (What nobody was seen at, a
    /// meter for example, may be anybody's.)
    fn is_mine(&self, track: Option<&&Track>) -> bool {
        let touched = |places: &[Range<usize>]| {
            let here = |place: Place| places.iter().any(|at| at.start <= place.to && place.from <= at.end);
            track.is_some_and(|track| track.notes.iter().any(|note| here(note.place)))
        };
        self.mine && (!self.others || touched(&self.my_places) && !touched(&self.their_places))
    }
}

/// The tracks of a song by their names.
type Named<'a> = BTreeMap<&'a str, &'a Track>;

/// What sounds in each bar of a track.
fn by_bar<'a>(track: Option<&&'a Track>, bars: &Bars) -> BTreeMap<u32, Vec<(i64, i64, &'a str)>> {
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
    fn named(all: &[Track]) -> Named<'_> {
        all.iter().map(|track| (track.name.as_str(), track)).collect()
    }
    let (old, new) = (tracks(was), tracks(now));
    let (old, new) = (named(&old), named(&new));
    let moved = slipped(was, now, &old, &new, hands);
    let mut say = together(sounds(was, now, &old, &new, hands, &moved));
    let more = moved.len().saturating_sub(MOST);
    say.extend(moved.into_iter().take(MOST).map(|(name, what)| format!("{name}: {what}")));
    if more > 0 {
        say.push(format!("and notes on {more} more tracks have moved too"));
    }
    say
}

/// In which bars something else sounds than before, by track.
fn sounds<'a>(
    was: &Hand,
    now: &Hand,
    old: &Named<'a>,
    new: &Named<'a>,
    hands: &Hands,
    moved: &[(&'a str, String)],
) -> Vec<(&'a str, String)> {
    let bars = &now.song.clock.bars;
    let round = now.song.clock.round.map(|round| bars.line_after(round.beats).0 - 1);
    let mut names: Vec<&str> = new.keys().chain(old.keys()).copied().collect();
    names.sort_unstable();
    names.dedup();
    let mut all = Vec::new();
    for name in names {
        let is_mine = hands.is_mine(new.get(name));
        // (which note has moved says more than that its old bar is empty)
        if is_mine && moved.iter().any(|(track, _)| *track == name) {
            continue;
        }
        let (before, after) = (by_bar(old.get(name), &was.song.clock.bars), by_bar(new.get(name), bars));
        let last = before.keys().chain(after.keys()).max().copied().unwrap_or(0);
        let (mut fresh, mut other, mut empty) = (Vec::new(), Vec::new(), Vec::new());
        for bar in 1..=round.unwrap_or(last) {
            match (before.get(&bar), after.get(&bar)) {
                (None, Some(_)) => fresh.push(bar),
                (Some(a), Some(b)) if a != b && !is_mine => other.push(bar),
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

/// Notes that come at another time although nobody has changed them, by track. Who did it
/// hears that, and whose note it is. Of my own that I have moved myself, only those that
/// are in another bar.
fn slipped<'a>(was: &Hand, now: &Hand, old: &Named<'a>, new: &Named<'a>, hands: &Hands) -> Vec<(&'a str, String)> {
    let moved = Moved::new(&was.text, &now.text);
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
        // Whose it is, and when it was before: somebody else's comes before mine, and one
        // that nobody has signed behind both
        let mut first: Option<(&str, &Note, f64)> = None;
        let rank = |who: &str| if who.is_empty() { 0 } else if who == me { 1 } else { 2 };
        let mut many = 0;
        for note in &track.notes {
            let nth = seen.entry(note.place).or_default();
            *nth += 1;
            let Some(before) = then.get(&note.place).and_then(|all| all.get(*nth - 1)) else { continue };
            let who = hands.writer(note.place);
            let is_told = match who == me {
                true => hands.others || bars(was, *before) != bars(now, note.beat),
                false => hands.mine,
            };
            if is_told && (note.beat - before).abs() > SAME {
                many += 1;
                if first.is_none_or(|(whose, ..)| rank(who) > rank(whose)) {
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
        let written = &note.name;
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
        say.push((*name, format!("{what}{rest}")));
    }
    say
}
