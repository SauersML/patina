//! A song and real programs. Several `patina join` have it open, each with a
//! file of its own, and all those files are saved at random: in place, or as a
//! new file put where the old one was. Programs are killed in the middle, the
//! first of them leaves, and the cable to another machine is cut and mended. In
//! the end every file says the same, and every change stands, was built on, or
//! is set aside: in the song, or in a file that a program has named. What lies in
//! a file that nobody was told of is lost.
//!
//! With several of them it has to be asked for, and takes seconds:
//! `cargo test --test live_processes -- --ignored`.
//! For more, set `LIVE_STEPS=3000 LIVE_SEED=7` before it.

mod guest;

use guest::Guest;
use patina::live::house::House;
use patina::live::hash;
use patina::rng::{seed, Rng};
use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";

fn number(variable: &str, or: usize) -> usize {
    std::env::var(variable).map_or(or, |n| n.parse().unwrap())
}

/// Folders that are gone after the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("patina-processes-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// On Windows a file can't be opened in the moment it is replaced.
fn patiently<T>(what: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let start = Instant::now();
    loop {
        match what() {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(1));
            }
            done => return done,
        }
    }
}

fn read(file: &Path) -> Option<String> {
    patiently(|| std::fs::read_to_string(file)).ok()
}

/// What a program has said so far, and when each line of it came.
#[derive(Default)]
struct Said {
    text: String,
    when: Vec<Instant>,
}

impl std::ops::Deref for Said {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

/// One `patina join`.
struct Program {
    child: Child,
    said: Arc<Mutex<Said>>,
}

impl Program {
    fn start(song: &Path, how: &[&str]) -> (Self, Option<(ChildStdin, ChildStdout)>) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_patina"))
            .arg("join")
            .arg(song)
            .args(how)
            .env("PATINA_STATE", song.with_file_name("state"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let said = Arc::new(Mutex::new(Said::default()));
        let keep = |from: Box<dyn Read + Send>| {
            let said = Arc::clone(&said);
            std::thread::spawn(move || {
                for line in BufReader::new(from).lines().map_while(Result::ok) {
                    let mut said = said.lock().unwrap();
                    said.text += &line;
                    said.text.push('\n');
                    said.when.push(Instant::now());
                }
            });
        };
        keep(Box::new(child.stderr.take().unwrap()));
        let cable = if how.contains(&"--pipe") {
            child.stdin.take().zip(child.stdout.take())
        } else {
            keep(Box::new(child.stdout.take().unwrap()));
            None
        };
        (Self { child, said }, cable)
    }

    /// Its file is its own by now, and not one that somebody left there.
    fn is_ready(&self) -> bool {
        self.said.lock().unwrap().contains("You are ")
    }

    fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    /// Ctrl-C. (On Windows no program can press it for just one other.)
    fn leaves(&mut self) {
        if cfg!(windows) {
            return self.kill();
        }
        let pid = self.child.id().to_string();
        assert!(Command::new("kill").args(["-INT", &pid]).status().unwrap().success());
        let start = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(10), "it doesn't leave: {}", self.said.lock().unwrap().text);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Who has the song open, or had it.
struct Person {
    name: &'static str,
    song: PathBuf,
    /// Its own file, or the song's.
    file: PathBuf,
    program: Option<Program>,
}

/// One change that somebody saved.
#[derive(Debug)]
struct Save {
    who: &'static str,
    gone: Option<String>,
    new: Option<String>,
    at: Instant,
    /// When they had read the text that they changed.
    read: Instant,
}

/// Cut by killing the programs at both ends.
struct Cable([Program; 2]);

struct Table {
    people: Vec<Person>,
    ends: [PathBuf; 2],
    cable: Option<Cable>,
    saves: Vec<Save>,
    watcher: Guest,
    rng: Rng,
    /// Who went last, when, and how long that took.
    went: String,
    /// Everyone who was killed or left, and when.
    kills: Vec<(&'static str, Instant)>,
    /// What the song's file was and what lay beside it, right after somebody was killed and a
    /// second later. (A network drive may show the last step of the dead only then.)
    beside: Arc<Mutex<Vec<(Instant, String)>>>,
    /// Every program, also those that are gone: whose it was, when it came, what it has said.
    said: Vec<(&'static str, Instant, Arc<Mutex<Said>>)>,
    when: Instant,
}

impl Table {
    fn below(&mut self, n: usize) -> usize {
        (self.rng.next_u32() >> 8) as usize % n
    }

    fn sit(&mut self, i: usize) {
        let person = &mut self.people[i];
        let program = Program::start(&person.song, &["--as", person.name]).0;
        self.said.push((person.name, Instant::now(), Arc::clone(&program.said)));
        person.program = Some(program);
    }

    fn kill(&mut self, i: usize) {
        self.people[i].program.take().unwrap().kill();
        let name = self.people[i].name;
        let (song, found) = (self.people[i].song.clone(), Arc::clone(&self.beside));
        // (the round doesn't wait for it: on a slow disk that would take a while)
        std::thread::spawn(move || {
            for wait in [0, 1] {
                std::thread::sleep(Duration::from_secs(wait));
                let it = (Instant::now(), beside(&song));
                found.lock().unwrap().push(it);
            }
        });
        (self.went, self.when) = (format!("{name} was killed"), Instant::now());
        self.kills.push((name, Instant::now()));
    }

    /// The files beside the song that are nobody's any more, and what they say.
    fn left(&self) -> Vec<(String, String)> {
        let files = |song: &PathBuf| std::fs::read_dir(song.parent().unwrap()).unwrap();
        let paths = self.ends.iter().flat_map(files).map(|file| file.unwrap().path());
        let left = |name: &str| [".before", ".tmp", ".was"].iter().any(|what| name.contains(what));
        let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().to_string();
        paths.filter(|path| left(&name(path))).filter_map(|path| Some((name(&path), read(&path)?))).collect()
    }

    /// Has a program named this file? Whoever has just come may need a moment for it, from `start`.
    fn is_told(&self, file: &str, start: Instant) -> bool {
        let is_it = |word: &str| word.trim_end_matches(['.', ',', ':', ';']) == file;
        loop {
            if self.said.iter().any(|(_, _, said)| said.lock().unwrap().split_whitespace().any(is_it)) {
                return true;
            }
            if start.elapsed() > Duration::from_secs(3) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn plug_in(&mut self) {
        let [(a, a_pipe), (b, b_pipe)] = [0, 1].map(|end| Program::start(&self.ends[end], &["--pipe"]));
        let ((mut to_a, mut from_a), (mut to_b, mut from_b)) = (a_pipe.unwrap(), b_pipe.unwrap());
        let carry = |from: &mut dyn Read, to: &mut dyn Write| {
            let mut piece = [0; 4096];
            while let Ok(n @ 1..) = from.read(&mut piece) {
                if to.write_all(&piece[..n]).and_then(|()| to.flush()).is_err() {
                    break;
                }
            }
        };
        std::thread::spawn(move || carry(&mut from_a, &mut to_b));
        std::thread::spawn(move || carry(&mut from_b, &mut to_a));
        self.said.extend([&a, &b].map(|end| ("cable", Instant::now(), Arc::clone(&end.said))));
        self.cable = Some(Cable([a, b]));
    }

    fn cut(&mut self) {
        self.cable.take().into_iter().for_each(|mut cable| cable.0.iter_mut().for_each(Program::kill));
    }

    fn rest(&mut self, ms: usize) {
        let until = Instant::now() + Duration::from_millis(ms as u64);
        while Instant::now() < until {
            self.watcher.look();
            let is_ours = self.watcher.diary.contains(&"mine");
            assert!(!is_ours, "{}, and {:?} later nobody was next", self.went, self.when.elapsed());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Somebody changes a line of their file, or adds one, as an editor does.
    fn save(&mut self, i: usize) {
        if self.people[i].program.as_ref().is_some_and(|program| !program.is_ready()) {
            return;
        }
        if let Some(text) = read(&self.people[i].file) {
            self.write(i, &text, Instant::now());
        }
    }

    /// They change one line in what they read then, and save that. Gives what they saved.
    fn write(&mut self, i: usize, text: &str, read: Instant) -> String {
        let file = self.people[i].file.clone();
        let mut lines: Vec<&str> = text.lines().collect();
        let marks: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].starts_with("# w")).collect();
        let new = format!("# w{:05}", self.saves.len());
        let who = self.people[i].name;
        let mut save = Save { who, gone: None, new: Some(new.clone()), at: Instant::now(), read };
        if marks.len() > 6 && self.below(3) > 0 {
            let at = marks[self.below(marks.len())];
            save.gone = Some(lines[at].to_string());
            if self.below(3) == 0 {
                lines.remove(at);
                save.new = None;
            } else {
                lines[at] = &new;
            }
        } else {
            let at = self.below(lines.len() + 1);
            lines.insert(at, &new);
        }
        let text = lines.join("\n") + "\n";
        self.put(&file, &text);
        self.saves.push(save);
        text
    }

    /// In place, or as a new file where the old one was.
    fn put(&mut self, file: &Path, text: &str) {
        if self.below(2) == 0 {
            patiently(|| std::fs::write(file, text)).unwrap();
        } else {
            let beside = file.with_extension("new");
            std::fs::write(&beside, text).unwrap();
            patiently(|| std::fs::rename(&beside, file)).unwrap();
        }
    }

    /// Somebody adds a line: at the end, below the last one of their own, or anywhere, as the
    /// round has it. If their program runs, nobody goes on before the song on their side has it,
    /// and everyone's file there.
    fn add(&mut self, i: usize) {
        let file = self.people[i].file.clone();
        let text = read(&file).unwrap();
        let new = format!("# w{:05}", self.saves.len());
        let mut lines: Vec<&str> = text.lines().collect();
        let who = self.people[i].name;
        let is_own = |line: &&str| self.saves.iter().any(|save| save.who == who && save.new.as_deref() == Some(*line));
        let at = match number("LIVE_SEED", 1) % 3 {
            0 => lines.len(),
            1 => lines.iter().rposition(is_own).map_or(lines.len(), |last| last + 1),
            _ => self.below(lines.len() + 1),
        };
        lines.insert(at, &new);
        let now = Instant::now();
        self.put(&file, &(lines.join("\n") + "\n"));
        self.saves.push(Save { who, gone: None, new: Some(new.clone()), at: now, read: now });
        self.until_all_have(i, |text| text.lines().any(|line| line == new));
    }

    /// Somebody takes a line out, and nobody goes on before it's gone on their side.
    fn take_out(&mut self, i: usize, line: &str) {
        let file = self.people[i].file.clone();
        let text = read(&file).unwrap();
        let less: Vec<&str> = text.lines().filter(|there| *there != line).collect();
        let now = Instant::now();
        self.put(&file, &(less.join("\n") + "\n"));
        self.saves.push(Save { who: self.people[i].name, gone: Some(line.into()), new: None, at: now, read: now });
        self.until_all_have(i, |text| text.lines().all(|there| there != line));
    }

    /// If their program runs: until the song on their side is so, and everyone's file there.
    fn until_all_have(&mut self, i: usize, it: impl Fn(&str) -> bool) {
        let (start, song) = (Instant::now(), self.people[i].song.clone());
        let has = |file: &Path| read(file).is_some_and(|text| it(&text));
        let runs = |person: &&Person| person.song == song && person.program.is_some();
        while self.people[i].program.is_some() {
            self.rest(2);
            if has(&song) && self.people.iter().filter(runs).all(|person| has(&person.file)) {
                break;
            }
            if start.elapsed() > Duration::from_secs(20) {
                let said = self.people[i].program.as_ref().map(|program| program.said.lock().unwrap().text.clone());
                let (last, text) = (self.saves.last(), read(&song));
                panic!("{last:?} never came to everyone on that side. The song: {text:?}. They were told: {said:?}");
            }
        }
    }

    /// The round is over. Whoever was killed right after a save has left a file that their next
    /// program may look at only seconds later, so what comes then is late and not lost.
    fn settle_at_last(&mut self) -> String {
        let before = self.settle();
        let start = Instant::now();
        // (a hidden one is a file that gave its place, and somebody still has to read it)
        let hidden = |table: &Self| table.left().iter().filter(|(name, _)| name.starts_with('.')).count();
        while hidden(self) > 0 && start.elapsed() < Duration::from_secs(20) {
            self.rest(50);
        }
        let quiet = Duration::from_secs(5);
        let text = self.settle_for(quiet);
        if text != before {
            println!("the last of it came late, within {:.2} s", (start.elapsed() - quiet).as_secs_f64());
        }
        if hidden(self) > 0 {
            println!("{} hidden files are still there", hidden(self));
        }
        text
    }

    fn settle(&mut self) -> String {
        self.settle_for(Duration::from_millis(400))
    }

    /// Every program is ready, and everyone's file says what the watcher has, and so does the
    /// song's, for so long.
    fn settle_for(&mut self, quiet: Duration) -> String {
        let start = Instant::now();
        let mut same = Instant::now();
        let mut before = String::new();
        while same.elapsed() < quiet {
            self.rest(20);
            let text = self.watcher.song.text().to_string();
            let is_behind = |p: &&Person| {
                p.program.as_ref().is_some_and(|it| !it.is_ready() || read(&p.file).as_ref() != Some(&text))
            };
            let other = self.people.iter().find(is_behind);
            let song = self.ends.iter().find(|song| read(song).as_ref() != Some(&text));
            if other.is_some() || song.is_some() || text != before {
                same = Instant::now();
            }
            before = text;
            if let Some(song) = song.filter(|_| other.is_none() && start.elapsed() > Duration::from_secs(20)) {
                panic!("nobody looks at the song's file: {:#?}\nand the others have {before:#?}", read(song));
            }
            if let Some(other) = other.filter(|_| start.elapsed() > Duration::from_secs(20)) {
                let said = other.program.as_ref().map(|program| program.said.lock().unwrap().text.clone());
                let theirs = read(&other.file);
                panic!("{} has {theirs:#?}\nand the others {before:#?}\nIt said: {said:#?}", other.name);
            }
        }
        before
    }

    /// Nothing that anyone saved is lost.
    fn count(&self, text: &str) {
        let files = self.left();
        let there: BTreeSet<&str> = text.lines().filter(|line| line.starts_with("# w")).collect();
        let all = self.watcher.song.aside();
        // (all that an edit brings is set aside, also what would have fitted. It names what it
        // would have taken away too, and that is not kept by it)
        let brings = |line: &str, mark: &str| {
            line.split(" => ").skip(1).any(|new| new.split(" | ").next().is_some_and(|new| new.contains(mark)))
        };
        let aside = |mark: &str| all.iter().any(|aside| brings(&self.watcher.edits[&aside.edit], mark));
        let gone: BTreeSet<&str> = self.saves.iter().filter_map(|save| save.gone.as_deref()).collect();
        let (mut lost, mut away, mut waiting, mut twice, start) = (Vec::new(), 0, 0, 0, Instant::now());
        for save in &self.saves {
            let Some(new) = &save.new else { continue };
            // (an edit may be the word alone)
            let word = new.trim_start_matches("# ");
            let kept = there.contains(&new[..]) || gone.contains(&new[..]) || aside(word);
            let heard: Vec<_> = self.watcher.edits.values().filter(|line| line.contains(word)).collect();
            // Two changed the same line before either saw the other's. The later file says only
            // what became of the line, so it goes for what stood there last, and that may be this.
            let unseen = |a: &Save, b: &Save| b.read < a.at + Duration::from_millis(300);
            let near = |a: &Save, b: &Save| unseen(a, b) && unseen(b, a);
            let both = |a: &Save| {
                let same = |b: &Save| a.gone.is_some() && a.gone == b.gone && a.who != b.who && near(a, b);
                near(a, save) && self.saves.iter().any(same)
            };
            let taken = heard.len() > 1 && self.saves.iter().any(both);
            if kept || taken {
                twice += usize::from(!kept);
                continue;
            }
            let its = files.iter().filter(|(_, text)| text.contains(new)).map(|(name, _)| name.as_str());
            let its: Vec<&str> = its.collect();
            if its.iter().any(|file| self.is_told(file, start)) {
                // Nobody had heard it but x.song, its writer was killed, and an editor saved over
                // x.song before anybody came again. Somebody has to choose, and is told so.
                let gone = self.kills.iter().find(|(who, at)| *who == save.who && *at > save.at).map(|(_, at)| *at);
                let came = || self.said.iter().map(|(_, came, _)| *came);
                let next = gone.and_then(|gone| came().filter(|at| *at > gone).min());
                let is_over = |b: &Save| {
                    b.who == "editor" && gone.is_some_and(|gone| b.at > gone) && !next.is_some_and(|next| b.at > next)
                };
                let waits = heard.is_empty() && its.contains(&"x.before.song") && self.saves.iter().any(is_over);
                *(if waits { &mut waiting } else { &mut away }) += 1;
                let and = if waits { ", and waits" } else { "" };
                println!("{new} of {} is only in {}{and}", save.who, its.join(", "));
                continue;
            }
            let killed =
                self.kills.iter().find(|(who, at)| *who == save.who && *at > save.at).map(|(_, at)| *at - save.at);
            let before = self.kills.iter().filter(|(_, at)| *at <= save.at && save.at - *at < Duration::from_secs(2));
            let before: Vec<_> = before.map(|(who, at)| (who, save.at - *at)).collect();
            // Those of that name who came after it: when, how long they lived, and their last words
            let next = self.said.iter().filter(|(who, came, _)| *who == save.who && *came > save.at);
            let next = next.map(|(who, came, said)| {
                let gone = self.kills.iter().find(|(name, at)| name == who && at > came).map(|(_, at)| *at - *came);
                let said = said.lock().unwrap();
                let last: Vec<&str> = said.lines().rev().take(8).collect();
                format!("\n  came {:?} after it, lived {gone:?}, said last {last:?}", *came - save.at)
            });
            let next: String = next.collect();
            lost.push(format!(
                "{save:?}, killed after {killed:?}, gone before it {before:?}, in {its:?}: {heard:#?}{next}"
            ));
        }
        let marks = text.lines().filter(|line| line.starts_with("# w")).count();
        println!(
            "{}: {} saves, {marks} stand, {} set aside, {away} in a file by themselves, {twice} where two changed a \
             line, {} there more than once",
            std::thread::current().name().unwrap_or("a trial"),
            self.saves.len(),
            all.len(),
            marks - there.len()
        );
        println!("{waiting} said, waiting for a decision");
        let took = |(who, came, said): &(&str, Instant, Arc<Mutex<Said>>)| {
            let said = said.lock().unwrap();
            let at = said.lines().position(|line| line.starts_with("You are "))?;
            (*who != "first").then(|| said.when[at].saturating_duration_since(*came).as_secs_f64())
        };
        let mut starts: Vec<f64> = self.said.iter().filter_map(took).collect();
        starts.sort_by(f64::total_cmp);
        if let (Some(middle), Some(longest)) = (starts.get(starts.len() / 2), starts.last()) {
            println!("{} programs ready, middle {middle:.2} longest {longest:.2}", starts.len());
        }
        assert!(lost.is_empty(), "{} of {} saves are lost: {}", lost.len(), self.saves.len(), lost.join("\n"));
        for mark in &there {
            let word = mark.trim_start_matches("# ");
            let heard: Vec<_> = self.watcher.edits.iter().filter(|(_, line)| line.contains(word)).collect();
            let its = |save: &&Save| [&save.new, &save.gone].iter().any(|line| line.as_deref() == Some(*mark));
            let saves: Vec<_> = self.saves.iter().filter(its).collect();
            let times = text.lines().filter(|line| line == mark).count();
            assert_eq!(
                times, 1,
                "{mark} is there more than once. Its saves: {saves:#?}\nIts edits: {heard:#?}\nThe song: {text}"
            );
        }
    }
}

/// The song's file, with the number that its text has in Patina's names, and the hidden files
/// beside it. One that has two names was just getting its place, on a disk
/// where that takes two steps.
fn beside(song: &Path) -> String {
    let is = match std::fs::read(song) {
        Ok(text) => format!("x.song is {:016x}", hash(&text)),
        Err(why) => format!("x.song: {why}"),
    };
    #[cfg(unix)]
    let has_two = |file: &Path| std::fs::metadata(file).is_ok_and(|it| std::os::unix::fs::MetadataExt::nlink(&it) > 1);
    #[cfg(not(unix))]
    let has_two = |_: &Path| false;
    let files = std::fs::read_dir(song.with_file_name("")).into_iter().flatten().flatten();
    let said = |file: std::fs::DirEntry| {
        let name = file.file_name().to_string_lossy().into_owned();
        let two = has_two(&file.path());
        (two || name.starts_with('.')).then(|| name + if two { " (two names)" } else { "" })
    };
    let mut names: Vec<String> = files.filter_map(said).collect();
    names.sort();
    names.insert(0, is);
    names.join(", ")
}

/// A round that fails says all that happened, in order, and what every file says at the end.
impl Drop for Table {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let mut all: Vec<(Instant, String)> = Vec::new();
        for (who, came, said) in &self.said {
            // (whoever panicked may have had it)
            let said = said.lock().unwrap_or_else(|broken| broken.into_inner());
            all.push((*came, format!("{who} comes")));
            all.extend(said.when.iter().zip(said.lines()).map(|(when, line)| (*when, format!("{who} is told: {line}"))));
        }
        all.extend(self.kills.iter().map(|(who, when)| (*when, format!("{who} is gone"))));
        let found = self.beside.lock().unwrap_or_else(|broken| broken.into_inner());
        all.extend(found.iter().map(|(when, names)| (*when, format!("beside the song: {names}"))));
        for Save { who, gone, new, at, read } in &self.saves {
            all.push((*at, format!("{who} saves {gone:?} => {new:?}, and had read it {:?} before", *at - *read)));
        }
        all.sort();
        let start = all.first().map_or_else(Instant::now, |(when, _)| *when);
        for (when, what) in &all {
            eprintln!("  | {:7.3} {what}", (*when - start).as_secs_f64());
        }
        for (edit, line) in &self.watcher.edits {
            eprintln!("  | edit {edit}: {line}");
        }
        let folders: BTreeSet<PathBuf> =
            self.ends.iter().flat_map(|song| [song.with_file_name(""), song.with_file_name("cache")]).collect();
        for path in folders.iter().flat_map(std::fs::read_dir).flatten().flatten().map(|file| file.path()) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if let Some(text) = read(&path).filter(|_| name.contains("song") || name.contains(".patina-")) {
                eprintln!("  | {name} says {text:?}");
            }
        }
    }
}

fn person(name: &'static str, song: &Path) -> Person {
    Person { name, song: song.to_path_buf(), file: song.with_extension(format!("{name}.song")), program: None }
}

fn table(song: &Path, far: &Path, people: Vec<Person>, n: usize) -> Table {
    let mut watcher = Guest::at(song, "watcher");
    watcher.modest = true;
    let rng = Rng::new(seed((number("LIVE_SEED", 1) * 100 + n) as u32));
    let there = |person: &Person| Some((person.name, Instant::now(), Arc::clone(&person.program.as_ref()?.said)));
    let said = people.iter().filter_map(there).collect();
    Table {
        people,
        ends: [song.to_path_buf(), far.to_path_buf()],
        cable: None,
        saves: Vec::new(),
        watcher,
        rng,
        went: String::new(),
        kills: Vec::new(),
        beside: Arc::default(),
        said,
        when: Instant::now(),
    }
}

/// Some are here, the first of them before anyone else, and some at another machine.
fn two_machines(song: &Path, far: &Path, here: &[&'static str], there: &[&'static str], n: usize) -> Table {
    std::fs::write(song, BASS).unwrap();
    let mut people: Vec<Person> = here.iter().map(|name| person(name, song)).collect();
    people[0].program = Some(Program::start(song, &["--as", here[0]]).0);
    soon("the first one's file", || read(&people[0].file).as_deref() == Some(BASS));
    let mut table = table(song, far, people, n);
    (1..here.len()).for_each(|i| table.sit(i));
    // The other machine has no song yet: it comes through the cable
    table.plug_in();
    soon("the song on the other machine", || read(far).as_deref() == Some(BASS));
    for name in there {
        table.people.push(person(name, far));
        table.sit(table.people.len() - 1);
    }
    table
}

fn soon(what: &str, is: impl Fn() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what} never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Whoever is alone in a song, with a file of their own or in the song's file itself, loses
/// nothing, on any disk.
#[test]
fn who_works_alone_loses_nothing() {
    for (n, name) in [(3, "lark"), (4, "editor")] {
        let folder = Folder::new(name);
        let song = folder.0.join("x.song");
        std::fs::write(&song, BASS).unwrap();
        let mut lark = person("lark", &song);
        lark.program = Some(Program::start(&song, &["--as", "lark"]).0);
        soon("lark's file", || read(&lark.file).as_deref() == Some(BASS) && lark.program.as_ref().unwrap().is_ready());
        let mut people = vec![lark];
        if name == "editor" {
            people.push(Person { name, song: song.clone(), file: song.clone(), program: None });
        }
        let mut table = table(&song, &song, people, n);
        let who = table.people.len() - 1;
        for _ in 0..number("LIVE_STEPS", 120) {
            table.save(who);
            let ms = table.below(60);
            table.rest(ms);
        }
        let text = table.settle_at_last();
        assert_eq!(read(&song).as_deref(), Some(&text[..]));
        let aside = table.watcher.song.aside();
        let said: Vec<_> = aside.iter().map(|aside| &table.watcher.edits[&aside.edit]).collect();
        assert!(aside.is_empty(), "{name}: nobody was in the way of {aside:#?}, which came as {said:#?}");
        table.count(&text);
    }
}

#[test]
#[ignore = "not green everywhere yet, as docs/live.md says"]
fn programs_come_and_go_and_nothing_is_lost() {
    let folder = Folder::new("here");
    let song = folder.0.join("x.song");
    let people = ["lark", "wren", "crow", "newt"].map(|name| person(name, &song));
    std::fs::write(&song, BASS).unwrap();
    // The first of them, before anyone else is there
    let mut first = person("first", &song);
    first.program = Some(Program::start(&song, &["--as", "first"]).0);
    soon("the first one's file", || read(&first.file).as_deref() == Some(BASS));
    let mut table = table(&song, &song, people.into(), 1);
    (0..table.people.len()).for_each(|i| table.sit(i));
    // and somebody with an editor and nothing else
    table.people.push(Person { name: "editor", song: song.clone(), file: song.clone(), program: None });
    table.said.extend(first.program.iter().map(|it| ("first", Instant::now(), Arc::clone(&it.said))));
    table.people.push(first);
    let steps = number("LIVE_STEPS", 120);
    for step in 0..steps {
        let i = table.below(table.people.len());
        let program = !matches!(table.people[i].name, "editor" | "first");
        if step == steps / 2 {
            // The first one goes, with the door and the song's file
            table.settle();
            let mut first = table.people.pop().unwrap();
            let start = Instant::now();
            first.program.take().unwrap().leaves();
            table.kills.push(("first", Instant::now()));
            (table.went, table.when) = (format!("the first one left in {:?}", start.elapsed()), Instant::now());
        } else if program && table.people[i].program.is_none() {
            table.sit(i);
        } else if program && table.below(12) == 0 {
            // (the watcher can't have the song, so somebody else has to be ready for it)
            let ready = |(n, p): (usize, &Person)| n != i && p.program.as_ref().is_some_and(Program::is_ready);
            if table.people.iter().enumerate().any(ready) {
                table.kill(i);
            }
        } else {
            table.save(i);
        }
        let ms = table.below(60);
        table.rest(ms);
    }
    for i in 0..table.people.len() {
        if table.people[i].program.is_none() && table.people[i].name != "editor" {
            table.sit(i);
        }
    }
    let text = table.settle_at_last();
    assert_eq!(read(&song).as_deref(), Some(&text[..]));
    table.count(&text);
}

#[test]
#[ignore = "not green everywhere yet, as docs/live.md says"]
fn a_cable_that_is_cut_and_mended_brings_everything() {
    let (here, there) = (Folder::new("near"), Folder::new("far"));
    let (song, far) = (here.0.join("x.song"), there.0.join("x.song"));
    let mut table = two_machines(&song, &far, &["lark", "wren"], &["crow", "newt"], 2);
    for step in 0..number("LIVE_STEPS", 120) {
        match step % 40 {
            20 => table.cut(),
            30 => table.plug_in(),
            _ => {
                let i = table.below(table.people.len());
                table.save(i);
            }
        }
        let ms = table.below(60);
        table.rest(ms);
    }
    let text = table.settle_at_last();
    assert_eq!((read(&song), read(&far)), (Some(text.clone()), Some(text.clone())));
    table.count(&text);
}

/// The cable is cut, and newt goes on at the other machine. Here some more is saved too, then
/// crow's program is killed, and crow saves once more. The cable is mended, so everyone but crow
/// has what newt did. When crow comes back, their file lacks all of it, and that takes nothing out.
fn crow_comes_back(name: &str, newts: usize, ours: &[usize], emptied: bool) {
    let (here, there) = (Folder::new(&format!("{name}-near")), Folder::new(&format!("{name}-far")));
    let (song, far) = (here.0.join("x.song"), there.0.join("x.song"));
    let mut table = two_machines(&song, &far, &["lark", "crow", "wren"], &["newt"], 6);
    let is_ready = |person: &Person| person.program.as_ref().is_some_and(Program::is_ready);
    soon("everyone's file", || table.people.iter().all(is_ready));
    table.add(CROW);
    table.settle();
    table.cut();
    (0..newts).for_each(|_| table.add(NEWT));
    ours.iter().for_each(|i| table.add(*i));
    table.kill(CROW);
    table.add(CROW);
    table.plug_in();
    table.settle();
    if emptied {
        // The last thing that happens before crow is back: a file is emptied, and stays so. It
        // is asked about, which changes nothing, and the song is written into it again.
        let (before, file) = (table.watcher.song.aside().len(), table.people[LARK].file.clone());
        patiently(|| std::fs::write(&file, "")).unwrap();
        table.settle();
        let asides = table.watcher.song.aside().len();
        assert_eq!(asides, before + 1, "the emptied file should be set aside, and nothing else");
    }
    table.sit(CROW);
    soon("crow", || is_ready(&table.people[CROW]));
    let text = table.settle_at_last();
    assert_eq!((read(&song), read(&far)), (Some(text.clone()), Some(text.clone())));
    table.count(&text);
}

const LARK: usize = 0;
const CROW: usize = 1;
const WREN: usize = 2;
const NEWT: usize = 3;

#[test]
#[ignore = "not green everywhere yet, as docs/live.md says"]
fn who_comes_back_takes_out_nothing_they_never_heard() {
    crow_comes_back("back", 1, &[LARK; 5], false);
}

#[test]
#[ignore = "not green everywhere yet, as docs/live.md says"]
fn who_comes_back_after_a_file_was_emptied_takes_out_nothing() {
    crow_comes_back("emptied", 1, &[LARK; 5], true);
}

/// More than the 32 edits that Patina looks through for what a file was made from.
#[test]
#[ignore = "not green everywhere yet, as docs/live.md says"]
fn who_comes_back_after_very_much_takes_out_nothing() {
    crow_comes_back("much", 40, &[WREN, CROW].repeat(6), false);
}

/// Everybody has a line. crow's program is killed, somebody takes the line out, and crow saves
/// once more, with the line still in their file. That doesn't bring it back.
#[test]
#[ignore = "not green everywhere yet, as docs/live.md says"]
fn who_comes_back_brings_nothing_back_that_was_taken_out() {
    let (here, there) = (Folder::new("out-near"), Folder::new("out-far"));
    let (song, far) = (here.0.join("x.song"), there.0.join("x.song"));
    let mut table = two_machines(&song, &far, &["lark", "crow", "wren"], &["newt"], 7);
    let is_ready = |person: &Person| person.program.as_ref().is_some_and(Program::is_ready);
    soon("everyone's file", || table.people.iter().all(is_ready));
    table.add(LARK);
    let line = table.saves[0].new.clone().unwrap();
    // (without one more, the song would say again what it once said when that line goes, and
    // whoever saves such an old text has to do it twice)
    table.add(LARK);
    table.settle();
    // (whether what has just come is read already is another question, see below)
    table.rest(2500);
    table.kill(CROW);
    table.take_out(WREN, &line);
    table.add(LARK);
    table.add(CROW);
    table.sit(CROW);
    soon("crow", || is_ready(&table.people[CROW]));
    let text = table.settle_at_last();
    table.count(&text);
    assert!(text.lines().all(|there| there != line), "{line} was taken out, and is there again: {text}");
}

/// Two lines come, one right after the other. Somebody has both in their file, and at once
/// takes the first one out. It goes.
#[test]
#[ignore = "not green everywhere yet, as docs/live.md says"]
fn who_takes_a_line_out_right_away_is_heard() {
    let (here, there) = (Folder::new("quick-near"), Folder::new("quick-far"));
    let (song, far) = (here.0.join("x.song"), there.0.join("x.song"));
    let mut table = two_machines(&song, &far, &["lark", "crow", "wren"], &["newt"], 9);
    let is_ready = |person: &Person| person.program.as_ref().is_some_and(Program::is_ready);
    soon("everyone's file", || table.people.iter().all(is_ready));
    table.add(LARK);
    let line = table.saves[0].new.clone().unwrap();
    table.add(LARK);
    table.settle();
    table.take_out(WREN, &line);
    let text = table.settle_at_last();
    table.count(&text);
    assert!(text.lines().all(|there| there != line), "{line} was taken out, and is there again: {text}");
}

/// The cable is cut, and at the other machine nobody runs Patina. Here much is saved, up to two
/// hundred times, one line each. Then the cable is mended, and the song's file there is as old as the cut, or
/// somebody has added a line to it with an editor. That takes nothing out here.
fn one_was_away(name: &str, saved_there: bool) {
    let (here, there) = (Folder::new(&format!("{name}-near")), Folder::new(&format!("{name}-far")));
    let (song, far) = (here.0.join("x.song"), there.0.join("x.song"));
    let mut table = two_machines(&song, &far, &["lark"], &["newt"], 8);
    let is_ready = |person: &Person| person.program.as_ref().is_some_and(Program::is_ready);
    soon("everyone's file", || table.people.iter().all(is_ready));
    table.settle();
    table.cut();
    table.kill(1);
    // (`add` goes by the rest of the same division, so nine rounds have every pair)
    let many = [20, 60, 200][number("LIVE_SEED", 1) / 3 % 3];
    (0..many).for_each(|_| table.add(0));
    if saved_there {
        table.people.push(Person { name: "editor", song: far.clone(), file: far.clone(), program: None });
        table.add(2);
    }
    table.plug_in();
    table.settle();
    table.sit(1);
    soon("newt", || is_ready(&table.people[1]));
    let text = table.settle_at_last();
    assert_eq!((read(&song), read(&far)), (Some(text.clone()), Some(text.clone())));
    table.count(&text);
}

#[test]
#[ignore = "takes a minute"]
fn who_was_away_for_long_takes_nothing_out() {
    one_was_away("away", false);
}

#[test]
#[ignore = "takes a minute"]
fn who_was_away_for_long_and_saved_there_takes_nothing_out() {
    one_was_away("away-saved", true);
}

/// Three who think before they save. Two have files of their own and read them again before each
/// change, as they are told to. The third has the song itself in an editor that goes on showing
/// what it once read: it saves that, seconds later, over what the others have done since.
#[test]
#[ignore = "takes a minute and a half"]
fn three_at_a_human_pace_lose_nothing() {
    let folder = Folder::new("slow");
    let song = folder.0.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let has_file =
        |who: &Person| who.program.as_ref().is_some_and(Program::is_ready) && read(&who.file).as_deref() == Some(BASS);
    // (the watcher never keeps the song, so somebody has to be there first)
    let mut lark = person("lark", &song);
    lark.program = Some(Program::start(&song, &["--as", "lark"]).0);
    soon("lark's file", || has_file(&lark));
    let mut table = table(&song, &song, vec![lark, person("wren", &song)], 5);
    table.sit(1);
    soon("wren's file", || has_file(&table.people[1]));
    table.people.push(Person { name: "editor", song: song.clone(), file: song.clone(), program: None });
    let mut shown: Option<(String, Instant)> = None;
    for _ in 0..number("LIVE_SAVES", 30) {
        let i = table.below(3);
        if i < 2 {
            table.save(i);
        } else if let Some((text, since)) = shown.take() {
            let text = table.write(i, &text, since);
            // (some look at the file again after that, and some never do)
            shown = Some((text, since)).filter(|_| table.below(2) == 0);
        } else {
            shown = read(&song).map(|text| (text, Instant::now()));
        }
        let ms = 300 + table.below(number("LIVE_PAUSE", 5000));
        table.rest(ms);
    }
    let text = table.settle_at_last();
    assert_eq!(read(&song).as_deref(), Some(&text[..]));
    table.count(&text);
}

/// An editor has the song's file open, something new comes there, and whoever kept the
/// file is killed before the editor writes. The next one hears it.
#[test]
fn what_is_saved_as_the_keeper_is_killed_is_heard() {
    let folder = Folder::new("killed");
    let song = folder.0.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let mut keeper = Program::start(&song, &["--as", "lark"]).0;
    soon("the keeper", || keeper.is_ready());
    let next = Program::start(&song, &["--as", "wren"]).0;
    soon("the next one", || next.is_ready());
    let own = person("wren", &song).file;
    let mut editor = std::fs::File::options().write(true).open(&song).unwrap();
    patiently(|| std::fs::write(&own, BASS.replace("C4", "E4"))).unwrap();
    soon("the new note in the song's file", || read(&song).is_some_and(|text| text.contains("E4")));
    keeper.kill();
    editor.write_all(BASS.replace("D4", "F4").as_bytes()).unwrap();
    drop(editor);
    let both = BASS.replace("C4", "E4").replace("D4", "F4");
    soon("what the editor wrote", || [&song, &own].iter().all(|file| read(file).as_ref() == Some(&both)));
}

/// Somebody may write only in the song's folder. Their program can't write down what happens to their
/// file, so it ends, says how to start it, and leaves the file they had as it was.
#[test]
fn who_can_write_nothing_down_is_told_the_way() {
    let folder = Folder::new("unwritten");
    let [song, own, state] = ["x.song", "x.lark.song", "state"].map(|name| folder.0.join(name));
    let old = format!("{BASS}# old\n");
    (std::fs::write(&song, BASS).unwrap(), std::fs::write(&own, &old).unwrap());
    std::fs::write(&state, "").unwrap();
    // (nobody else here has the song open in this program)
    std::env::set_var("PATINA_STATE", folder.0.join("ada"));
    let _ada = House::open(&song, Some("ada")).unwrap();
    let way = format!("`PATINA_STATE=/a/folder/you/may/write patina join {} --as lark`", song.display());
    let mut lark = Program::start(&song, &["--as", "lark"]).0;
    soon("the way", || lark.said.lock().unwrap().contains(&way));
    assert!(!lark.child.wait().unwrap().success() && !lark.is_ready());
    let all = std::fs::read_dir(&folder.0).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
    let names: Vec<String> = all.filter(|name| name.contains("lark")).collect();
    assert_eq!((names, read(&own)), (vec!["x.lark.song".to_string()], Some(old)));

    std::fs::remove_file(&state).unwrap();
    let lark = Program::start(&song, &["--as", "lark"]).0;
    soon("lark", || lark.is_ready());
}

/// Somebody comes, and their file says the song.
fn come(name: &'static str, song: &Path) -> (Program, PathBuf) {
    let program = Program::start(song, &["--as", name]).0;
    soon(name, || program.is_ready());
    (program, person(name, song).file)
}

/// Everybody has left, and an editor that has had the song open all along saves its old text. It's
/// the song now, for nobody was there. But whose line went hears that when they come back, once.
#[test]
fn whose_line_went_while_they_were_away_hears_it_once() {
    if cfg!(windows) {
        return; // (no program can be told to leave there)
    }
    let folder = Folder::new("away");
    let song = folder.0.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let (mut lark, own) = come("lark", &song);
    patiently(|| std::fs::write(&own, BASS.replace("D4", "E4"))).unwrap();
    soon("the answer to a save", || lark.said.lock().unwrap().contains("yours: "));
    lark.leaves();
    assert_eq!(read(&song), Some(BASS.replace("D4", "E4")));
    // (a disk may count whole seconds)
    std::thread::sleep(Duration::from_millis(1100));
    let old = format!("{BASS}G4:2\n");
    std::fs::write(&song, &old).unwrap();
    for (n, name) in [(0, "wren"), (1, "lark"), (0, "lark")] {
        let (mut program, own) = come(name, &song);
        assert_eq!((read(&own), read(&song)), (Some(old.clone()), Some(old.clone())), "{name}");
        program.leaves();
        let said = program.said.lock().unwrap().text.clone();
        assert_eq!(said.matches("line 3 was `C4:1 E4`, yours; ").count(), n, "{name}: {said}");
    }
}

/// The same, but the next one is there already when the editor saves. Then the old copy takes nothing
/// out: it's known from before lark's note came.
#[test]
fn an_old_copy_saved_when_the_next_one_is_there_takes_nothing_out() {
    if cfg!(windows) {
        return; // (no program can be told to leave there)
    }
    let folder = Folder::new("since");
    let song = folder.0.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let (mut lark, own) = come("lark", &song);
    let new = BASS.replace("D4", "E4");
    patiently(|| std::fs::write(&own, &new)).unwrap();
    soon("the new note", || read(&song).as_ref() == Some(&new));
    lark.leaves();
    let (_wren, own) = come("wren", &song);
    std::fs::write(&song, format!("{BASS}G4:2\n")).unwrap();
    let both = format!("{new}G4:2\n");
    soon("both", || [&song, &own].iter().all(|file| read(file).as_ref() == Some(&both)));
}
