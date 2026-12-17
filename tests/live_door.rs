//! The door of a song: who keeps it, who comes in, and who is next when the
//! keeper leaves or is killed.

mod guest;

use guest::Guest;
use patina::hand::Splice;
use patina::live::door::Door;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";
const SHORT: Duration = Duration::from_millis(2);

/// A folder of its own for each test. The door only wants the song's path.
fn song_in(folder: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("patina-door-{folder}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let song = folder.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    song
}

impl Guest {
    fn add(&mut self, text: &str) {
        let end = self.song.text().len();
        let splice = Splice { at: end, old: String::new(), new: text.to_string() };
        self.song.edit(self.song.version(), &[splice]).unwrap();
        self.look();
    }

    fn leave(mut self) {
        self.door.iter().for_each(Door::close);
        self.song.goodbye();
        self.look();
        self.ways.clear();
        self.door.take();
    }
}

/// Everybody looks until it's true, and that must be soon.
fn until(guests: &mut [Guest], what: &str, mut is: impl FnMut(&[Guest]) -> bool) {
    let start = Instant::now();
    loop {
        guests.iter_mut().for_each(Guest::look);
        if is(guests) {
            return;
        }
        if start.elapsed() > Duration::from_secs(20) {
            let diaries: Vec<_> = guests.iter().map(|g| (&g.diary, g.song.text())).collect();
            panic!("{what} took too long: {diaries:#?}");
        }
        std::thread::sleep(SHORT);
    }
}

fn all_say(guests: &[Guest], text: &str) -> bool {
    guests.iter().all(|g| g.song.text() == text)
}

#[test]
fn whoever_is_first_lets_the_others_in() {
    let file = song_in("first");
    let mut guests = vec![Guest::at(&file, "otter")];
    until(&mut guests, "the first one", |g| g[0].song.text() == BASS);
    guests.push(Guest::at(&file, "lark"));
    // the same song by another way
    guests.push(Guest::at(&file.parent().unwrap().join(".").join("x.song"), "crow"));
    until(&mut guests, "coming in", |g| all_say(g, BASS));
    guests[2].add("% crow\n");
    until(&mut guests, "an edit", |g| all_say(g, &format!("{BASS}% crow\n")));
    assert_eq!(guests[0].diary, ["mine", "came", "came"]);
    assert_eq!((&guests[1].diary, &guests[2].diary), (&vec!["came"], &vec!["came"]));
}

#[test]
fn ten_at_once_are_one_company_and_so_are_those_who_stay() {
    let file = song_in("ten");
    let mut guests: Vec<_> = (0..10).map(|i| Guest::at(&file, &format!("n{i}"))).collect();
    until(&mut guests, "ten coming in", |g| all_say(g, BASS));
    let keepers = |guests: &[Guest]| guests.iter().filter(|g| g.diary.contains(&"mine")).count();
    assert_eq!(keepers(&guests), 1);
    let mut lines = BASS.lines().count();
    let same = |guests: &[Guest], lines: usize| {
        let text = guests[0].song.text();
        text.lines().count() == lines && all_say(guests, text)
    };
    loop {
        guests.iter_mut().enumerate().for_each(|(i, g)| g.add(&format!("% {i} of {lines}\n")));
        lines += guests.len();
        until(&mut guests, "what everyone says", |g| same(g, lines));
        // The keeper goes with its last words still in its mouth
        let keeper = guests.iter().position(|g| g.diary.contains(&"mine")).unwrap();
        guests[keeper].add("% good night\n");
        lines += 1;
        guests.remove(keeper).leave();
        if guests.is_empty() {
            break;
        }
        until(&mut guests, "the next keeper", |g| same(g, lines) && keepers(g) == 1);
    }
    // nobody's left, and nothing
    let mut next = vec![Guest::at(&file, "next")];
    until(&mut next, "opening it again", |g| g[0].diary == ["mine"]);
}

#[test]
fn a_newcomer_is_never_next_while_others_have_the_song() {
    let file = song_in("newcomer");
    for round in 0..30 {
        let mut guests = vec![Guest::at(&file, "otter")];
        until(&mut guests, "the first one", |g| g[0].diary == ["mine"]);
        guests.push(Guest::at(&file, "lark"));
        until(&mut guests, "coming in", |g| all_say(g, BASS));
        guests[1].add("% not in the file\n");
        until(&mut guests, "an edit", |g| g[0].song.text() == g[1].song.text());
        // (somebody comes while it's being closed, and somebody just after)
        guests[0].door.iter().for_each(Door::close);
        guests.push(Guest::at(&file, "late"));
        guests.remove(0).leave();
        guests.push(Guest::at(&file, "later"));
        until(&mut guests, "somebody new", |g| all_say(g, &format!("{BASS}% not in the file\n")));
        assert_eq!(guests[1].diary, ["came"], "round {round}");
        assert_eq!(guests[2].diary, ["came"], "round {round}");
        assert_eq!(guests[0].diary, ["came", "gone", "mine", "came", "came"], "round {round}");
    }
}

/// Not a test: another process at the same door. It says what happens, and
/// does it until its stdin ends, or it's killed.
#[test]
fn another_process() {
    let Some(file) = std::env::var_os("PATINA_DOOR_SONG") else { return };
    let (tell, events) = channel();
    std::thread::spawn(move || {
        let _ = io::stdin().read(&mut [0]);
        let _ = tell.send(());
    });
    let mut guests = [Guest::at(Path::new(&file), "process")];
    let mut said = 0;
    while events.try_recv().is_err() {
        guests[0].look();
        guests[0].diary[said..].iter().for_each(|what| println!("<{what}>"));
        said = guests[0].diary.len();
        io::stdout().flush().unwrap();
        std::thread::sleep(SHORT);
    }
    let [guest] = guests;
    guest.leave();
}

struct Process(Child, BufReader<std::process::ChildStdout>);

impl Process {
    fn at(file: &Path) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["another_process", "--exact", "--nocapture"])
            .env("PATINA_DOOR_SONG", file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Self(child, out)
    }

    fn waits_for(&mut self, what: &str) {
        let mut line = String::new();
        while !line.trim_end().ends_with(&format!("<{what}>")) {
            line.clear();
            assert_ne!(self.1.read_line(&mut line).unwrap(), 0, "it ended before {what}");
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn whoever_is_killed_keeps_nobody_out() {
    let file = song_in("killed");
    let mut first = Process::at(&file);
    first.waits_for("mine");
    let mut second = Process::at(&file);
    second.waits_for("came");
    let mut guests = vec![Guest::at(&file, "otter")];
    until(&mut guests, "coming in", |g| all_say(g, BASS));
    // with others there: one of them is next
    first.0.kill().unwrap();
    until(&mut guests, "the first one's end", |g| g[0].diary.contains(&"gone"));
    guests[0].add("% still here\n");
    until(&mut guests, "somebody next", |g| g[0].diary.len() >= 3);
    // with nobody there: what's left behind is in nobody's way
    guests.pop().unwrap().leave();
    second.0.kill().unwrap();
    second.0.wait().unwrap();
    let start = Instant::now();
    let mut next = vec![Guest::at(&file, "next")];
    until(&mut next, "opening it again", |g| g[0].diary == ["mine"]);
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
}
