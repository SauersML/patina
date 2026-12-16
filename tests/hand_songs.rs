//! The hand on real songs: notes and points in songs/ and films/ are moved
//! one at a time and moved back. Each time the song reader says whether
//! anything else changed, and the text has to come back byte for byte. What
//! is refused is counted, by reason.
//!
//! An ordinary run tries one note in 199. All of them:
//! `HAND_EVERY=1 cargo test --release --test hand_songs -- --nocapture`
//! (HAND_ONLY=a.song,b.song limits it to those songs).

use patina::hand::{back, put, Also, Edit, Hand, Why};
use patina::song::places::{By, What};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// How often each thing happened, and where it did first.
#[derive(Default)]
struct Tally(BTreeMap<String, (usize, String)>);

impl Tally {
    fn add(&mut self, what: String, place: impl FnOnce() -> String) {
        self.0.entry(what).or_insert_with(|| (0, place())).0 += 1;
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

/// Takes back what was really done.
type Turn = Box<dyn Fn(Edit) -> Edit>;

/// What to try on step `i`: its name, the edit, and the way back.
fn edits(hand: &Hand, i: usize) -> Vec<(&'static str, Edit, Turn)> {
    let step = &hand.steps[i];
    let length = step.end - step.beat;
    let mut all: Vec<(&'static str, Edit, Turn)> = Vec::new();
    let turned = |edit: Edit| match edit {
        Edit::Later(by) => Edit::Later(-by),
        Edit::Longer(by) => Edit::Longer(-by),
        Edit::Pitch { note, by } => Edit::Pitch { note, by: -by },
        edit => edit,
    };
    all.push(("later", Edit::Later(0.25), Box::new(turned)));
    all.push(("earlier", Edit::Later(-0.25), Box::new(turned)));
    if let What::Point { value } = step.what {
        all.push(("value", Edit::Value(value * 0.75), Box::new(move |_| Edit::Value(value))));
        return all;
    }
    all.push(("longer", Edit::Longer(0.25), Box::new(turned)));
    all.push(("shorter", Edit::Longer(-length / 2.0), Box::new(turned)));
    let (notes, vel) = match &step.what {
        What::Notes { pitches, vel, .. } => (pitches.len(), *vel),
        _ => (1, 0.8),
    };
    all.push(("velocity", Edit::Velocity(0.35), Box::new(move |_| Edit::Velocity(vel))));
    all.extend((0..notes).map(|note| ("pitch", Edit::Pitch { note, by: 1 }, Box::new(turned) as Turn)));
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
        let hand = match Hand::read(&text) {
            Ok(hand) => hand,
            Err(e) => {
                println!("{name}: not read: {e}");
                continue;
            }
        };
        let read = start.elapsed().as_secs_f64() * 1e3;
        let mut seen = HashSet::new();
        let grips: Vec<usize> = (0..hand.steps.len())
            .filter(|&i| hand.is_grip(i) && seen.insert(hand.steps[i].place))
            .step_by(every)
            .collect();
        // (alone, before the others start: a window waits this long)
        let alone = std::time::Instant::now();
        let one = grips.first().map(|&i| hand.edit(i, Edit::Longer(-0.01)).is_ok());
        let edit = alone.elapsed().as_secs_f64() * 1e3;
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    let mut mine = Tally::default();
                    while let Some(&i) = grips.get(next.fetch_add(1, Ordering::SeqCst)) {
                        try_step(&name, &text, &hand, i, &mut mine);
                    }
                    let mut all = tally.lock().unwrap();
                    for (what, (n, place)) in mine.0 {
                        all.0.entry(what).or_insert_with(|| (0, place)).0 += n;
                    }
                });
            }
        });
        println!(
            "{name}: {} notes and points, a reading {read:.1} ms, an edit {edit:.1} ms (made: {one:?}), {:.1} s",
            grips.len(),
            start.elapsed().as_secs_f64()
        );
    }

    let tally = tally.into_inner().unwrap();
    println!();
    for (what, (n, place)) in &tally.0 {
        println!("{n:7}  {what}  (first: {place})");
    }
    let made = |edit: &str| tally.0.iter().filter(|(w, _)| w.starts_with(edit)).any(|(w, _)| w.contains("moved"));
    for edit in ["later", "earlier", "longer", "shorter", "velocity", "pitch", "value"] {
        assert!(made(edit), "nothing went {edit}");
    }
}

fn try_step(name: &str, text: &str, hand: &Hand, i: usize, tally: &mut Tally) {
    let step = &hand.steps[i];
    let written = &text[step.place.from..step.place.to];
    let place = || format!("{name} line {}: {written}", hand.line(i));
    tally.add(format!("{}: tried", if step.by == By::Lane { "a point" } else { "a note" }), place);
    for (kind, edit, turned) in edits(hand, i) {
        let moved = match hand.edit(i, edit) {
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
                Also::LongerFormula { .. } => "a formula runs to the new end of the song",
            };
            tally.add(format!("{kind}: made and said, {said}"), place);
        }

        // The same by a second edit that remembers nothing: the note has to
        // be as it was, and the text may be spelled differently
        let which = hand.copies(i).iter().position(|c| *c == i).unwrap();
        match moved.hand.edit(moved.steps[which], turned(moved.edit)) {
            Ok(home) if home.hand.text == *text => {
                tally.add(format!("{kind}: a second edit gives the same text"), place);
            }
            Ok(_) => tally.add(format!("{kind}: a second edit gives the same song, spelled differently"), place),
            Err(refused) => tally.add(format!("{kind}: no second edit goes back: {:?}", refused.why), place),
        }
    }
}
