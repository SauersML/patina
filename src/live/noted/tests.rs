//! Somebody's program is stopped at every step in which their file gets a new text, or in which
//! it hears what they have saved. And notes that aren't whole.

use super::super::{house::House, left::take, Aside};
use super::super::sheet::tests::{clear, ends, has_ended, hold_every_step, is_late, late, stop, stopped, WAYS};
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
    changes(house, after, "", line);
}

/// Behind this somebody makes the one of the other.
fn changes(house: &House, after: &str, old: &str, new: &str) {
    let news = house.news(0);
    let at = news.text.find(after).unwrap() + after.len();
    house.edit(news.version, &[Splice { at, old: old.to_string(), new: new.to_string() }]).unwrap().unwrap();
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

/// Somebody saves a text in a file: as a new file in its place, or in the same one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Saves {
    Not,
    Anew,
    There,
}

fn save(path: &Path, text: &str, how: Saves) {
    match how {
        Saves::Not => {}
        Saves::Anew => {
            let new = path.with_extension("new");
            std::fs::write(&new, text).unwrap();
            std::fs::rename(&new, path).unwrap();
        }
        Saves::There => std::fs::write(path, text).unwrap(),
    }
}

/// When a program ends: while its file gets a new text, while it takes over the file of one that
/// was killed before, or while the song's own file gets one. Then somebody else is there who goes
/// on, or nobody.
#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    New,
    Back,
    Song,
    Alone,
}

/// The program ends after so many steps on the disk. Before that somebody has saved a line in the
/// file, just after the new text had begun to come. After it they save one more, or change the
/// `same` line as ada has just changed. The next program finds it all, once. Or if somebody has saved
/// over what ada did alone, that lies beside the song and is said, and one command puts it back.
/// Gives back whether it was so, or None if the program hadn't as many steps to do.
fn ends_there(
    when: When,
    cannot: &'static [u32],
    last: usize,
    (saves, same): ([Saves; 2], bool),
) -> Result<Option<bool>, String> {
    let what = format!("{when:?}, a disk without {cannot:?}, step {last}, {saves:?}, the same line: {same}");
    // (one for each: what a song said in a folder is remembered)
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = folder(&format!("ends-{}", COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let song = dir.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let window = House::open(&song, Some("ada")).unwrap();
    let is_own = matches!(when, When::New | When::Back);
    let mut other = (when != When::Alone).then(|| {
        let name = if is_own { "crow" } else { "robin" };
        if is_own {
            return House::join(&song, Some(name), SOON).unwrap().0;
        }
        House::open(&song, Some(name)).unwrap()
    });
    let path = if is_own { dir.join("x.crow.song") } else { song.clone() };
    wait("the file and its note", || text(&path) == BASS && !find(&path).is_empty());
    let (mut lines, mut read) = (vec!["# later\n"], BASS.to_string());
    if when == When::Back {
        stop(&path, "somebody has saved");
        read += "# first\n";
        lines.push("# first\n");
        save(&path, &read, Saves::There);
        wait("the save", || stopped(&path));
        drop(other.take());
    }
    let early = (saves[0] != Saves::Not).then(|| {
        read += "# early\n";
        lines.push("# early\n");
        let (path, read) = (path.clone(), read.clone());
        (1, Box::new(move || save(&path, &read, saves[0])) as Box<dyn FnOnce() + Send>)
    });
    ends(&path, cannot, last, early);
    // (what ada does alone is on no disk yet when the new file has only just been opened)
    let is_there = when != When::Alone || last > 1;
    if same {
        changes(&window, "bpm ", "120", "97");
    } else {
        says(&window, "track bass\n", "# ada\n");
        lines.extend(is_there.then_some("# ada\n"));
    }
    if when == When::Back {
        other = House::join(&song, Some("crow"), SOON).ok().map(|(house, _)| house);
    }
    let since = Instant::now();
    while !has_ended(&path) {
        // (the old ones go after two seconds, and those are steps too)
        if since.elapsed() > Duration::from_millis(3500) {
            drop((other, window));
            clear(&dir);
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    // (they have the file open: if there is none just now they go on from what they had read)
    let had = Some(text(&path)).filter(|text| !text.is_empty()).unwrap_or(read);
    let mut has = had.clone() + "# more\n";
    if same {
        has = had.replace("bpm 120", "bpm 143").replace("bpm 97", "bpm 143");
    }
    save(&path, &has, saves[1]);
    lines.extend((saves[1] != Saves::Not && !same).then_some("# more\n"));
    // (the song's own file goes with ada's program, and then robin has it, who was there or comes)
    let window = if is_own {
        drop(other.take());
        other = Some(House::join(&song, Some("crow"), SOON).map_err(|why| format!("{what}: {why}"))?.0);
        window
    } else {
        drop(window);
        other.take().map_or_else(|| House::open(&song, Some("robin")), Ok).unwrap()
    };
    says(&window, "track bass\n", "# later\n");
    let houses: Vec<&House> = other.iter().chain([&window]).collect();
    // (what ada wrote alone may lie beside the song, with a name, if the note hadn't got it yet. Of
    // two that change the same line one may be set aside, for whoever wrote it to see)
    let before = ["x.before.song", "x.before-2.song"].map(|name| dir.join(name));
    let named = || before.iter().filter(|_| when == When::Alone).map(|file| text(file)).collect::<String>();
    // (all of a save, for it goes in whole or not at all)
    let puts = |it: Aside| it.puts.into_iter().map(|put| put.new).chain(it.lost).chain([it.wanted, "\n".to_string()]);
    let aside = || houses.iter().flat_map(|house| house.news(0).aside).flat_map(puts).collect::<String>();
    let is_somewhere = |text: &str, tempo: &str| {
        let was_read = tempo == "97" && had.contains("bpm 97") && saves[1] != Saves::Not;
        was_read || tempo == "97" && !is_there || [text, &named(), &aside()].iter().any(|there| there.contains(tempo))
    };
    let is_whole = |text: &str| {
        let (count, named) = (|line: &&&str| text.matches(**line).count(), named());
        let there: Vec<_> = lines.iter().filter(|line| count(line) == 1).collect();
        let long = BASS.len() + there.iter().map(|line| line.len()).sum::<usize>();
        // (and if nobody can tell which of the two came first, both of them stand there)
        let is_long = if same { text.lines().count() <= 4 + lines.len() } else { text.len() == long };
        let both = !same || is_somewhere(text, "97") && (saves[1] == Saves::Not || is_somewhere(text, "143"));
        let is_aside = |line: &str| same && aside().contains(line.trim_end());
        is_long && both && lines.iter().all(|line| there.contains(&line) || named.contains(line) || is_aside(line))
    };
    let all = || houses.iter().map(|house| house.news(0).text).chain([text(&path), text(&song)]).collect::<Vec<_>>();
    let is_one = |all: &[String]| all.iter().all(|text| is_whole(text) && *text == all[0]);
    let since = Instant::now();
    while !is_one(&all()) {
        if since.elapsed() > Duration::from_secs(10) {
            let left: Vec<_> = houses.iter().map(|house| house.news(0).left).collect();
            let all = (all(), aside());
            return Err(format!("{what}: the file said {has:?}, and then {all:?}, {left:?}"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let left: Vec<_> = houses.iter().filter_map(|house| house.news(0).left).collect();
    if left.is_empty() != named().is_empty() {
        return Err(format!("{what}: all is there, and {left:?} is said, with {:?} beside it", named()));
    }
    drop((other, window));
    let lacks = |file: &PathBuf| {
        let (song, file) = (text(&song), text(file));
        let has = |line: &str| song.lines().any(|there| there.strip_prefix("# ").unwrap_or(there) == line || there == line);
        !file.lines().all(has)
    };
    let waits = before.iter().any(lacks);
    if waits && saves == [Saves::Not; 2] {
        return Err(format!("{what}: nobody has saved, and still {:?} isn't in the song", named()));
    }
    for file in before.iter().filter(|file| file.exists()) {
        let said = take(&song, file);
        let is_once = same || lines.iter().all(|line| text(&song).matches(*line).count() == 1);
        if said.is_err() || lacks(file) || file.exists() || !is_once {
            return Err(format!("{what}: {said:?}, and then {:?}", text(&song)));
        }
    }
    clear(&dir);
    Ok(Some(waits))
}

/// Every step on the disk may be a program's last, on every kind of disk, and somebody may save
/// before that and after.
#[test]
#[ignore = "takes minutes"]
fn who_ends_after_any_step_on_the_disk_loses_nothing() {
    let (not, anew, there) = (Saves::Not, Saves::Anew, Saves::There);
    let saves = [[not, not], [anew, not], [not, anew], [not, there], [there, there]].map(|saves| (saves, false));
    let same = [[not, anew], [not, there], [anew, anew]].map(|saves| (saves, true));
    end_everywhere(&[When::New, When::Back, When::Song, When::Alone], &[&saves[..], &same].concat());
}

/// The same where the most can happen.
#[test]
fn who_ends_while_their_file_changes_loses_nothing() {
    end_everywhere(&[When::New], &[([Saves::There; 2], false), ([Saves::Not, Saves::Anew], true)]);
}

fn end_everywhere(when: &[When], saves: &[([Saves; 2], bool)]) {
    let mut all = Vec::new();
    for when in when {
        for cannot in WAYS {
            all.extend(saves.iter().map(|saves| (*when, cannot, *saves)));
        }
    }
    let count = all.len();
    let (all, bad) = (std::sync::Mutex::new(all), std::sync::Mutex::new(Vec::new()));
    let [tried, waiting] = [0, 0].map(std::sync::atomic::AtomicUsize::new);
    std::thread::scope(|scope| {
        for _ in 0..32 {
            scope.spawn(|| loop {
                let Some((when, cannot, saves)) = all.lock().unwrap().pop() else { return };
                for last in 1.. {
                    match ends_there(when, cannot, last, saves) {
                        Ok(Some(waits)) => _ = waiting.fetch_add(waits as usize, std::sync::atomic::Ordering::Relaxed),
                        Ok(None) => break,
                        Err(why) => bad.lock().unwrap().push(why),
                    }
                    tried.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            });
        }
    });
    let (mut bad, tried, waiting) = (bad.into_inner().unwrap(), tried.into_inner(), waiting.into_inner());
    bad.sort();
    println!("{tried} ends in {count} rows, {} of them bad, {waiting} said, waiting for a decision", bad.len());
    assert!(tried > 5 * count, "only {tried} ends in {count} rows");
    assert!(bad.is_empty(), "{} of {tried}:\n{}", bad.len(), bad.join("\n"));
}

/// ada's program is killed as the song's file is about to go, and a network drive does that only
/// once robin has the file, or ada again. The song has a file all the same, and all is in it.
#[test]
fn the_song_has_a_file_also_if_its_old_one_goes_late() {
    for when in ["before it was looked for", "after that"] {
        for name in ["robin", "ada"] {
            let (dir, what) = (folder("late"), format!("{when}, {name}"));
            let song = dir.join("x.song");
            std::fs::write(&song, BASS).unwrap();
            let ada = House::open(&song, Some("ada")).unwrap();
            let robin = (name == "robin").then(|| House::open(&song, Some(name)).unwrap());
            wait("the note", || !find(&song).is_empty());
            ends(&song, WAYS[WAYS.len() - 1], usize::MAX, None);
            late(&song, when);
            says(&ada, "track bass\n", "# ada\n");
            wait("the kill", || is_late(&song)[0]);
            if let Some(robin) = &robin {
                wait("ada's line", || robin.news(0).text.contains("# ada\n"));
            }
            drop(ada);
            let next = robin.unwrap_or_else(|| House::open(&song, Some(name)).unwrap());
            wait("the old file goes", || is_late(&song)[1]);
            says(&next, "bpm 120\n", "# later\n");
            let whole = "bpm 120\n# later\ntrack bass\n# ada\nC4:1 D4\n";
            let since = Instant::now();
            while [next.news(0).text, text(&song)] != [whole, whole] {
                let says = [next.news(0).text, text(&song)];
                assert!(since.elapsed() < Duration::from_secs(15), "{what}: {says:?}, {:?}", next.news(0).left);
                std::thread::sleep(Duration::from_millis(5));
            }
            wait("no trouble", || next.trouble().is_none());
            std::thread::sleep(Duration::from_millis(2500));
            drop(next);
            assert_eq!(text(&song), whole, "{what}");
            let mut left = std::fs::read_dir(&dir).unwrap().map(|file| file.unwrap().path());
            assert!(!left.any(|file| file.extension().is_some_and(|end| end == "was")), "{what}: an old one stays");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}

/// Somebody moves the song's file away while ada has it open. ada goes on, and leaves. What was said
/// since is in the song's file.
#[test]
fn what_is_said_without_a_file_is_in_one_at_the_end() {
    let dir = folder("moved");
    let (song, away) = (dir.join("x.song"), dir.join("away"));
    std::fs::write(&song, BASS).unwrap();
    let ada = House::open(&song, Some("ada")).unwrap();
    wait("the note", || !find(&song).is_empty());
    std::fs::rename(&song, &away).unwrap();
    says(&ada, "track bass\n", "# ada\n");
    wait("word that the file is gone", || ada.trouble().is_some());
    drop(ada);
    assert_eq!([text(&song), text(&away)], [BASS.replace("C4", "# ada\nC4"), BASS.to_string()]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// It's moved just after ada has said the last line. Whoever opens the song then gets that too.
#[test]
fn a_song_that_was_moved_comes_back_with_its_last_line() {
    let dir = folder("moved-last");
    let song = dir.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let ada = House::open(&song, Some("ada")).unwrap();
    wait("the note", || !find(&song).is_empty());
    says(&ada, "track bass\n", "# ada\n");
    let whole = BASS.replace("C4", "# ada\nC4");
    wait("the line", || text(&song) == whole);
    std::fs::rename(&song, dir.join("away")).unwrap();
    drop(ada);
    assert!(!song.exists(), "it's theirs");
    let next = House::open(&song, Some("ada")).unwrap();
    wait("the song", || next.news(0).text == whole && text(&song) == whole);
    drop(next);
    std::fs::remove_dir_all(&dir).unwrap();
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
