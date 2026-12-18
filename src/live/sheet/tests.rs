//! A song's file, with editors that save there in every way they have.

use super::{put_away, set_aside_before, Found, Sheet, BLINK, STAYS, TICK};
use crate::aside::trial::{after_every_step, clear, WAYS};
use crate::aside::{beside, Aside, Is};
use crate::hand::Splice;
use crate::live::{house::House, journal};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A folder with this song, and nothing else in it.
fn folder(name: &str, text: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("patina-sheet-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let dir = fs::canonicalize(dir).unwrap();
    let path = dir.join("x.song");
    fs::write(&path, text).unwrap();
    (dir, path)
}

/// The sheet of somebody who has read what the file says.
fn opened(path: &Path) -> Sheet {
    let mut sheet = Sheet::open(path, Vec::new());
    sheet.first().unwrap().text.unwrap();
    sheet
}

fn put(sheet: &mut Sheet, text: &str) {
    let since = Instant::now();
    while sheet.write(text).unwrap().is_none() {
        assert!(since.elapsed() < 2 * STAYS, "it never came: {text}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What it says, and the number of the text that came where it lies now.
fn heard(sheet: &mut Sheet) -> (Result<String, String>, Option<u64>) {
    let found = found(sheet);
    (found.text, found.aside.map(|aside| aside.number))
}

fn found(sheet: &mut Sheet) -> Found {
    let since = Instant::now();
    loop {
        // (where a disk doesn't say that something has changed, it's read after `STAYS`)
        assert!(since.elapsed() < 2 * STAYS, "nobody heard it");
        if let Some(found) = sheet.look() {
            return found;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// So long nothing new is heard.
fn nothing_for(sheet: &mut Sheet, long: Duration, may_go: bool) {
    let since = Instant::now();
    while since.elapsed() < long {
        assert!(sheet.look().is_none(), "something new is said");
        sheet.clear(|_, _| may_go);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Nobody writes there any more, and they say nothing new.
fn until_the_old_ones_go(sheet: &mut Sheet) {
    let since = Instant::now();
    while sheet.has_old() {
        assert!(since.elapsed() < 3 * STAYS, "they never went");
        assert!(sheet.look().is_none(), "an old one says something new");
        sheet.clear(|_, _| true);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn names(dir: &Path) -> Vec<String> {
    let files = fs::read_dir(dir).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
    // (some disks keep what is deleted under a name of their own)
    let is_the_disks = |name: &String| name.starts_with(".fuse_hidden") || name.starts_with(".nfs");
    let mut all: Vec<_> = files.filter(|name| !is_the_disks(name)).collect();
    all.sort();
    all
}

fn says(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// Somebody saves what can't be read, just as something new comes. It stands there again, and what
/// had come lies aside until it's read.
#[test]
fn what_cannot_be_read_stands_there_again_and_nothing_goes_for_that() {
    for cannot in WAYS {
        let (dir, path) = folder(&format!("back-{}", cannot.len()), "one\n");
        after_every_step(&path, cannot, |_| {});
        let mut sheet = opened(&path);
        fs::write(&path, "one?\n").unwrap();
        put(&mut sheet, "two\n");
        let odd = found(&mut sheet);
        assert_eq!((odd.text.as_deref(), says(&path).as_str()), (Ok("one?\n"), "two\n"));
        fs::write(&path, "three\n").unwrap();
        assert!(sheet.put_back(&odd.aside.unwrap()));
        assert_eq!(says(&path), "one?\n");
        assert_eq!(heard(&mut sheet), (Ok("three\n".to_string()), Some(2)), "somebody had saved since");
        assert_eq!(heard(&mut sheet), (Ok("one?\n".to_string()), None), "and that is news");
        until_the_old_ones_go(&mut sheet);
        assert_eq!(names(&dir), ["x.song"]);
        clear(&dir);
    }
}

/// An editor has opened the file, something new comes there, and only then it writes. If the journal
/// hasn't got it yet the old file stays. If the program ends, the next one that knows the mark
/// reads it, and whoever doesn't know it leaves it alone.
#[test]
fn who_has_the_file_open_when_something_new_comes_is_heard() {
    for is_next in [false, true] {
        let (dir, path) = folder(&format!("open-{is_next}"), "bpm 120\n");
        let mut sheet = opened(&path);
        let mut editor = File::options().write(true).open(&path).unwrap();
        put(&mut sheet, "bpm 121\n");
        put(&mut sheet, "bpm 123\n");
        assert!(sheet.look().is_none());
        std::io::Write::write_all(&mut editor, b"bpm 122\n").unwrap();
        drop(editor);
        if is_next {
            let mark = sheet.mark().to_string();
            fs::write(dir.join(format!(".x.song.{mark}-3.tmp")), "bp").unwrap();
            fs::write(dir.join(".x.song.save.tmp"), "an editor's").unwrap();
            drop(sheet);
            let stranger = Sheet::open(&path, vec!["z9z9z9".to_string()]);
            assert_eq!((stranger.has_old(), stranger.others().map(|all| all.len())), (false, [0, 2]));
            assert_eq!(names(&dir).len(), 5);
            sheet = Sheet::open(&path, vec![mark]);
            assert_eq!(sheet.first().unwrap().text.unwrap(), "bpm 123\n");
            assert_eq!(names(&dir).len(), 4, "what never came goes");
            let all: Vec<_> = sheet.all_old().into_iter().map(|found| found.text.unwrap()).collect();
            assert_eq!(all, ["bpm 121\n", "bpm 122\n"]);
        } else {
            assert_eq!(heard(&mut sheet), (Ok("bpm 122\n".to_string()), Some(1)));
        }
        nothing_for(&mut sheet, STAYS + BLINK, false);
        assert!(names(&dir).iter().filter(|name| name.ends_with(".was")).count() == 2, "{:?}", names(&dir));
        assert_eq!(says(&path), "bpm 123\n");
        until_the_old_ones_go(&mut sheet);
        assert_eq!(names(&dir).last().unwrap(), "x.song");
        assert_eq!(names(&dir).len(), 1 + usize::from(is_next));
        clear(&dir);
    }
}

/// Somebody has moved the file away. What lies beside it stays as long as there is no other, and
/// doesn't come in its place: it's theirs.
#[test]
fn what_stood_there_before_stays_until_there_is_a_file() {
    let (dir, path) = folder("moved", "bpm 120\n");
    let away = dir.join("away");
    let mut sheet = opened(&path);
    put(&mut sheet, "bpm 121\n");
    fs::rename(&path, &away).unwrap();
    nothing_for(&mut sheet, STAYS + Duration::from_secs(1), true);
    let left = names(&dir);
    assert!(left.len() == 2 && left[0].ends_with(".was") && left[1] == "away", "{left:?}");
    fs::rename(&away, &path).unwrap();
    until_the_old_ones_go(&mut sheet);
    assert_eq!((names(&dir), says(&path).as_str()), (vec!["x.song".to_string()], "bpm 121\n"));
    clear(&dir);
}

/// A new file is whole from the first moment, and an editor saves there before anyone has looked
/// again: that is news, also if its clock is an hour ahead.
#[test]
fn what_is_saved_at_once_where_something_came_is_heard() {
    for is_new in [true, false] {
        let (dir, path) = folder(&format!("at-once-{is_new}"), "bpm 119\n");
        let mut sheet = opened(&path);
        if is_new {
            fs::remove_file(&path).unwrap();
            let since = Instant::now();
            while since.elapsed() < BLINK {
                assert!(sheet.look().is_none());
            }
        }
        put(&mut sheet, "bpm 120\n");
        fs::write(&path, "bpm 121\n").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(std::time::SystemTime::now() + Duration::from_secs(3600)).unwrap();
        drop(file);
        assert_eq!(heard(&mut sheet), (Ok("bpm 121\n".to_string()), None));
        assert!(sheet.answered());
        until_the_old_ones_go(&mut sheet);
        assert_eq!((names(&dir), says(&path).as_str()), (vec!["x.song".to_string()], "bpm 121\n"));
        clear(&dir);
    }
}

/// What can't go into the song gets a name that everybody sees, and nobody's file is replaced by it.
#[test]
fn what_is_set_aside_gets_a_name_that_is_free() {
    let (dir, path) = folder("aside", "bpm 120\n");
    let mut sheet = opened(&path);
    fs::write(&path, "bpm what\n").unwrap();
    put(&mut sheet, "bpm 121\n");
    let theirs = dir.join("x.before.song");
    fs::write(&theirs, "theirs\n").unwrap();
    let aside = found(&mut sheet).aside.unwrap();
    let to = sheet.set_aside(&aside).unwrap();
    assert_eq!((to.as_path(), says(&to).as_str()), (dir.join("x.before-2.song").as_path(), "bpm what\n"));
    assert_eq!((says(&theirs).as_str(), sheet.has_old()), ("theirs\n", false));
    fs::write(dir.join("x.before-they.song"), "").unwrap();
    assert_eq!(set_aside_before(&path), [to, theirs.clone()]);
    // (one that is gone can't be put anywhere, and nothing is there for that)
    assert!(put_away(&dir.join("none"), &path).is_err());
    assert_eq!(names(&dir), ["x.before-2.song", "x.before-they.song", "x.before.song", "x.song"]);
    clear(&dir);
}

/// A file of somebody's own gives way just as an editor puts a new one there. What that one says is
/// there afterwards, under one name or the other.
#[test]
fn what_comes_where_a_file_gives_way_stays() {
    for round in 0..300 {
        let (dir, path) = folder("away", "old\n");
        let new = dir.join("new");
        fs::write(&new, "new\n").unwrap();
        let mut sheet = opened(&path);
        let at_once = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                at_once.wait();
                super::patiently(|| fs::rename(&new, &path)).unwrap();
            });
            at_once.wait();
            sheet.go();
        });
        let left: Vec<_> = names(&dir).iter().map(|name| says(&dir.join(name))).collect();
        assert!(left.iter().any(|text| text == "new\n"), "round {round}: {:?} {left:?}", names(&dir));
        clear(&dir);
    }
}

/// Text that a power cut has left as zeros is no text, and an empty file may be one that an editor
/// has only just opened.
#[test]
fn zeros_are_no_text_and_an_empty_file_is_none_yet() {
    let (dir, path) = folder("zeros", "bpm 120\n");
    let mut sheet = opened(&path);
    fs::write(&path, [0; 8]).unwrap();
    assert!(found(&mut sheet).text.is_err());
    fs::write(&path, "").unwrap();
    let since = Instant::now();
    while !sheet.is_blank() {
        assert!(sheet.look().is_none() && since.elapsed() < STAYS);
    }
    fs::write(&path, "bpm 121\n").unwrap();
    assert_eq!(heard(&mut sheet), (Ok("bpm 121\n".to_string()), None));
    clear(&dir);
}

/// How editors save, and in how many steps: into the file, which is emptied first or cut to its
/// length at the end (Notepad), a new one over it, or the old one aside first (vim).
const EDITORS: [(&str, usize); 4] = [("into it", 2), ("into it, then cut", 3), ("over it", 1), ("aside", 4)];

struct Editor {
    how: &'static str,
    dir: PathBuf,
    file: Option<File>,
    done: usize,
}

impl Editor {
    fn go_on(&mut self, up_to: usize) {
        while self.done < up_to {
            self.step();
            self.done += 1;
        }
    }

    fn step(&mut self) {
        let [song, theirs, copy] = ["x.song", "theirs", "x.song~"].map(|name| self.dir.join(name));
        let write = |file: &mut File| std::io::Write::write_all(file, b"theirs\n").unwrap();
        match (self.how, self.done) {
            ("into it", 0) | ("aside", 1) => {
                self.file = Some(super::patiently(|| File::create(&song)).unwrap());
            }
            ("into it", _) | ("aside", 2) => write(&mut self.file.take().unwrap()),
            ("into it, then cut", 0) => {
                let open = || File::options().write(true).create(true).truncate(false).open(&song);
                self.file = Some(super::patiently(open).unwrap());
            }
            ("into it, then cut", 1) => write(self.file.as_mut().unwrap()),
            ("into it, then cut", _) => self.file.take().unwrap().set_len(7).unwrap(),
            // (in between there may be nothing to put aside)
            ("aside", 0) => drop(fs::rename(&song, &copy)),
            ("aside", _) => drop(fs::remove_file(&copy)),
            _ => super::patiently(|| fs::rename(&theirs, &song)).unwrap(),
        }
    }
}

/// The editor takes its `first` steps, then comes our change, and then the rest. After our step
/// `at` it gets as far as `then`. Gives back whether there was such a step.
fn is_heard_once(
    cannot: &'static [u32],
    (how, steps): (&'static str, usize),
    first: usize,
    at: usize,
    then: usize,
) -> bool {
    let name = format!("order-{}-{}-{first}-{at}-{then}", cannot.len(), how.replace(' ', ""));
    let (dir, path) = folder(&name, "old, and longer than theirs\n");
    fs::write(dir.join("theirs"), "theirs\n").unwrap();
    let mut sheet = opened(&path);
    let editor = Arc::new(Mutex::new(Editor { how, dir: dir.clone(), file: None, done: 0 }));
    editor.lock().unwrap().go_on(first);
    let (theirs, count) = (editor.clone(), Arc::new(Mutex::new(0)));
    let done = count.clone();
    after_every_step(&path, cannot, move |step| {
        *done.lock().unwrap() = step;
        if step == at {
            theirs.lock().unwrap().go_on(then);
        }
    });
    // (if there is nothing or somebody was faster, ours has to wait for a look)
    let ours = sheet.write("ours\n").map(|put| put.is_some());
    let was_there = *count.lock().unwrap() >= at;
    after_every_step(&path, cannot, |_| {});
    editor.lock().unwrap().go_on(steps);

    let order = format!("{cannot:?} {how}: {first} steps, ours {ours:?}, {then} after {at}");
    let (mut said, since) = (Vec::new(), Instant::now());
    while said.is_empty() || sheet.has_old() {
        assert!(since.elapsed() < 5 * STAYS, "{order}: {said:?} {:?}", names(&dir));
        said.extend(sheet.look().map(|found| found.text));
        sheet.clear(|_, _| true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(said, [Ok("theirs\n".to_string())], "{order}");
    let _ = fs::remove_file(dir.join("theirs"));
    assert_eq!(names(&dir), ["x.song"], "{order}");
    clear(&dir);
    was_there
}

/// One save and one change of ours, in every order that their steps can take, whatever the disk can
/// do. What was saved is heard, and once.
#[test]
fn a_save_and_a_change_in_every_order() {
    std::thread::scope(|all| {
        for cannot in WAYS {
            for editor in EDITORS {
                for (first, then) in
                    (0..=editor.1).flat_map(|first| (first..=editor.1).map(move |then| (first, then)))
                {
                    all.spawn(move || {
                        let steps = (1..).take_while(|at| is_heard_once(cannot, editor, first, *at, then)).count();
                        assert!(steps > 3 || first > 0, "{cannot:?} {editor:?}: only {steps} steps of ours");
                    });
                }
            }
        }
    });
}

/// An editor that writes for longer than anybody waits for an answer doesn't hear that nothing came
/// of it.
#[test]
fn a_save_that_goes_on_has_not_come_to_nothing() {
    let (dir, path) = folder("goes-on", "bpm 120\n");
    let (mut sheet, mut text) = (opened(&path), "bpm 120\n".to_string());
    let since = Instant::now();
    while since.elapsed() < TICK + BLINK {
        text.push_str("# more\n");
        fs::write(&path, &text).unwrap();
        assert!(sheet.look().is_none() && !sheet.came_to_nothing());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(heard(&mut sheet), (Ok(text), None));
    assert!(sheet.answered());
    clear(&dir);
}

/// What is ours and what is somebody else's is told by the mark, and what comes back by its number.
#[test]
fn what_lies_there_is_known_by_its_mark() {
    let (dir, path) = folder("marks", "bpm 120\n");
    let names = ["x.was-k3f9a7-2.song", ".x.song.k3f9a7-1.was", "x.was-b2c4d5-31.song", "x.was-final-2.song"];
    names.iter().for_each(|name| fs::write(dir.join(name), format!("# {name}\n")).unwrap());
    let mut sheet = Sheet::open(&path, vec!["k3f9a7".to_string()]);
    let others = sheet.others();
    assert_eq!(others, [vec![dir.join(names[0])], vec![dir.join(names[2])]]);
    let all: Vec<Found> = sheet.all_old();
    let read: Vec<_> = all.iter().map(|found| found.aside.as_ref().map(|aside| (aside.number, aside.is))).collect();
    assert_eq!(read.len(), 2, "{read:?}");
    assert!(read.contains(&Some((2, Is::Seen))) && read.contains(&Some((1, Is::Old))), "{read:?}");
    let seen: Vec<Aside> = beside(&path).into_iter().filter(|aside| aside.number == 2).collect();
    let stood = all.iter().find(|found| found.aside.as_ref() == Some(&seen[0])).unwrap().stood;
    assert_eq!(sheet.that_said(stood).as_ref(), Some(&seen[0]));
    assert!(sheet.first().is_some());
    until_the_old_ones_go(&mut sheet);
    assert_eq!((dir.join(names[2]).exists(), dir.join(names[3]).exists()), (true, true));
    clear(&dir);
}

fn wait(what: &str, is_so: &dyn Fn() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < Duration::from_secs(10), "{what}: it never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The folder goes, and what was written down about its song.
fn clear_all(dir: &Path, path: &Path) {
    let file = journal::of(path).unwrap();
    let _ = fs::remove_file(&file);
    let _ = fs::remove_file(file.with_extension("patina-lock"));
    clear(dir);
}

/// Somebody opens the song while its file is gone, on a disk that is slow. Whoever has it is still
/// there and puts the new one there, and what they hadn't written yet comes in once.
#[test]
fn who_opens_the_song_between_the_two_steps_leaves_the_file_alone() {
    let (dir, path) = folder("held", "bpm 120\ntrack bass\nC4:1 D4\n");
    let first = House::open(&path, Some("ada")).unwrap();
    let add = |n: usize| {
        let splice = Splice { at: 0, old: String::new(), new: format!("# {n}\n") };
        first.edit(first.news(0).version, &[splice]).unwrap().unwrap();
    };
    let there = path.clone();
    after_every_step(&path, WAYS[WAYS.len() - 1], move |_| {
        if !there.exists() {
            std::thread::sleep(Duration::from_millis(400));
        }
    });
    add(1);
    wait("the instant without a file", &|| !path.exists());
    (add(2), add(3));
    let second = House::open(&path, None).unwrap();
    after_every_step(&path, WAYS[WAYS.len() - 1], |_| {});
    let is_there = |text: &str| fs::read_to_string(&path).is_ok_and(|file| file == text);
    let all = "# 3\n# 2\n# 1\nbpm 120\ntrack bass\nC4:1 D4\n";
    wait("all three in the file", &|| is_there(all));
    // (what came in twice would be there at the next look)
    std::thread::sleep(2 * BLINK);
    assert!(is_there(all), "{:?}", fs::read_to_string(&path));
    for house in [&first, &second] {
        assert_eq!((house.news(0).text.as_str(), house.news(0).aside.len()), (all, 0));
    }
    // (whoever has the file goes last, and leaves nothing beside it)
    (drop(second), drop(first));
    assert_eq!(names(&dir), ["x.song"]);
    clear_all(&dir, &path);
}

/// Somebody saves the whole file again and again, in both ways editors have, while just as many
/// changes come from the window.
#[test]
fn a_save_at_the_very_moment_something_new_is_written_is_not_lost() {
    const MANY: usize = 300;
    let (dir, path) = folder("moment", "bpm 120\ntrack bass\nC4:1 D4\n# the end\n");
    let new = dir.join("new");
    let house = House::open(&path, None).unwrap();
    // (on Windows the file is somebody else's for an instant)
    let read = || super::patiently(|| fs::read_to_string(&path)).unwrap();
    std::thread::scope(|all| {
        all.spawn(|| {
            for n in 0..MANY {
                let splice = Splice { at: 0, old: String::new(), new: format!("# hand {n}\n") };
                house.edit(house.news(0).version, &[splice]).unwrap().unwrap();
                std::thread::sleep(Duration::from_micros(n as u64 * 7919 % 17_000));
            }
        });
        all.spawn(|| {
            for n in 0..MANY {
                let text = read();
                assert!(text.ends_with("# the end\n"), "half a file: {text}");
                let text = text.replace("# the end\n", &format!("# editor {n}\n# the end\n"));
                if n % 2 == 0 {
                    super::patiently(|| fs::write(&path, &text)).unwrap();
                } else {
                    fs::write(&new, text).unwrap();
                    super::patiently(|| fs::rename(&new, &path)).unwrap();
                }
                // (the next save has to know this one: an editor that is faster than a look has
                // it in its own text, but here it reads anew)
                wait("the editor's line", &|| house.news(0).text.contains(&format!("# editor {n}\n")));
                std::thread::sleep(Duration::from_micros(n as u64 * 104_729 % 9_000));
            }
        });
    });
    let news = house.news(0);
    let count = |what: &str| news.text.lines().filter(|line| line.starts_with(what)).count();
    assert_eq!((count("# hand"), count("# editor")), (MANY, MANY), "{}", news.text);
    assert!(news.aside.is_empty());
    wait("all of it in the file", &|| read() == news.text);
    drop(house);
    clear_all(&dir, &path);
}
