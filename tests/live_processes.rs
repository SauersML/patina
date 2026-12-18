//! A song and real programs. Several `patina join` have it open, each with a
//! file of its own, and all those files are saved at random: in place, or as a
//! new file put where the old one was. Programs are killed in the middle, the
//! first of them leaves, and the cable to another machine is cut and mended. In
//! the end every file says the same, and every change stands, was built on, or
//! is set aside. (What somebody saved the moment before their program was killed
//! may be where the next one of that name has put it: x.NAME.before.song.)
//!
//! With several of them it has to be asked for, and takes seconds:
//! `cargo test --test live_processes -- --ignored`.
//! For more, set `LIVE_STEPS=3000 LIVE_SEED=7` before it.

mod guest;

use guest::Guest;
use patina::hand::Splice;
use patina::live::house::House;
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

/// One `patina join`.
struct Program {
    child: Child,
    said: Arc<Mutex<String>>,
}

impl Program {
    fn start(song: &Path, how: &[&str]) -> (Self, Option<(ChildStdin, ChildStdout)>) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_patina"))
            .arg("join")
            .arg(song)
            .args(how)
            .env("PATINA_CACHE", song.with_file_name("cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let said = Arc::new(Mutex::new(String::new()));
        let keep = |from: Box<dyn Read + Send>| {
            let said = Arc::clone(&said);
            std::thread::spawn(move || {
                for line in BufReader::new(from).lines().map_while(Result::ok) {
                    *said.lock().unwrap() += &format!("{line}\n");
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
            assert!(start.elapsed() < Duration::from_secs(10), "it doesn't leave: {}", self.said.lock().unwrap());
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
    /// Its program was killed right after: perhaps nobody has heard it.
    late: bool,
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
    when: Instant,
}

impl Table {
    fn below(&mut self, n: usize) -> usize {
        (self.rng.next_u32() >> 8) as usize % n
    }

    fn sit(&mut self, i: usize) {
        let person = &mut self.people[i];
        person.program = Some(Program::start(&person.song, &["--as", person.name]).0);
    }

    fn kill(&mut self, i: usize) {
        self.people[i].program.take().unwrap().kill();
        let name = self.people[i].name;
        (self.went, self.when) = (format!("{name} was killed"), Instant::now());
        let late = |save: &&mut Save| save.who == name && save.at.elapsed() < Duration::from_millis(400);
        self.saves.iter_mut().filter(late).for_each(|save| save.late = true);
    }

    /// What those who were killed had in their files, or had just put something new in place of.
    fn left(&self) -> String {
        let files = |song: &PathBuf| std::fs::read_dir(song.parent().unwrap()).unwrap();
        let paths = self.ends.iter().flat_map(files).map(|file| file.unwrap().path());
        let left = |name: &str| [".before", ".tmp", ".was"].iter().any(|what| name.contains(what));
        paths.filter(|path| left(&path.to_string_lossy())).filter_map(|path| read(&path)).collect()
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
        let file = self.people[i].file.clone();
        let Some(text) = read(&file) else { return };
        let mut lines: Vec<&str> = text.lines().collect();
        let marks: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].starts_with("# w")).collect();
        let new = format!("# w{:05}", self.saves.len());
        let who = self.people[i].name;
        let mut save = Save { who, gone: None, new: Some(new.clone()), at: Instant::now(), late: false };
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
        if self.below(2) == 0 {
            patiently(|| std::fs::write(&file, &text)).unwrap();
        } else {
            let beside = file.with_extension("new");
            std::fs::write(&beside, &text).unwrap();
            patiently(|| std::fs::rename(&beside, &file)).unwrap();
        }
        self.saves.push(save);
    }

    /// Everyone's file says what the watcher has, and so does the song's, for a while.
    fn settle(&mut self) -> String {
        let start = Instant::now();
        let mut same = Instant::now();
        let mut before = String::new();
        while same.elapsed() < Duration::from_millis(400) {
            self.rest(20);
            let text = self.watcher.song.text().to_string();
            let other = self.people.iter().find(|p| p.program.is_some() && read(&p.file).as_ref() != Some(&text));
            let song = self.ends.iter().find(|song| read(song).as_ref() != Some(&text));
            if other.is_some() || song.is_some() || text != before {
                same = Instant::now();
            }
            before = text;
            if let Some(song) = song.filter(|_| other.is_none() && start.elapsed() > Duration::from_secs(20)) {
                panic!("nobody looks at the song's file: {:#?}\nand the others have {before:#?}", read(song));
            }
            if let Some(other) = other.filter(|_| start.elapsed() > Duration::from_secs(20)) {
                let said = other.program.as_ref().map(|program| program.said.lock().unwrap().clone());
                let theirs = read(&other.file);
                panic!("{} has {theirs:#?}\nand the others {before:#?}\nIt said: {said:#?}", other.name);
            }
        }
        before
    }

    /// Nothing that anyone saved is lost.
    fn count(&self, text: &str) {
        let left = self.left();
        let there: BTreeSet<&str> = text.lines().filter(|line| line.starts_with("# w")).collect();
        let all = self.watcher.song.aside();
        // (all of an edit is set aside, also what would have fitted)
        let aside = |mark: &str| all.iter().any(|aside| self.watcher.edits[&aside.edit].contains(mark));
        let gone: BTreeSet<&str> = self.saves.iter().filter_map(|save| save.gone.as_deref()).collect();
        let mut lost = Vec::new();
        for save in &self.saves {
            let Some(new) = &save.new else { continue };
            // (an edit may be the word alone)
            let word = new.trim_start_matches("# ");
            let kept = there.contains(&new[..]) || gone.contains(&new[..]) || aside(word);
            let heard: Vec<_> = self.watcher.edits.values().filter(|line| line.contains(word)).collect();
            // Two changed the same line before either saw the other's. The later file says only
            // what became of the line, so it goes for what stood there last, and that may be this.
            let near = |a: &Save, b: &Save| a.at.max(b.at) - a.at.min(b.at) < Duration::from_millis(300);
            let both = |a: &Save| {
                let same = |b: &Save| a.gone.is_some() && a.gone == b.gone && a.who != b.who && near(a, b);
                near(a, save) && self.saves.iter().any(same)
            };
            let taken = heard.len() > 1 && self.saves.iter().any(both);
            if !kept && !taken && !(save.late && left.contains(new)) {
                lost.push(format!("{save:?}: {heard:#?}"));
            }
        }
        assert!(lost.is_empty(), "{} of {} saves are lost: {}", lost.len(), self.saves.len(), lost.join("\n"));
        let marks = text.lines().filter(|line| line.starts_with("# w")).count();
        assert_eq!(marks, there.len(), "something is there twice: {text}");
        println!("{} saves, {marks} stand, {} set aside", self.saves.len(), all.len());
    }
}

fn person(name: &'static str, song: &Path) -> Person {
    Person { name, song: song.to_path_buf(), file: song.with_extension(format!("{name}.song")), program: None }
}

fn table(song: &Path, far: &Path, people: Vec<Person>, n: usize) -> Table {
    let mut watcher = Guest::at(song, "watcher");
    watcher.modest = true;
    let rng = Rng::new(seed((number("LIVE_SEED", 1) * 100 + n) as u32));
    Table {
        people,
        ends: [song.to_path_buf(), far.to_path_buf()],
        cable: None,
        saves: Vec::new(),
        watcher,
        rng,
        went: String::new(),
        when: Instant::now(),
    }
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
        let text = table.settle();
        assert_eq!(read(&song).as_deref(), Some(&text[..]));
        assert!(table.watcher.song.aside().is_empty(), "nobody was in the way");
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
            (table.went, table.when) = (format!("the first one left in {:?}", start.elapsed()), Instant::now());
        } else if program && table.people[i].program.is_none() {
            table.sit(i);
        } else if program && table.below(12) == 0 {
            table.kill(i);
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
    let text = table.settle();
    assert_eq!(read(&song).as_deref(), Some(&text[..]));
    table.count(&text);
}

#[test]
#[ignore = "not green everywhere yet, as docs/live.md says"]
fn a_cable_that_is_cut_and_mended_brings_everything() {
    let (here, there) = (Folder::new("near"), Folder::new("far"));
    let (song, far) = (here.0.join("x.song"), there.0.join("x.song"));
    std::fs::write(&song, BASS).unwrap();
    let mut people = vec![person("lark", &song), person("wren", &song)];
    people[0].program = Some(Program::start(&song, &["--as", "lark"]).0);
    soon("lark's file", || read(&people[0].file).as_deref() == Some(BASS));
    let mut table = table(&song, &far, people, 2);
    table.sit(1);
    // The other machine has no song yet: it comes through the cable
    table.plug_in();
    soon("the song on the other machine", || read(&far).as_deref() == Some(BASS));
    for name in ["crow", "newt"] {
        table.people.push(person(name, &far));
        table.sit(table.people.len() - 1);
    }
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
    let text = table.settle();
    assert_eq!((read(&song), read(&far)), (Some(text.clone()), Some(text.clone())));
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

/// Somebody may write only in the song's folder. Their program can't write down what their file
/// holds, so it ends, says how to start it, and leaves the file they had as it was. If that
/// happens later, on a full disk, what they save is heard all the same, and nothing new comes into
/// their file until it can be written down.
#[test]
fn who_can_write_no_notes_is_told_the_way() {
    let folder = Folder::new("unnoted");
    let [song, own, cache, away] = ["x.song", "x.lark.song", "cache", "away"].map(|name| folder.0.join(name));
    let old = format!("{BASS}# old\n");
    (std::fs::write(&song, BASS).unwrap(), std::fs::write(&own, &old).unwrap());
    std::fs::write(&cache, "").unwrap();
    let ada = House::open(&song, Some("ada")).unwrap();
    let said = |lark: &Program, what: &str| lark.said.lock().unwrap().contains(what);
    let way = format!("`PATINA_CACHE=/a/folder/you/may/write patina join {} --as lark`", song.display());
    let mut lark = Program::start(&song, &["--as", "lark"]).0;
    soon("the way", || said(&lark, &way));
    assert!(!lark.child.wait().unwrap().success() && !lark.is_ready());
    let names = || -> BTreeSet<String> {
        let all = std::fs::read_dir(&folder.0).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
        all.filter(|name| name.contains("lark")).collect()
    };
    assert_eq!((names(), read(&own)), (BTreeSet::from(["x.lark.song".to_string()]), Some(old)));

    (std::fs::remove_file(&cache).unwrap(), std::fs::remove_file(&own).unwrap());
    let lark = Program::start(&song, &["--as", "lark"]).0;
    soon("lark", || lark.is_ready());
    (std::fs::rename(&cache, &away).unwrap(), std::fs::write(&cache, "").unwrap());
    let mine = format!("{BASS}# mine\n");
    patiently(|| std::fs::write(&own, &mine)).unwrap();
    soon("what lark saved", || ada.news(0).text == mine && read(&song).as_ref() == Some(&mine));
    let new = Splice { at: "bpm 120\n".len(), old: String::new(), new: "# ada\n".to_string() };
    ada.edit(ada.news(0).version, &[new]).unwrap().unwrap();
    soon("word of it", || said(&lark, "nothing new comes into your file") && said(&lark, &way));
    assert_eq!(read(&own), Some(mine.clone()));
    (std::fs::remove_file(&cache).unwrap(), std::fs::rename(&away, &cache).unwrap());
    let both = mine.replace("120\n", "120\n# ada\n");
    soon("both", || [&song, &own].iter().all(|file| read(file).as_ref() == Some(&both)));
    soon("better news", || said(&lark, "that is all right again"));
}

/// Everybody has left, and an editor that has had the song open all along saves its old
/// text. Whoever comes next hears it once, and the text stays as it is. If a save like that
/// takes nobody's line away, nobody hears anything.
#[test]
fn an_old_copy_saved_after_everybody_left_is_said_once() {
    if cfg!(windows) {
        return; // (no program can be told to leave there)
    }
    let folder = Folder::new("since");
    let song = folder.0.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    // Somebody comes, changes this, hears that it's in, and leaves
    let visit = |name: &'static str, old: &str, new: &str| {
        let mut program = Program::start(&song, &["--as", name]).0;
        soon(name, || program.is_ready());
        let own = person(name, &song).file;
        let text = read(&own).unwrap();
        assert!(text.contains(old), "{name}: {text}");
        patiently(|| std::fs::write(&own, text.replace(old, new))).unwrap();
        soon("the answer to a save", || program.said.lock().unwrap().contains("yours: "));
        program.leaves();
        let said = program.said.lock().unwrap().clone();
        said
    };
    visit("lark", "D4", "E4");
    assert_eq!(read(&song), Some(BASS.replace("D4", "E4")));
    std::fs::write(&song, format!("{BASS}G4:2\n")).unwrap();
    let said = visit("wren", "G4:2", "A4:2");
    let what = "`C4:1 D4` again in line 3, where lark had written `C4:1 E4`";
    assert_eq!(said.matches(what).count(), 1, "{said}");
    std::fs::write(&song, format!("# mine\n{BASS}A4:2\n")).unwrap();
    let said = visit("robin", "# mine", "# ours");
    assert!(!said.contains("again in line"), "{said}");
    assert_eq!(read(&song), Some(format!("# ours\n{BASS}A4:2\n")));
}

/// Lark puts a line in, an editor reads it, lark puts one more in and leaves. The editor saves
/// what it had read. The next one hears of the line that isn't there, and of no other.
#[test]
fn a_line_that_an_old_copy_has_not_got_is_said() {
    if cfg!(windows) {
        return; // (no program can be told to leave there)
    }
    let folder = Folder::new("since-added");
    let song = folder.0.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let mut lark = Program::start(&song, &["--as", "lark"]).0;
    soon("lark", || lark.is_ready());
    for (had, line) in [("", "G4:1 A4\n"), ("G4:1 A4\n", "B4:4\n")] {
        patiently(|| std::fs::write(person("lark", &song).file, format!("{BASS}{had}{line}"))).unwrap();
        soon("the new line", || read(&song).is_some_and(|text| text.contains(line)));
    }
    lark.leaves();
    let old = format!("# mine\n{BASS}G4:1 A4\n");
    std::fs::write(&song, &old).unwrap();
    let wren = Program::start(&song, &["--as", "wren"]).0;
    let says = |what: &str| wren.said.lock().unwrap().contains(what);
    soon("what the old copy hasn't got", || says("x.song has no `B4:4` any more, which lark had written"));
    assert!(!says("no `G4:1 A4`"));
    assert_eq!(read(&song), Some(old));
}

/// The same, and the next one is there already when the editor saves.
#[test]
fn an_old_copy_saved_when_the_next_one_is_there_is_said() {
    if cfg!(windows) {
        return; // (no program can be told to leave there)
    }
    let folder = Folder::new("since-then");
    let song = folder.0.join("x.song");
    std::fs::write(&song, BASS).unwrap();
    let come = |name: &'static str| {
        let program = Program::start(&song, &["--as", name]).0;
        soon(name, || program.is_ready());
        program
    };
    let mut lark = come("lark");
    patiently(|| std::fs::write(person("lark", &song).file, BASS.replace("D4", "E4"))).unwrap();
    soon("the new note", || read(&song).is_some_and(|text| text.contains("E4")));
    lark.leaves();
    let wren = come("wren");
    let says = |what: &str| wren.said.lock().unwrap().contains(what);
    assert!(!says("again in line"));
    let old = format!("{BASS}G4:2\n");
    std::fs::write(&song, &old).unwrap();
    soon("what the old copy undid", || says("`C4:1 D4` again in line 3, where lark had written `C4:1 E4`"));
    assert_eq!(read(&person("wren", &song).file), Some(old));
}
