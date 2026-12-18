//! Somebody's program is stopped at every step in which their file gets a new text, or in which
//! it hears what they have saved. And notes that aren't whole.

use super::super::house::House;
use super::super::sheet::tests::{hold_every_step, stop, stopped};
use super::{find, note_of, write};
use crate::hand::Splice;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";
const SOON: Duration = Duration::from_secs(5);

fn wait(what: &str, is_so: impl Fn() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < Duration::from_secs(15), "{what}: it never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patina-noted-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// Somebody writes a line there.
fn says(house: &House, after: &str, line: &str) {
    let news = house.news(0);
    let at = news.text.find(after).unwrap() + after.len();
    house.edit(news.version, &[Splice { at, old: String::new(), new: line.to_string() }]).unwrap().unwrap();
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// crow's program is stopped there, and crow's editor may save once more what the file says, with
/// one line more. ada writes another one. Then crow comes back. Every line is there, once, in
/// crow's file and in the song's.
fn is_stopped(at: &'static str, saves: bool, every_step: bool, once_more: bool) {
    let dir = folder(if saves { "reads" } else { "writes" });
    let song = dir.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let window = House::open(&song, Some("ada")).unwrap();
    let (crow, own) = House::join(&song, Some("crow"), SOON).unwrap();
    wait("crow's file", || text(&own) == BASS);
    if every_step {
        hold_every_step(&own);
    }
    stop(&own, at);
    if saves {
        std::fs::write(&own, format!("{BASS}# saved\n")).unwrap();
    } else {
        says(&window, "track bass\n", "# ada\n");
    }
    wait(at, || stopped(&own));
    let has = text(&own);
    let once_more = once_more && !has.is_empty();
    if once_more {
        std::fs::write(&own, format!("{has}# more\n")).unwrap();
    }
    drop(crow);
    says(&window, "bpm 120\n", "# later\n");
    let mut lines = vec!["# later\n", if saves { "# saved\n" } else { "# ada\n" }];
    lines.extend(once_more.then_some("# more\n"));
    comes_back(&dir, window, &lines, &format!("{at}, {every_step}: {has:?}"));
}

/// crow's next program has all these lines, once, and so have ada, crow's file and the song's.
fn comes_back(dir: &Path, window: House, lines: &[&str], what: &str) {
    let song = dir.join("x.song");
    let (crow, own) = House::join(&song, Some("crow"), SOON).unwrap();
    let long = BASS.len() + lines.iter().map(|line| line.len()).sum::<usize>();
    let is_whole = |text: &str| text.len() == long && lines.iter().all(|line| text.matches(line).count() == 1);
    let all = || [window.news(0).text, crow.news(0).text, text(&own), text(&song)];
    let since = Instant::now();
    while !all().iter().all(|text| is_whole(text)) {
        assert!(since.elapsed() < Duration::from_secs(15), "{what}, and then {:?}", all());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(crow.news(0).left.is_none(), "{what}: {:?}", crow.news(0).left);
    drop((crow, window));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn who_is_stopped_while_the_file_changes_loses_nothing() {
    for every_step in [false, true] {
        for at in ["it lies beside the file", "the note tells of it", "it has its place"] {
            is_stopped(at, false, every_step, true);
            is_stopped(at, false, every_step, false);
        }
    }
    is_stopped("the old one has gone", false, true, true);
}

#[test]
fn who_is_stopped_while_a_save_is_heard_loses_nothing() {
    for at in ["somebody has saved", "the note tells of the save"] {
        is_stopped(at, true, false, true);
        is_stopped(at, true, false, false);
    }
}

/// The same in the song's file, which ada has. ada comes back, or robin has the file next.
#[test]
fn who_is_stopped_while_a_save_in_the_song_is_heard_loses_nothing() {
    for at in ["somebody has saved", "the note tells of the save"] {
        for name in ["ada", "robin"] {
            let dir = folder("song");
            let song = dir.join("x.song");
            std::fs::write(&song, BASS).unwrap();
            let window = House::open(&song, Some("ada")).unwrap();
            wait("the note", || !find(&song).is_empty());
            stop(&song, at);
            let saved = format!("{BASS}# saved\n");
            std::fs::write(&song, &saved).unwrap();
            wait(at, || stopped(&song));
            drop(window);
            let next = House::open(&song, Some(name)).unwrap();
            wait(&format!("the save, {at}, {name}"), || next.news(0).text == saved);
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!((next.news(0).text, text(&song)), (saved.clone(), saved), "{at}, {name}");
            drop(next);
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}

/// crow's program is stopped before anybody has heard of what crow saved, and the next one while
/// it makes a new file of crow's. The one after that finds it all.
#[test]
fn who_is_stopped_while_they_come_back_loses_nothing() {
    let ways = ["a new one lies beside it", "its note tells of the new one", "the old one has made way"];
    for at in ways.into_iter().chain(["the old one has gone"]) {
        let dir = folder("back");
        let song = dir.join("x.song");
        std::fs::write(&song, BASS).unwrap();
        let window = House::open(&song, Some("ada")).unwrap();
        let (crow, own) = House::join(&song, Some("crow"), SOON).unwrap();
        wait("crow's file", || text(&own) == BASS);
        stop(&own, "somebody has saved");
        std::fs::write(&own, format!("{BASS}# saved\n")).unwrap();
        wait("the save", || stopped(&own));
        drop(crow);
        says(&window, "bpm 120\n", "# later\n");
        stop(&own, at);
        assert!(House::join(&song, Some("crow"), SOON).is_err() && stopped(&own), "{at}");
        says(&window, "track bass\n", "# ada\n");
        comes_back(&dir, window, &["# later\n", "# saved\n", "# ada\n"], at);
    }
}

/// A note that is cut off anywhere, or has a letter more, says nothing.
#[test]
fn half_a_note_is_none() {
    let dir = folder("half");
    let (song, says) = (dir.join("x.song"), "00000000000000aa\n00000000000000ab lark.k3x9a/1\n");
    let note = note_of(&song).unwrap();
    write(Some(&note), says).unwrap();
    assert_eq!(find(&song), says);
    let whole = text(&note);
    for n in 0..whole.len() {
        std::fs::write(&note, &whole[..n]).unwrap();
        assert_eq!(find(&song), "", "the first {n} of it");
    }
    std::fs::write(&note, whole + "0").unwrap();
    assert_eq!(find(&song), "");
    write(Some(&note), "").unwrap();
    assert!(!note.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
