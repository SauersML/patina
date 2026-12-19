//! A program is stopped after every step on the disk, and started again. In the end all is as if
//! nobody had been stopped: every line that somebody saved is in the song, once, or whoever wrote it
//! has been told in full that it went. And at every moment there is a song in the folder.

use super::super::{house::House, journal};
use super::{Told, YOURS};
use crate::aside::trial::{self, ends, has_ended, WAYS};
use crate::hand::Splice;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";
const SOON: Duration = Duration::from_secs(5);
const WENT: &str = " went, and ";
const NOWHERE: &str = ", and it's nowhere";
/// The old files go after two seconds, and those are steps too.
const LONG: Duration = Duration::from_millis(3500);

/// Whose program is stopped: the one that has the song's file, or lark's, with a file of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stops {
    Songs,
    Larks,
}

/// Where lark is meanwhile.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lark {
    Never,
    Here,
    /// lark leaves right after the stop, and comes back last.
    Away,
}

/// What brings the new text into the file.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    /// ada writes a line in the window.
    Types,
    /// lark saves one more line.
    Saves,
    /// lark saves another tempo.
    Changes,
    /// Somebody saves one more line in the song's own file.
    Edits,
}

/// What an editor saves in the song's file, right after the stop.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Nothing,
    /// What it says now, and one line more.
    More,
    /// What it said at first, with another tempo.
    Tempo,
    /// What it said at first.
    Old,
}

#[derive(Clone, Copy, Debug)]
struct Story {
    stops: Stops,
    lark: Lark,
    does: Does,
    then: Then,
    /// The next program is stopped as well.
    again: bool,
}

/// Somebody at a terminal, over all their programs.
struct Person {
    name: &'static str,
    house: Option<(House, Told<'static>)>,
    said: Vec<String>,
    /// How much had been said when the song last had this line.
    seen: BTreeMap<String, usize>,
}

impl Person {
    fn new(name: &'static str) -> Self {
        Self { name, house: None, said: Vec::new(), seen: BTreeMap::new() }
    }

    fn comes(&mut self, song: &Path) -> Result<(), String> {
        let house = match self.name {
            "lark" => House::join(song, Some(self.name), SOON)?.0,
            _ => House::open(song, Some(self.name))?,
        };
        let told = Told::new(&house.news(0), "x.song", None);
        self.house = Some((house, told));
        self.hears();
        Ok(())
    }

    fn hears(&mut self) {
        if let Some((house, told)) = &mut self.house {
            let news = house.news(told.version);
            let text = news.text.clone();
            self.said.extend(told.tell(news));
            house.shown(told.version);
            self.seen.extend(text.lines().map(|line| (line.to_string(), self.said.len())));
        }
    }

    /// The program leaves.
    fn goes(&mut self) {
        self.hears();
        self.house = None;
    }

    /// The program was stopped, so nobody reads any more what it would have said.
    fn is_stopped(&mut self) {
        self.house = None;
    }

    fn text(&self) -> Option<String> {
        self.house.as_ref().map(|(house, _)| house.news(0).text)
    }

    fn types(&self, after: &str, new: &str) {
        let house = &self.house.as_ref().unwrap().0;
        let news = house.news(0);
        let at = news.text.find(after).unwrap() + after.len();
        house.edit(news.version, &[Splice { at, old: String::new(), new: new.to_string() }]).unwrap().unwrap();
    }

    /// Has it been said, since the song last had it, that this line is there no more, or not yet?
    fn knows(&self, line: &str) -> bool {
        let went = ["was `", "was: ", "set aside", " wrote "];
        let since = self.seen.get(line).copied().unwrap_or(0);
        let says =
            |it: &&String| !it.starts_with(YOURS) && it.contains(line) && went.iter().any(|word| it.contains(word));
        self.said[since..].iter().any(|it| says(&it))
    }

    fn knows_of_both(&self) -> bool {
        self.said.iter().any(|it| it.contains("may be the same one") || it.contains(" stays: "))
    }
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// As an editor saves: a new file in its place.
fn save(path: &Path, text: &str) {
    let new = path.with_extension("new");
    std::fs::write(&new, text).unwrap();
    std::fs::rename(&new, path).unwrap();
}

/// What has been written down about this file.
fn written(path: &Path) -> String {
    text(&journal::of(path).unwrap())
}

/// The folder goes, and what was written down about its files.
fn clear(dir: &Path) {
    for file in ["x.song", "x.lark.song"].map(|name| journal::of(&dir.join(name)).unwrap()) {
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(file.with_extension("patina-lock"));
    }
    trial::clear(dir);
}

/// Is this line whole in any file of the folder, or written down?
fn is_on_the_disk(path: &Path, line: &str) -> bool {
    let mut files = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten();
    written(path).contains(line) || files.any(|file| text(&file.path()).lines().any(|there| there == line))
}

/// What had made way and lies there under a name that everybody sees.
fn moved_aside(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).unwrap().flatten().map(|file| file.file_name().to_string_lossy().into_owned());
    names.filter(|name| name.starts_with("x.was-") && name.ends_with(".song")).collect()
}

/// And what nobody sees. It goes when it has been read for the last time.
fn hidden(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).unwrap().flatten().map(|file| file.file_name().to_string_lossy().into_owned());
    names.filter(|name| name.starts_with(".x.")).collect()
}

/// What is there of the song at the moment of the stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum There {
    Song,
    Was,
    Nothing,
}

struct End {
    there: Vec<There>,
    text: String,
    bad: Vec<String>,
}

/// Nobody is stopped if there is no `last`. None: there aren't as many steps.
fn plays(story: Story, cannot: &'static [u32], last: Option<(usize, usize)>) -> Option<End> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let dir =
        std::env::temp_dir().join(format!("patina-trial-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    let dir: PathBuf = std::fs::canonicalize(dir).unwrap();
    let (song, own) = (dir.join("x.song"), dir.join("x.lark.song"));
    std::fs::write(&song, BASS).unwrap();
    let mut end = End { there: Vec::new(), text: String::new(), bad: Vec::new() };
    let (mut ada, mut lark) = (Person::new("ada"), Person::new("lark"));
    let path = if story.stops == Stops::Larks { &own } else { &song };
    ends(path, &[], usize::MAX);
    ada.comes(&song).unwrap();
    if story.lark != Lark::Never {
        lark.comes(&song).unwrap();
    }
    wait("the first text", || text(path) == BASS && written(path).contains(" came "));
    // (a line can be read before its steps are counted. They'd count as steps of what is saved
    // below, and the stop would come before anybody has read that)
    let mut quiet = (trial::steps(path), Instant::now());
    while quiet.1.elapsed() < Duration::from_millis(200) {
        std::thread::sleep(Duration::from_millis(2));
        let now = trial::steps(path);
        if now != quiet.0 {
            quiet = (now, Instant::now());
        }
    }

    // What somebody has saved, and who it was
    let mut lines: Vec<(&str, &str)> = Vec::new();
    ends(path, cannot, last.map_or(usize::MAX, |last| last.0));
    match story.does {
        Does::Types => {
            ada.types("track bass\n", "# ada\n");
            lines.push(("# ada", "ada"));
        }
        Does::Saves => {
            save(&own, &format!("{BASS}# lark\n"));
            lines.push(("# lark", "lark"));
        }
        Does::Changes => {
            save(&own, &BASS.replace("120", "97"));
            lines.push(("bpm 97", "lark"));
        }
        Does::Edits => {
            save(&song, &format!("{BASS}# editor\n"));
            lines.push(("# editor", "the editor"));
        }
    }
    let is_over = |since: Instant| {
        while !has_ended(path) && since.elapsed() < LONG {
            std::thread::sleep(Duration::from_millis(1));
        }
        has_ended(path)
    };
    let look = |there: &mut Vec<There>| {
        let was = || !moved_aside(&dir).is_empty();
        there.push(if song.exists() {
            There::Song
        } else if was() {
            There::Was
        } else {
            There::Nothing
        });
    };
    let has_ended_now = is_over(Instant::now());
    if last.is_some() && !has_ended_now {
        drop((ada, lark));
        clear(&dir);
        return None;
    }
    look(&mut end.there);
    // (what is typed is on no disk for an instant, and if that program is stopped it's nowhere)
    let is_typed = story.does == Does::Types && story.stops == Stops::Songs;
    if last.is_some() && is_typed && !is_on_the_disk(&song, "# ada") {
        lines.clear();
    }
    let (has, new) = (Some(text(&song)).filter(|text| !text.is_empty()), story.then);
    match new {
        Then::Nothing => {}
        Then::More => {
            save(&song, &format!("{}# more\n", has.unwrap_or(BASS.to_string())));
            lines.push(("# more", "the editor"));
        }
        Then::Tempo => {
            save(&song, &BASS.replace("120", "143"));
            lines.push(("bpm 143", "the editor"));
        }
        Then::Old => save(&song, BASS),
    }
    let mut stopped = last.is_some();
    if last.is_some_and(|last| last.1 > 0) {
        // (whoever is there now has the file, or comes for it)
        ends(path, cannot, last.unwrap().1);
        restart(story, &song, &mut ada, &mut lark);
        if !is_over(Instant::now()) {
            drop((ada, lark));
            clear(&dir);
            return None;
        }
        look(&mut end.there);
        lark.is_stopped();
        ada.is_stopped();
        stopped = true;
    }
    if stopped {
        restart(story, &song, &mut ada, &mut lark);
    } else if story.lark == Lark::Away {
        lark.goes();
        let _ = comes_later(&song, &mut lark);
    }
    if end.there.contains(&There::Nothing) {
        end.bad.push("for an instant nothing is there of the song".to_string());
    }
    if ada.house.is_none() || story.lark != Lark::Never && lark.house.is_none() {
        end.bad.push("somebody can't come back".to_string());
    } else {
        ada.types("track bass\n", "# later\n");
        lines.push(("# later", "ada"));
    }

    let since = Instant::now();
    let mut good_since: Option<Instant> = None;
    while end.bad.is_empty() {
        [&mut ada, &mut lark].into_iter().for_each(Person::hears);
        end.text = text(&song);
        let bad = faults(&end.text, &lines, &[&ada, &lark]);
        let waits = hidden(&dir);
        if !bad.is_empty() || !waits.is_empty() {
            good_since = None;
        } else if good_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(400) {
            break;
        }
        if since.elapsed() > Duration::from_secs(12) {
            end.bad = bad;
            for it in &mut end.bad {
                let Some((line, _)) = it.split_once(WENT) else { continue };
                if !is_on_the_disk(&song, line) && ![&song, &own].iter().any(|file| journal::has_had(file, line)) {
                    *it += NOWHERE;
                }
            }
            end.bad.extend((!waits.is_empty()).then(|| format!("these still lie there: {waits:?}")));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // Everybody leaves, and somebody else opens it: it's still the same
    [&mut ada, &mut lark].into_iter().for_each(Person::goes);
    if end.bad.is_empty() {
        let mut robin = Person::new("robin");
        if let Err(why) = robin.comes(&song) {
            end.bad.push(format!("the next one can't open it: {why}"));
        }
        std::thread::sleep(Duration::from_millis(100));
        let now = robin.text().unwrap_or_default();
        if [&now, &text(&song)] != [&end.text; 2] {
            end.bad.push(format!("the next one finds {now:?}, and it was {:?}", end.text));
        }
        robin.goes();
        let left = [moved_aside(&dir), hidden(&dir)].concat();
        if !left.is_empty() {
            end.bad.push(format!("these still lie there: {left:?}"));
        }
    }
    if !end.bad.is_empty() {
        let said = [&ada, &lark].map(|who| format!("{} was told {:?}", who.name, who.said));
        end.bad.push(format!("the song says {:?}; {}", end.text, said.join("; ")));
    }
    clear(&dir);
    Some(end)
}

/// Whoever was stopped comes back, and lark too if lark was away.
fn restart(story: Story, song: &Path, ada: &mut Person, lark: &mut Person) {
    if story.stops == Stops::Larks {
        lark.is_stopped();
    } else {
        if story.lark == Lark::Away {
            lark.goes();
        }
        ada.is_stopped();
    }
    if ada.house.is_none() {
        let _ = ada.comes(song);
    }
    if story.lark == Lark::Away {
        let _ = comes_later(song, lark);
    } else if story.lark == Lark::Here && lark.house.is_none() {
        let _ = lark.comes(song);
    }
}

/// lark comes back once the others have read everything that lay there.
fn comes_later(song: &Path, lark: &mut Person) -> Result<(), String> {
    let since = Instant::now();
    std::thread::sleep(Duration::from_millis(300));
    while !hidden(song.parent().unwrap()).is_empty() && since.elapsed() < LONG {
        std::thread::sleep(Duration::from_millis(5));
    }
    lark.comes(song)
}

/// What isn't as it should be.
fn faults(text: &str, lines: &[(&str, &str)], people: &[&Person]) -> Vec<String> {
    let mut bad = Vec::new();
    let count = |line: &str| text.lines().filter(|there| *there == line).count();
    for (line, who) in lines {
        // (who saves in the song's own file has no name, so everybody is told)
        let of_them = |person: &&&Person| person.name == *who || *who == "the editor" && person.house.is_some();
        match count(line) {
            1 => {}
            0 if people.iter().filter(of_them).all(|person| person.knows(line)) => {}
            0 => bad.push(format!("{line}{WENT}{who} wasn't told")),
            n => bad.push(format!("{line} is there {n} times")),
        }
    }
    let tempi = text.lines().filter(|line| line.starts_with("bpm ")).count();
    if tempi == 0 || tempi > 1 && !people.iter().any(|person| person.knows_of_both()) {
        bad.push(format!("{tempi} tempi, and nobody was told"));
    }
    for line in ["track bass", "C4:1 D4"].iter().filter(|line| count(line) != 1) {
        bad.push(format!("{line} is there {} times", count(line)));
    }
    let is_known = |line: &&str| BASS.contains(line) || lines.iter().any(|(known, _)| known == line);
    bad.extend(text.lines().filter(|line| !is_known(line)).map(|line| format!("nobody wrote {line:?}")));
    let elsewhere = people.iter().filter(|person| person.text().is_some_and(|theirs| theirs != text));
    bad.extend(elsewhere.map(|person| format!("{} has another text", person.name)));
    bad
}

/// What docs/live.md says in two sentences, and which one didn't hold here: what somebody saved lies
/// in its file or is written down, and if it goes later whoever wrote it is told.
fn broken(bad: &str) -> &'static str {
    match (bad.contains(NOWHERE), bad.contains(WENT)) {
        (true, _) => "the first",
        (_, true) => "the second",
        _ => "neither",
    }
}

fn wait(what: &str, is_so: impl Fn() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < Duration::from_secs(15), "{what}: it never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// All of these that can be told.
fn stories(again: bool) -> Vec<Story> {
    let mut all = Vec::new();
    for stops in [Stops::Songs, Stops::Larks] {
        for lark in [Lark::Never, Lark::Here, Lark::Away] {
            for does in [Does::Types, Does::Saves, Does::Changes, Does::Edits] {
                for then in [Then::Nothing, Then::More, Then::Tempo, Then::Old] {
                    let is_larks = stops == Stops::Larks || matches!(does, Does::Saves | Does::Changes);
                    // (if lark's program is stopped lark comes back, so away is the same as here)
                    let is_twice = stops == Stops::Larks && lark == Lark::Away;
                    if is_larks && lark == Lark::Never || is_twice {
                        continue;
                    }
                    all.push(Story { stops, lark, does, then, again });
                }
            }
        }
    }
    all
}

fn try_all(stories: Vec<Story>) {
    let all: Vec<_> = stories.iter().flat_map(|story| WAYS.map(|cannot| (*story, cannot))).collect();
    let rows = all.len();
    let (all, bad, there) = (Mutex::new(all), Mutex::new(Vec::new()), Mutex::new(BTreeMap::new()));
    let [tried, other] = [0, 0].map(AtomicUsize::new);
    let is_tried = |story: Story, cannot, last: Option<(usize, usize)>, as_it_was: Option<&str>| {
        let end = plays(story, cannot, last)?;
        end.there.iter().for_each(|it| *there.lock().unwrap().entry(*it).or_insert(0) += 1);
        let is_other = as_it_was.is_some_and(|text| text != end.text);
        other.fetch_add(is_other as usize, Relaxed);
        tried.fetch_add(1, Relaxed);
        if !end.bad.is_empty() {
            let what =
                format!("{story:?}, a disk without {cannot:?}, stopped after {last:?}: {}", end.bad.join("; "));
            bad.lock().unwrap().push(what);
        }
        Some(end.text)
    };
    std::thread::scope(|scope| {
        for _ in 0..32 {
            scope.spawn(|| loop {
                let Some((story, cannot)) = all.lock().unwrap().pop() else { return };
                let as_it_was = is_tried(story, cannot, None, None);
                for last in 1.. {
                    let mut steps = 0;
                    for then in if story.again { 1..usize::MAX } else { 0..1 } {
                        if is_tried(story, cannot, Some((last, then)), as_it_was.as_deref()).is_none() {
                            break;
                        }
                        steps += 1;
                    }
                    if steps == 0 {
                        break;
                    }
                }
            });
        }
    });
    let (mut bad, tried) = (bad.into_inner().unwrap(), tried.into_inner());
    bad.sort();
    let kinds = [
        WENT,
        " times",
        " tempi",
        "can't",
        "the next one finds",
        "another text",
        "nobody wrote",
        "still lie there",
        "for an instant",
    ];
    let kinds = kinds.map(|kind| format!("{} {:?}", bad.iter().filter(|it| it.contains(kind)).count(), kind.trim()));
    println!("{tried} ends in {rows} rows, {} of them bad: {}", bad.len(), kinds.join(", "));
    let count = |which| bad.iter().filter(|it| broken(it) == which).count();
    println!("  which sentence broke: {:?}", ["the first", "the second", "neither"].map(|it| (it, count(it))));
    bad.iter().for_each(|it| println!("  {}: {}", broken(it), it.chars().take(240).collect::<String>()));
    println!("  what ends in the folder at a stop: {:?}", there.into_inner().unwrap());
    println!("  {} ends in another text than without a stop", other.into_inner());
    assert!(tried > 4 * rows, "only {tried} ends in {rows} rows");
    // (some of all of them, from the first to the last)
    let some: Vec<String> =
        bad.iter().step_by(bad.len() / 60 + 1).map(|it| it.chars().take(1200).collect()).collect();
    assert!(bad.is_empty(), "{} of {tried}, some of them:\n{}", bad.len(), some.join("\n"));
}

#[test]
#[ignore = "takes minutes"]
fn who_is_stopped_after_any_step_finds_everything_or_is_told() {
    try_all(stories(false));
}

/// The next program is stopped too, wherever that may be.
#[test]
#[ignore = "takes minutes"]
fn who_is_stopped_twice_finds_everything_or_is_told() {
    let all = stories(true).into_iter().filter(|story| story.then != Then::Old && story.lark != Lark::Away);
    try_all(all.collect());
}
