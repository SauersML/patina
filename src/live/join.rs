// `patina join x.song --as lark`: be one of those who write a song, with nothing
// but a text editor.
//
// Lark gets a file, x.lark.song. Whatever is saved there the others hear, and
// what they do appears in it. Here is said, a line each, what the others did, what
// of lark's has arrived and in which bars it sounds (effect.rs), what was set aside
// and why, what can't be read, and what somebody wishes (wish.rs). The same lines go
// to x.lark.said, where `--next` fetches them: an agent can't watch a program that
// runs, but it can start one that ends as soon as there is something new.
//
// With `--pipe` it is a cable instead: what the House says to somebody at the
// other end goes to stdout, and what they say comes from stdin.

use super::effect::{self, Hands, Over};
use super::house::{House, News};
use super::wish::{wishes, About, Wish};
use super::{called, new_name};
use crate::hand::Hand;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};

const USAGE: &str = "\
patina join <x.song> --as <NAME>          write a song together with everyone who has
                                          it open, in a file of your own beside it,
                                          x.NAME.song. Leave it running: it says what
                                          the others do. Without --as you are an animal
patina join <x.song> --as <NAME> --next   wait until that one has said something new,
                                          say it and end (after 100 seconds anyway)
patina join <x.song> --pipe               the same for somebody elsewhere, line by line
                                          over stdin and stdout";
/// What somebody does within this time is said together.
const TOGETHER: Duration = Duration::from_millis(150);
/// How long to wait for a song that isn't there yet: it may come through a cable.
const PATIENCE: Duration = Duration::from_secs(60);
const NOW_AND_THEN: Duration = Duration::from_millis(200);
/// `--next` ends after so long, before whoever started it gives up on it.
const A_WHILE: Duration = Duration::from_secs(100);
/// And it gives the one that runs so long to begin.
const TO_BEGIN: Duration = Duration::from_secs(3);
/// If nobody fetches what was said, it begins anew after so many bytes.
const MOST_SAID: u64 = 1 << 18;
/// So much of a line is said, of so many places, and so many lines of one.
const SHOWN: usize = 200;
const PLACES: usize = 8;
const LINES: usize = 12;

pub fn cli(args: &[String]) -> Result<(), String> {
    let (mut song, mut name, mut pipe, mut next) = (None, None, false, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--as" => name = Some(args.next().ok_or("--as needs a name")?.as_str()),
            "--pipe" => pipe = true,
            "--next" => next = true,
            _ if arg.starts_with('-') || song.is_some() => return Err(format!("what is {arg}?\n{USAGE}")),
            _ => song = Some(Path::new(arg)),
        }
    }
    let song = song.ok_or(USAGE)?;
    match (pipe, next, name) {
        (true, false, None) => cable(song),
        (false, true, Some(name)) => fetch(song, name),
        (false, false, name) => join(song, name),
        _ => Err(USAGE.to_string()),
    }
}

fn cable(song: &Path) -> Result<(), String> {
    let house = House::cable(song, io::stdin(), io::stdout())?;
    let news = bell(&house);
    until_told_to_stop();
    while !STOP.load(Ordering::Relaxed) {
        if let Some(why) = house.ended() {
            return if why.is_empty() { Ok(()) } else { Err(why) };
        }
        if let Some(why) = house.trouble() {
            return Err(why);
        }
        let _ = news.recv_timeout(NOW_AND_THEN);
    }
    Ok(())
}

fn join(song: &Path, name: Option<&str>) -> Result<(), String> {
    if !song.exists() {
        println!("{} isn't here yet. I wait for it for a minute", song.display());
    }
    let (house, own) = House::join(song, name, PATIENCE)?;
    let rang = bell(&house);
    until_told_to_stop();
    let said = Said::begin(own.with_extension("said"))?;
    let song_name = song.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let news = house.news(0);
    let version = news.version;
    let own = std::path::absolute(&own).unwrap_or(own);
    let mut told = Told::new(&news, &song_name, song.parent());
    let others: Vec<&str> = news.here.iter().map(|who| called(who)).collect();
    let others = if others.is_empty() { "nobody else yet".to_string() } else { others.join(", ") };
    said.say(&format!("You are {} in {song_name}. Here: {others}.", called(&news.me)));
    said.say(&format!("Your file is {}. Edit it and save: everyone hears it a moment later.", own.display()));
    said.say("What the others do appears in it, so read it again before you write. `patina songs` explains the notes.");
    told.tell(house.news(version)).iter().for_each(|line| said.say(line));
    while !STOP.load(Ordering::Relaxed) {
        if rang.recv_timeout(NOW_AND_THEN).is_ok() {
            std::thread::sleep(TOGETHER);
            let _ = rang.try_recv();
            told.tell(house.news(told.version)).iter().for_each(|line| said.say(line));
        }
    }
    Ok(())
}

fn bell(house: &House) -> Receiver<()> {
    let (bell, rang) = sync_channel(1);
    house.on_news(move || {
        let _ = bell.try_send(());
    });
    rang
}

/// Everything that was said and not fetched yet, in x.lark.said.
struct Said(PathBuf);

impl Said {
    fn begin(path: PathBuf) -> Result<Self, String> {
        File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self(path))
    }

    fn say(&self, line: &str) {
        // (if nobody reads the one, there is still the other)
        let _ = writeln!(io::stdout(), "{line}");
        let _ = self.keep(line);
    }

    fn keep(&self, line: &str) -> io::Result<()> {
        // (Windows neither locks nor shortens a file that is only open to append)
        let mut file = File::options().read(true).write(true).open(&self.0)?;
        file.lock()?;
        if file.metadata()?.len() > MOST_SAID {
            file.set_len(0)?;
        }
        file.seek(SeekFrom::End(0))?;
        writeln!(file, "{line}")
    }

    /// Fetch it, so that nobody is told twice.
    fn fetch(path: &Path) -> io::Result<String> {
        let mut file = File::options().read(true).write(true).open(path)?;
        file.lock()?;
        let mut said = String::new();
        file.read_to_string(&mut said)?;
        if !said.is_empty() {
            file.set_len(0)?;
        }
        Ok(said)
    }
}

impl Drop for Said {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn fetch(song: &Path, name: &str) -> Result<(), String> {
    let name = new_name(name);
    let (name, song_name) = (called(&name), song.display());
    let path = song.with_extension(format!("{name}.said"));
    let (since, mut was_there) = (Instant::now(), false);
    while since.elapsed() < A_WHILE {
        match Said::fetch(&path) {
            Ok(said) if said.is_empty() => was_there = true,
            Ok(said) => {
                let _ = io::stdout().write_all(said.as_bytes());
                return Ok(());
            }
            Err(e) if e.kind() == ErrorKind::NotFound && !was_there && since.elapsed() < TO_BEGIN => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let how = format!("patina join {song_name} --as {name}");
                return Err(format!("{name} isn't in {song_name} now. Start `{how}` first, and leave it running"));
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
        std::thread::sleep(NOW_AND_THEN / 2);
    }
    println!("nothing new for {} seconds", A_WHILE.as_secs());
    Ok(())
}

/// What has been said already.
struct Told<'a> {
    version: usize,
    song: String,
    folder: Option<&'a Path>,
    here: BTreeSet<String>,
    aside: BTreeSet<usize>,
    broken: Option<String>,
    trouble: Option<String>,
    stale: usize,
    /// The song as it could be read last, to see whether all that everybody wrote
    /// can be read together.
    hand: Option<Hand>,
    unread: Option<String>,
    /// Since then I have changed something, and so has somebody else.
    mine: bool,
    others: bool,
    /// The tracks that are longer than the round.
    over: BTreeMap<String, Over>,
    wishes: BTreeSet<String>,
}

impl<'a> Told<'a> {
    /// What was there before is not new, except what somebody wishes and whether
    /// something is wrong.
    fn new(news: &News, song: &str, folder: Option<&'a Path>) -> Self {
        Self {
            version: news.version,
            song: song.to_string(),
            folder,
            here: news.here.iter().cloned().collect(),
            aside: news.aside.iter().map(|aside| aside.edit).collect(),
            broken: None,
            trouble: None,
            stale: news.stale,
            hand: None,
            unread: None,
            mine: false,
            others: false,
            over: BTreeMap::new(),
            wishes: BTreeSet::new(),
        }
    }

    /// Whoever writes in the song's own file has no other name.
    fn name<'b>(&'b self, who: &'b str) -> &'b str {
        if called(who) == "file" { &self.song } else { called(who) }
    }

    /// One line for each thing that is new. (Where several lines have changed, they
    /// come with it.)
    fn tell(&mut self, news: News) -> Vec<String> {
        let mut say = Vec::new();
        let read = match &self.hand {
            Some(hand) => hand.again(&news.text),
            None => Hand::read(&news.text, self.folder),
        };
        let sounds = self.sounds(read.as_ref().ok(), &news);
        let text = &news.text;
        let here: BTreeSet<String> = news.here.into_iter().collect();
        say.extend(here.difference(&self.here).map(|who| format!("{} is here", called(who))));
        say.extend(self.here.difference(&here).map(|who| format!("{} has left", called(who))));
        self.here = here;

        // (together, however often each of them saved)
        let mut changes: Vec<(&str, BTreeSet<Place>)> = Vec::new();
        for change in news.changes.iter().filter(|change| !change.at.is_empty()) {
            let places = change.at.iter().map(|at| place(text, at));
            match changes.iter_mut().find(|(who, _)| *who == change.who) {
                Some((_, all)) => all.extend(places),
                None => changes.push((&change.who, places.collect())),
            }
        }
        for (who, places) in changes {
            let places = together(places);
            if who == news.me {
                say.push(arrived(&places));
                continue;
            }
            let who = self.name(who);
            say.extend(places.iter().take(PLACES).map(|place| format!("{who}: {}", describe(text, *place))));
            if places.len() > PLACES {
                say.push(format!("{who}: and {} more places, see your file", places.len() - PLACES));
            }
        }
        say.extend(sounds);

        let all = wishes(text);
        for wish in all.iter().filter(|wish| !self.wishes.contains(&wish.to_string())) {
            let here = |at: &Range<usize>| at.start < wish.at.end && wish.at.start < at.end;
            let by = news.changes.iter().rev().find(|change| change.at.iter().any(here));
            if by.is_some_and(|change| change.yours) {
                continue;
            }
            let who = by.map_or("somebody", |change| self.name(&change.who));
            let line = text[wish.at.clone()].trim();
            say.push(format!("{who} wishes{}. Do it and take out the line `{line}` in the same save", wished(wish)));
        }
        let all: BTreeSet<String> = all.iter().map(Wish::to_string).collect();
        say.extend(self.wishes.difference(&all).map(|wish| format!("no longer wished: {wish}")));
        self.wishes = all;

        for aside in news.aside.iter().filter(|aside| !self.aside.contains(&aside.edit)) {
            let yours = aside.who == news.me;
            let (n, ..) = place(text, &aside.at);
            let who = if yours { "you" } else { self.name(&aside.who) };
            let wrote = match short(aside.wanted.trim()) {
                gone if gone.is_empty() => format!("{who} wanted something gone"),
                wanted => format!("{who} wrote  {wanted}"),
            };
            let again = if yours { ". If you still want yours, write it again" } else { "" };
            let now = short(line(text, n));
            say.push(format!("set aside, line {n}: {}. It says  {now}  now, and {wrote}{again}", aside.why));
        }
        self.aside = news.aside.iter().map(|aside| aside.edit).collect();
        if news.stale > self.stale {
            let why = "what you saved is what the song said before others changed it, so it does nothing";
            say.push(format!("{why}. If you want it back that way, save it once more"));
            self.stale = news.stale;
        }

        if news.broken != self.broken {
            say.extend(news.broken.as_ref().map(|why| {
                format!("{why}. Nobody has heard this, and your file stays as you wrote it. Correct it and save again")
            }));
            self.broken = news.broken;
        }
        if news.trouble != self.trouble {
            let better = || "that is all right again".to_string();
            say.push(news.trouble.clone().unwrap_or_else(better));
            self.trouble = news.trouble;
        }
        let unread = read.map(|hand| self.hand = Some(hand)).err();
        if unread != self.unread {
            say.extend(unread.as_ref().map(|why| {
                format!("the song can't be read as it is now, {why}. What plays goes on until somebody mends it")
            }));
            self.unread = unread;
        }
        self.version = news.version;
        say
    }

    /// What all that has changed does to the music, once it can be read.
    fn sounds(&mut self, now: Option<&Hand>, news: &News) -> Vec<String> {
        self.mine |= news.changes.iter().any(|change| change.yours);
        self.others |= news.changes.iter().any(|change| !change.yours);
        let Some(now) = now else { return Vec::new() };
        let at = news.changes.iter().filter(|change| change.yours).flat_map(|change| change.at.clone()).collect();
        let hands = Hands { me: &news.me, mine: self.mine, others: self.others, at, written: &news.written };
        let mut say = self.hand.as_ref().map_or(Vec::new(), |was| effect::said(was, now, &hands));
        // (what nobody hears is news to whoever comes, to whoever did it and to whose it is)
        let over = effect::over(now, &news.me, &news.written);
        let was = self.hand.as_ref().filter(|_| !over.is_empty());
        let before = was.map_or(BTreeMap::new(), effect::lengths);
        for (name, over) in over.iter().filter(|(name, over)| self.over.get(*name) != Some(*over)) {
            if self.hand.is_none() || self.mine || over.mine {
                say.push(over.say(name, before.get(name).copied()));
            }
        }
        (self.over, self.mine, self.others) = (over, false, false);
        say
    }
}

/// The first and last line of a place, and whether something is there.
type Place = (usize, usize, bool);

fn place(text: &str, at: &Range<usize>) -> Place {
    let line = |at: usize| 1 + text.as_bytes()[..at].iter().filter(|b| **b == b'\n').count();
    // (the end of a line belongs to the line)
    let ends = text.as_bytes()[at.clone()].ends_with(b"\n");
    (line(at.start), line(at.end - usize::from(ends)), !at.is_empty())
}

/// Places side by side are one, and where something is, nothing went.
fn together(places: BTreeSet<Place>) -> Vec<Place> {
    let mut all: Vec<Place> = Vec::new();
    for (from, to, _) in places.iter().filter(|(.., there)| *there) {
        match all.last_mut() {
            Some(last) if *from <= last.1 + 1 => last.1 = last.1.max(*to),
            _ => all.push((*from, *to, true)),
        }
    }
    let is_there = |n: usize| all.iter().any(|(from, to, _)| (*from..=*to).contains(&n));
    let gone: Vec<Place> = places.iter().filter(|(n, _, there)| !there && !is_there(*n)).copied().collect();
    all.extend(gone);
    all.sort_unstable();
    all
}

fn line(text: &str, n: usize) -> &str {
    text.lines().nth(n - 1).unwrap_or("").trim()
}

fn short(text: &str) -> String {
    let first = text.lines().next().unwrap_or("");
    match first.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}...", &first[..end]),
        None if text.lines().count() > 1 => format!("{first} ..."),
        None => first.to_string(),
    }
}

/// `yours: line 3, lines 7-9 are in`
fn arrived(places: &[Place]) -> String {
    let named = |(from, to, _): &Place| if from == to { format!("line {from}") } else { format!("lines {from}-{to}") };
    let one = matches!(places, [(from, to, _)] if from == to);
    let named: Vec<String> = places.iter().map(named).collect();
    format!("yours: {} {} in", named.join(", "), if one { "is" } else { "are" })
}

fn describe(text: &str, (from, to, there): Place) -> String {
    let now = |n: usize| short(line(text, n));
    if !there {
        return format!("something went, and line {from} is now  {}", now(from));
    }
    if from == to {
        return format!("line {from} is now  {}", now(from));
    }
    let mut lines: Vec<String> = (from..=to).take(LINES).map(|n| format!("\n  {n}  {}", now(n))).collect();
    if to - from >= LINES {
        lines.push("\n  ... the rest is in your file".to_string());
    }
    format!("lines {from}-{to} are now{}", lines.concat())
}

/// ` (track floor, bar 8): only the E`
fn wished(wish: &Wish) -> String {
    let about = match &wish.about {
        About::Song => None,
        About::Part(name) => Some(format!("section {name}")),
        About::Track(name) => Some(format!("track {name}")),
        About::Phrase(name) => Some(format!("phrase {name}")),
    };
    let bars = wish.bars.map(|(a, b)| if a == b { format!("bar {a}") } else { format!("bars {a}-{b}") });
    let all: Vec<String> = about.into_iter().chain(bars).collect();
    let place = if all.is_empty() { String::new() } else { format!(" ({})", all.join(", ")) };
    format!("{place}: {}", wish.words)
}

/// Somebody pressed Ctrl-C, or the machine shuts down.
static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
fn until_told_to_stop() {
    extern "C" fn stop(_: i32) {
        STOP.store(true, Ordering::Relaxed);
    }
    extern "C" {
        fn signal(which: i32, then: extern "C" fn(i32)) -> usize;
    }
    // SAFETY: what is called then only sets a flag. (1: the terminal is closed, 2:
    // Ctrl-C, 15: a polite kill)
    [1, 2, 15].into_iter().for_each(|which| unsafe {
        signal(which, stop);
    });
}

#[cfg(windows)]
fn until_told_to_stop() {
    extern "system" fn stop(_: u32) -> i32 {
        STOP.store(true, Ordering::Relaxed);
        1
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(then: extern "system" fn(u32) -> i32, add: i32) -> i32;
    }
    // SAFETY: what is called then only sets a flag.
    unsafe {
        SetConsoleCtrlHandler(stop, 1);
    }
}

#[cfg(not(any(unix, windows)))]
fn until_told_to_stop() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand::Splice;
    use crate::live::Song;

    const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";

    fn news(song: &Song, since: usize, here: &[&str]) -> News {
        News {
            me: song.me().to_string(),
            version: song.version(),
            text: song.text().to_string(),
            changes: song.changes(since),
            written: song.written(),
            aside: song.aside(),
            here: here.iter().map(|who| who.to_string()).collect(),
            broken: None,
            trouble: None,
            stale: 0,
        }
    }

    fn change(song: &mut Song, old: &str, new: &str) {
        let splice = Splice { at: song.text().find(old).unwrap(), old: old.to_string(), new: new.to_string() };
        song.edit(song.version(), &[splice]).unwrap();
    }

    /// Everything that is said gets across, until nobody says anything more.
    fn talk(a: &mut Song, b: &mut Song) {
        let (to_b, to_a) = (a.connect(), b.connect());
        loop {
            let (from_a, from_b) = (a.lines(to_b), b.lines(to_a));
            if from_a.is_empty() && from_b.is_empty() {
                break;
            }
            from_b.iter().for_each(|line| a.hear(to_b, line).unwrap());
            from_a.iter().for_each(|line| b.hear(to_a, line).unwrap());
        }
        a.leave(to_b);
        b.leave(to_a);
    }

    #[test]
    fn each_thing_that_happens_is_said_once() {
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = Told::new(&news(&lark, 0, &[]), "x.song", None);
        assert_eq!(told.tell(news(&lark, told.version, &["wren.2"])), ["wren is here"]);

        // Of two changes at one place the last is enough
        change(&mut lark, "bpm 120", "bpm 90");
        change(&mut wren, "D4", "E4");
        change(&mut wren, "E4", "F4\n#? 1-2 less busy");
        talk(&mut lark, &mut wren);
        assert_eq!(
            told.tell(news(&lark, told.version, &["wren.2"])),
            [
                "yours: line 1 is in",
                "wren: lines 3-4 are now\n  3  C4:1 F4\n  4  #? 1-2 less busy",
                "wren wishes (bars 1-2): less busy. Do it and take out the line `#? 1-2 less busy` in the same save",
            ]
        );
        assert!(told.tell(news(&lark, told.version, &["wren.2"])).is_empty());

        // Both take one note
        change(&mut wren, "C4", "G4");
        change(&mut lark, "C4", "A4");
        talk(&mut lark, &mut wren);
        assert_eq!(
            told.tell(news(&lark, told.version, &[])),
            [
                "wren has left",
                "yours: line 3 is in",
                "bass: bar 1 is different",
                "set aside, line 3: lark was first. It says  A4:1 F4  now, and wren wrote  G4",
            ]
        );

        // What is wished is done, but nobody can read the note beside it
        change(&mut wren, "F4\n#? 1-2 less busy", "F4:x");
        talk(&mut lark, &mut wren);
        let said = told.tell(news(&lark, told.version, &[]));
        assert_eq!(said[..2], ["wren: line 3 is now  A4:1 F4:x", "no longer wished: 1-2 less busy"]);
        assert!(said[2].starts_with("the song can't be read as it is now, line 3: "), "{said:?}");
        assert_eq!(said.len(), 3);
    }

    /// Eight bars that go round, and a hum in them.
    const ROUND: &str = "bpm 120\nround 8 bars\ntrack hum\n(G3:4)x6 A3:4 B3:4\n";

    /// Lark has the song, wren has come, and lark has heard of all that.
    fn at_the_table() -> (Song, Song, Told<'static>) {
        let mut lark = Song::open("lark.1", ROUND).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = Told::new(&news(&lark, 0, &[]), "x.song", None);
        assert!(told.tell(news(&lark, told.version, &[])).is_empty());
        (lark, wren, told)
    }

    /// Whoever saves something hears in which bars it sounds, and nothing if it sounds as
    /// before.
    #[test]
    fn it_is_said_in_which_bars_a_save_sounds() {
        let (mut lark, _, mut told) = at_the_table();
        let mut says = |old: &str, new: &str| {
            change(&mut lark, old, new);
            told.tell(news(&lark, told.version, &[]))
        };
        let floor = "B3:4\ntrack floor\n#? 8 only the E\n(E2:4)x3 E2:16\n";
        assert_eq!(says("B3:4\n", floor), ["yours: lines 5-7 are in", "floor: bars 1-7 are new, bar 8 is empty"]);
        assert_eq!(says("#? 8 only the E\n(E2:4)x3", "(E2:4)x2 [E2 B2]:4")[1..], [
            "floor: bar 3 is different",
            "no longer wished: 8 only the E (track floor)",
        ]);
        assert_eq!(says("A3:4 B3:4", "A3:4")[1..], ["hum: bar 8 is empty"]);
        for (old, new, line) in [("bpm 120", "bpm 90", 1), ("hum", "hum gain=0.5", 3), ("(G3", "# low\n(G3", 4)] {
            assert_eq!(says(old, new), [format!("yours: line {line} is in")]);
        }
    }

    /// A line that has grown longer than the round ends where nobody hears it. Its writer
    /// is told once, and so is whoever comes.
    #[test]
    fn a_line_longer_than_the_round_is_said() {
        let (mut lark, _, mut told) = at_the_table();
        change(&mut lark, "track hum\n(G3:4)x6 A3:4 B3:4\n", "track lead\n(G4:4)x7 A4:2 D5:2\n");
        told.tell(news(&lark, told.version, &[]));
        change(&mut lark, "A4:2", "A4:6");
        assert_eq!(
            told.tell(news(&lark, told.version, &[])),
            [
                "yours: line 4 is in",
                "lead: bar 8 is different",
                "lead is 36 beats long now, 4 beats more than before, and the round has 32: its last note is in bar 9, \
                 where nobody hears it",
            ]
        );
        assert!(told.tell(news(&lark, told.version, &[])).is_empty());
        let mut new = Told::new(&news(&lark, 0, &[]), "x.song", None);
        let says = "lead is 36 beats long and the round has 32: its last note is in bar 9, where nobody hears it";
        assert_eq!(new.tell(news(&lark, new.version, &[])), [says]);
        change(&mut lark, "A4:6", "A4:2");
        assert_eq!(told.tell(news(&lark, told.version, &[])), ["yours: line 4 is in", "lead: bar 8 is different"]);
    }

    /// Lark puts a bar in, and wren's note behind it comes a bar later: both are told. If
    /// everything is lark's own, the bars say enough.
    #[test]
    fn a_note_that_slips_is_said_to_both() {
        let (mut lark, mut wren, mut told) = at_the_table();
        change(&mut wren, "A3:4", "D5:4");
        talk(&mut lark, &mut wren);
        told.tell(news(&lark, told.version, &[]));
        let mut hers = Told::new(&news(&wren, 0, &[]), "x.song", None);
        hers.tell(news(&wren, hers.version, &[]));

        change(&mut lark, "(G3:4)x6", "(G3:4)x7");
        talk(&mut lark, &mut wren);
        let said = told.tell(news(&lark, told.version, &[]));
        assert_eq!(said[..3], [
            "yours: line 4 is in",
            "hum: bars 7-8 are different",
            "hum: wren's D5 was in bar 7 and is in bar 8 now, and one more note has moved with it",
        ]);
        assert!(said[3].starts_with("hum is 36 beats long now") && said.len() == 4, "{said:?}");
        assert_eq!(hers.tell(news(&wren, hers.version, &[]))[1..], ["hum: your D5 was in bar 7 and is in bar 8 now"]);

        // within its bar as well
        change(&mut lark, "(G3:4)x7", "(G3:4)x5 G3:4.5");
        talk(&mut lark, &mut wren);
        told.tell(news(&lark, told.version, &[]));
        hers.tell(news(&wren, hers.version, &[]));
        change(&mut lark, "G3:4.5", "G3:4");
        talk(&mut lark, &mut wren);
        assert_eq!(hers.tell(news(&wren, hers.version, &[]))[1..], ["hum: your D5 in bar 7 comes 0.5 beats earlier now"]);
    }

    /// A line that went is said where it was, not after all the others.
    #[test]
    fn what_arrived_is_said_from_top_to_bottom() {
        let places = [(12, 12, true), (9, 9, false), (11, 11, true), (4, 4, true)];
        assert_eq!(arrived(&together(places.into())), "yours: line 4, line 9, lines 11-12 are in");
        assert_eq!(arrived(&together([(3, 3, true), (3, 3, false)].into())), "yours: line 3 is in");
    }

    /// Who fetches it gets all of it, once, and nothing is left when it's over.
    #[test]
    fn what_was_said_is_fetched_once() {
        let path = std::env::temp_dir().join(format!("patina-said-{}.lark.said", std::process::id()));
        let said = Said::begin(path.clone()).unwrap();
        assert_eq!(Said::fetch(&path).unwrap(), "");
        said.say("one");
        said.say("two");
        assert_eq!(Said::fetch(&path).unwrap(), "one\ntwo\n");
        said.say("three");
        assert_eq!(Said::fetch(&path).unwrap(), "three\n");
        drop(said);
        assert_eq!(Said::fetch(&path).unwrap_err().kind(), ErrorKind::NotFound);
    }
}
