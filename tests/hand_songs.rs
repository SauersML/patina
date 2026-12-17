//! The hand on real songs: notes and points in songs/ and films/ are moved
//! one at a time and moved back, taken out and put back, and every rest gets
//! a new note. Each time the song reader says whether anything else changed,
//! and the text has to come back byte for byte. What is refused is counted,
//! by reason.
//!
//! An ordinary run tries one place in 199. All of them:
//! `HAND_EVERY=1 cargo test --release --test hand_songs -- --nocapture`
//! (HAND_ONLY=a.song,b.song limits it to those songs).

use patina::hand::{back, put, Also, Edit, Hand, Why};
use patina::song::places::{By, What};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// How often each thing happened, and where it did first; and the edit that
/// took longest, in ms, with its step.
#[derive(Default)]
struct Tally {
    seen: BTreeMap<String, (usize, String)>,
    longest: Option<(f64, usize, Edit)>,
}

impl Tally {
    fn add(&mut self, what: String, place: impl FnOnce() -> String) {
        self.seen.entry(what).or_insert_with(|| (0, place())).0 += 1;
    }

    fn took(&mut self, ms: f64, i: usize, edit: Edit) {
        if self.longest.map_or(true, |(most, ..)| ms > most) {
            self.longest = Some((ms, i, edit));
        }
    }
}

fn songs() -> Vec<PathBuf> {
    let inside = |dir: &str| -> Vec<PathBuf> {
        std::fs::read_dir(dir).map_or(Vec::new(), |d| d.filter_map(|e| Some(e.ok()?.path())).collect())
    };
    let mut paths = inside("songs");
    paths.extend(inside("films").iter().flat_map(|film| inside(&film.to_string_lossy())));
    let only = std::env::var("HAND_ONLY").ok();
    paths.retain(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.ends_with(".song") && only.as_ref().map_or(true, |o| o.split(',').any(|x| x == name))
    });
    paths.sort();
    paths
}

/// The edit that takes back what was really done, if there is one.
type Turn = Box<dyn Fn(Edit) -> Option<Edit>>;

/// The key of a note near step `i` on its track.
fn key_near(hand: &Hand, i: usize) -> i32 {
    let step = &hand.steps[i];
    let near = |k: &usize| hand.steps[*k].part == step.part;
    let key = |k: usize| match &hand.steps[k].what {
        What::Notes { pitches, .. } | What::Played { pitches, .. } => pitches.first().map(|p| p.round() as i32),
        _ => None,
    };
    let before = (0..=i).rev().take_while(near).find_map(key);
    before.or_else(|| (i..hand.steps.len()).take_while(near).find_map(key)).unwrap_or(match step.by {
        By::Slices => 1,
        By::Guitar => 52,
        By::Violin | By::Section => 69,
        By::Keys | By::Drums | By::Lane => 60,
    })
}

/// A new note, so many beats after step `i` begins, and out it goes again.
fn new_note(hand: &Hand, i: usize, name: &'static str, after: f64, beats: f64) -> (&'static str, Edit, Turn) {
    let note = Edit::Note { after, beats, key: key_near(hand, i), level: None };
    (name, note, Box::new(|_| Some(Edit::Out { note: None })))
}

/// What to try on step `i`: its name, the edit, and the way back.
fn edits(hand: &Hand, i: usize) -> Vec<(&'static str, Edit, Turn)> {
    let step = &hand.steps[i];
    let length = step.end - step.beat;
    let mut all: Vec<(&'static str, Edit, Turn)> = Vec::new();
    if hand.is_room(i) {
        return vec![new_note(hand, i, "a new note", length / 4.0, length / 2.0)];
    }
    let turned = |edit: Edit| match edit {
        Edit::Later(by) => Some(Edit::Later(-by)),
        Edit::Longer(by) => Some(Edit::Longer(-by)),
        Edit::Pitch { note, by } => Some(Edit::Pitch { note, by: -by }),
        _ => None,
    };
    all.push(("out", Edit::Out { note: None }, Box::new(turned)));
    all.push(("later", Edit::Later(0.25), Box::new(turned)));
    all.push(("earlier", Edit::Later(-0.25), Box::new(turned)));
    if let What::Point { value } = step.what {
        all.push(("value", Edit::Value(value * 0.75), Box::new(move |_| Some(Edit::Value(value)))));
        return all;
    }
    all.push(("longer", Edit::Longer(0.25), Box::new(turned)));
    all.push(("shorter", Edit::Longer(-length / 2.0), Box::new(turned)));
    let (notes, vel) = match &step.what {
        What::Notes { pitches, vel, .. } | What::Played { pitches, vel } => (pitches.len(), *vel),
        _ => (1, 0.8),
    };
    all.push(("velocity", Edit::Velocity(0.35), Box::new(move |_| Some(Edit::Velocity(vel)))));
    all.extend((0..notes).map(|note| ("pitch", Edit::Pitch { note, by: 1 }, Box::new(turned) as Turn)));
    if notes > 1 {
        let one = |note| ("one of a chord out", Edit::Out { note: Some(note) }, Box::new(turned) as Turn);
        all.extend((0..notes).map(one));
    }
    all
}

#[test]
fn every_note_moves_alone_and_comes_back() {
    let every: usize = std::env::var("HAND_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(199);
    let songs = songs();
    assert!(!songs.is_empty());
    let tally = Mutex::new(Tally::default());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());

    // (one song after another, each with all hands: the long ones are long)
    for path in &songs {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(path).unwrap();
        let start = std::time::Instant::now();
        let hand = match Hand::read(&text, path.parent()) {
            Ok(hand) => hand,
            Err(e) => {
                println!("{name}: not read: {e}");
                continue;
            }
        };
        let read = start.elapsed().as_secs_f64() * 1e3;
        let mut seen = HashSet::new();
        let grips: Vec<usize> = (0..hand.steps.len())
            .filter(|&i| (hand.is_grip(i) || hand.is_room(i)) && seen.insert(hand.steps[i].place))
            .step_by(every)
            .collect();
        let part = |i: usize| hand.steps.get(i).map(|s| s.part);
        let lasts = (0..hand.steps.len()).filter(|&i| part(i + 1) != part(i) && hand.steps[i].by != By::Lane);
        let lasts: Vec<usize> = lasts.collect();
        let work: Vec<(usize, bool)> =
            grips.iter().map(|&i| (i, false)).chain(lasts.iter().map(|&i| (i, true))).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    let mut mine = Tally::default();
                    while let Some(&(i, is_last)) = work.get(next.fetch_add(1, Ordering::SeqCst)) {
                        let edits = if is_last {
                            let step = &hand.steps[i];
                            let behind = step.end - step.beat + 1.0;
                            let level = hand.level(step.part).unwrap_or(1.0);
                            vec![
                                new_note(&hand, i, "a new note behind the last", behind, 0.5),
                                ("level", Edit::Level(0.35), Box::new(move |_| Some(Edit::Level(level)))),
                            ]
                        } else {
                            edits(&hand, i)
                        };
                        try_step(&name, &text, &hand, i, edits, &mut mine);
                    }
                    let mut all = tally.lock().unwrap();
                    for (what, (n, place)) in mine.seen {
                        all.seen.entry(what).or_insert_with(|| (0, place)).0 += n;
                    }
                    if let Some((ms, i, edit)) = mine.longest {
                        all.took(ms, i, edit);
                    }
                });
            }
        });
        // (once more with nothing beside it: a window waits this long)
        let longest = tally.lock().unwrap().longest.take().map_or("no edit".to_string(), |(ms, i, edit)| {
            let alone = std::time::Instant::now();
            let _ = hand.edit(i, edit);
            let alone = alone.elapsed().as_secs_f64() * 1e3;
            format!("longest edit {alone:.1} ms alone, {ms:.1} ms among others (line {}, {edit:?})", hand.line(i))
        });
        println!(
            "{name}: {} places, a reading {read:.1} ms, {longest}, {:.1} s",
            grips.len(),
            start.elapsed().as_secs_f64()
        );
    }

    let tally = tally.into_inner().unwrap();
    println!();
    for (what, (n, place)) in &tally.seen {
        println!("{n:7}  {what}  (first: {place})");
    }
    if std::env::var("HAND_ONLY").is_ok() {
        return;
    }
    let made = |edit: &str| tally.seen.iter().filter(|(w, _)| w.starts_with(edit)).any(|(w, _)| w.contains("moved"));
    let kinds = ["later", "earlier", "longer", "shorter", "velocity", "pitch", "value", "out", "one of a chord"];
    for edit in kinds.into_iter().chain(["a new note:", "a new note behind", "level"]) {
        assert!(made(edit), "nothing went {edit}");
    }
}

fn try_step(
    name: &str,
    text: &str,
    hand: &Hand,
    i: usize,
    edits: Vec<(&'static str, Edit, Turn)>,
    tally: &mut Tally,
) {
    let step = &hand.steps[i];
    let written = &text[step.place.from..step.place.to];
    let place = || format!("{name} line {}: {written}", hand.line(i));
    let what = match step.by {
        _ if hand.is_room(i) => "a rest",
        By::Lane => "a point",
        _ => "a note",
    };
    tally.add(format!("{what}: tried"), place);
    for (kind, edit, turned) in edits {
        let start = std::time::Instant::now();
        let made = hand.edit(i, edit);
        tally.took(start.elapsed().as_secs_f64() * 1e3, i, edit);
        let moved = match made {
            Ok(moved) => moved,
            Err(refused) => {
                let why = match &refused.why {
                    // (without its numbers)
                    Why::Reader(said) => format!("the reader says: {}", said.split(": ").last().unwrap_or("")),
                    _ => refused.to_string().split_once(": ").map_or(String::new(), |(_, why)| why.to_string()),
                };
                tally.add(format!("{kind}: refused, {why}"), place);
                continue;
            }
        };
        let again = put(&moved.hand.text, &back(&moved.splices));
        assert_eq!(again.as_deref(), Some(text), "{}: {edit:?} does not come back", place());
        tally.add(format!("{kind}: moved, and back byte for byte"), place);
        for also in &moved.also {
            let said = match also {
                Also::Strings => "the player may finger what follows differently",
                Also::SharedLevel => "another track gets the same level",
                Also::LongerFormula { .. } => "a formula runs to the new end of the song",
            };
            tally.add(format!("{kind}: made and said, {said}"), place);
        }

        // The same by a second edit that remembers nothing: the note has to
        // be as it was, and the text may be spelled differently
        let which = hand.copies(i).iter().position(|c| *c == i).unwrap();
        let step = match edit {
            Edit::Level(_) => Some(i),
            _ => moved.steps.get(which).copied(),
        };
        let Some((step, edit)) = step.zip(turned(moved.edit)) else { continue };
        match moved.hand.edit(step, edit) {
            Ok(home) if home.hand.text == *text => {
                tally.add(format!("{kind}: a second edit gives the same text"), place);
            }
            Ok(_) => tally.add(format!("{kind}: a second edit gives the same song, spelled differently"), place),
            Err(refused) => tally.add(format!("{kind}: no second edit goes back: {:?}", refused.why), place),
        }
    }
}
