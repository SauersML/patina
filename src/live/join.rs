// `patina join x.song --as lark`: be one of those who write a song, with nothing
// but a text editor.
//
// Lark gets a file, x.lark.song. Whatever is saved there the others hear, and
// what they do appears in it. Here is said, in a line each, what the others did,
// what was set aside and why, what can't be read, and what somebody wishes:
// `#? 17-18 less busy` anywhere in the song.
//
// With `--pipe` it is a cable instead: what the House says to somebody at the
// other end goes to stdout, and what they say comes from stdin.

use super::called;
use super::house::{House, News};
use crate::hand::Hand;
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::Duration;

const USAGE: &str = "\
patina join <x.song> [--as <NAME>]   write a song together with everyone who has
                                     it open, in a file of your own: x.NAME.song
patina join <x.song> --pipe          the same for somebody elsewhere, line by line
                                     over stdin and stdout";
/// What somebody does within this time is said together.
const TOGETHER: Duration = Duration::from_millis(150);
/// How long to wait for a song that isn't there yet: it may come through a cable.
const PATIENCE: Duration = Duration::from_secs(60);
const NOW_AND_THEN: Duration = Duration::from_millis(200);
/// So much of a line is said, and of so many places.
const SHOWN: usize = 100;
const PLACES: usize = 3;

pub fn cli(args: &[String]) -> Result<(), String> {
    let (mut song, mut name, mut pipe) = (None, None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--as" => name = Some(args.next().ok_or("--as needs a name")?.as_str()),
            "--pipe" => pipe = true,
            _ if arg.starts_with('-') || song.is_some() => return Err(format!("what is {arg}?\n{USAGE}")),
            _ => song = Some(Path::new(arg)),
        }
    }
    let song = song.ok_or(USAGE)?;
    if pipe { cable(song) } else { join(song, name) }
}

fn cable(song: &Path) -> Result<(), String> {
    let house = House::cable(song, std::io::stdin(), std::io::stdout())?;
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
    let news = bell(&house);
    until_told_to_stop();
    let me = house.name();
    println!("You are {}, and your file is {}", called(&me), own.display());
    println!("What you save there the others hear, and what they do appears in it. Ctrl-C ends it");
    let first = house.news(0);
    let mut told = Told::new(&first, &own.display().to_string(), song.parent());
    told.tell(house.news(first.version)).iter().for_each(|line| println!("{line}"));
    while !STOP.load(Ordering::Relaxed) {
        if news.recv_timeout(NOW_AND_THEN).is_ok() {
            std::thread::sleep(TOGETHER);
            let _ = news.try_recv();
            told.tell(house.news(told.version)).iter().for_each(|line| println!("{line}"));
        }
    }
    Ok(())
}

fn bell(house: &House) -> Receiver<()> {
    let (bell, news) = sync_channel(1);
    house.on_news(move || drop(bell.try_send(())));
    news
}

/// What has been said already.
struct Told<'a> {
    version: usize,
    own: String,
    folder: Option<&'a Path>,
    here: BTreeSet<String>,
    aside: BTreeSet<usize>,
    broken: Option<String>,
    trouble: Option<String>,
    /// The song as it could be read last, to see whether all that everybody wrote
    /// can be read together.
    hand: Option<Hand>,
    unread: Option<String>,
    wishes: BTreeSet<String>,
}

impl<'a> Told<'a> {
    /// What was there before is not new: only who is here, what somebody wishes,
    /// and whether something is wrong.
    fn new(news: &News, own: &str, folder: Option<&'a Path>) -> Self {
        Self {
            version: news.version,
            own: own.to_string(),
            folder,
            here: BTreeSet::new(),
            aside: news.aside.iter().map(|aside| aside.edit).collect(),
            broken: None,
            trouble: None,
            hand: None,
            unread: None,
            wishes: BTreeSet::new(),
        }
    }

    /// One line for each thing that is new.
    fn tell(&mut self, news: News) -> Vec<String> {
        let mut say = Vec::new();
        let text = &news.text;
        let here: BTreeSet<String> = news.here.into_iter().collect();
        say.extend(here.difference(&self.here).map(|who| format!("{} is here", called(who))));
        say.extend(self.here.difference(&here).map(|who| format!("{} has left", called(who))));
        self.here = here;

        // (a line for each of them, however often they saved)
        let mut changes: Vec<(&str, BTreeSet<Place>)> = Vec::new();
        for change in news.changes.iter().filter(|change| !change.yours && !change.at.is_empty()) {
            let places = change.at.iter().map(|at| place(text, at));
            match changes.iter_mut().find(|(who, _)| *who == change.who) {
                Some((_, all)) => all.extend(places),
                None => changes.push((&change.who, places.collect())),
            }
        }
        for (who, places) in changes {
            let (who, places) = (called(who), together(places));
            let mut parts: Vec<String> = places.iter().take(PLACES).map(|place| describe(text, *place)).collect();
            if places.len() > PLACES {
                parts.push(format!("and {} more places", places.len() - PLACES));
            }
            say.push(format!("{who}: {}", parts.join("; ")));
        }

        let wishes: BTreeSet<String> = text.lines().filter_map(wish).map(String::from).collect();
        for wished in wishes.difference(&self.wishes) {
            let n = 1 + text.lines().position(|line| wish(line) == Some(wished.as_str())).unwrap_or(0);
            say.push(format!("somebody wishes, in line {n}: {wished} (whoever does it takes that line out)"));
        }
        self.wishes = wishes;

        for aside in news.aside.iter().filter(|aside| !self.aside.contains(&aside.edit)) {
            let yours = aside.who == news.me;
            let (n, ..) = place(text, &aside.at);
            let whose = if yours { "your".to_string() } else { format!("{}'s", called(&aside.who)) };
            let what = match short(aside.wanted.trim()) {
                gone if gone.is_empty() => format!("{whose} wish to take something out of line {n}"),
                wanted => format!("{whose} `{wanted}` in line {n}"),
            };
            let again = if yours { ". If you still want it, save it once more" } else { "" };
            say.push(format!("set aside: {what}, for {}. It says `{}` now{again}", aside.why, short(line(text, n))));
        }
        self.aside = news.aside.iter().map(|aside| aside.edit).collect();

        if news.broken != self.broken {
            let own = &self.own;
            say.extend(news.broken.as_ref().map(|why| {
                format!("what you saved in {own} can't be read, {why}. Nobody has heard it. Mend it and save again")
            }));
            self.broken = news.broken;
        }
        if news.trouble != self.trouble {
            let better = || "that is all right again".to_string();
            say.push(news.trouble.clone().unwrap_or_else(better));
            self.trouble = news.trouble;
        }
        let read = match &self.hand {
            Some(hand) => hand.again(text),
            None => Hand::read(text, self.folder),
        };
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
}

/// The first and last line of a place, and whether something is there.
type Place = (usize, usize, bool);

fn place(text: &str, at: &Range<usize>) -> Place {
    let line = |at: usize| 1 + text.as_bytes()[..at.min(text.len())].iter().filter(|b| **b == b'\n').count();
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
    all
}

/// `17-18 less busy`, if this line is a wish.
fn wish(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix("#?").map(str::trim)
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

fn describe(text: &str, (from, to, there): Place) -> String {
    let now = short(line(text, from));
    match (there, to - from) {
        (false, _) => format!("something went, and line {from} is now `{now}`"),
        (true, 0) => format!("line {from} is now `{now}`"),
        (true, _) => format!("lines {from}-{to} have changed, from `{now}` on"),
    }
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
            aside: song.aside(),
            here: here.iter().map(|who| who.to_string()).collect(),
            broken: None,
            trouble: None,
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
    fn each_thing_the_others_do_is_said_once() {
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = Told::new(&news(&lark, 0, &[]), "x.lark.song", None);
        assert_eq!(told.tell(news(&lark, told.version, &["wren.2"])), ["wren is here"]);

        // My own changes I know, and of two at one place the last is enough
        change(&mut lark, "bpm 120", "bpm 90");
        change(&mut wren, "D4", "E4");
        change(&mut wren, "E4", "F4\n#? 1-2 less busy");
        talk(&mut lark, &mut wren);
        assert_eq!(
            told.tell(news(&lark, told.version, &["wren.2"])),
            [
                "wren: lines 3-4 have changed, from `C4:1 F4` on",
                "somebody wishes, in line 4: 1-2 less busy (whoever does it takes that line out)",
            ]
        );
        assert!(told.tell(news(&lark, told.version, &["wren.2"])).is_empty());

        // What of mine was set aside, and for whom
        change(&mut wren, "C4", "G4");
        change(&mut lark, "C4", "A4");
        talk(&mut lark, &mut wren);
        let said = told.tell(news(&lark, told.version, &[]));
        assert_eq!(said[0], "wren has left");
        let aside: Vec<_> = said.iter().filter(|line| line.starts_with("set aside")).collect();
        let [aside] = aside[..] else { panic!("{said:?}") };
        assert!(aside.contains("in line 3") && aside.contains("was there first"), "{aside}");

        // Each can be read alone, but not both
        change(&mut wren, "F4", "F4:x");
        talk(&mut lark, &mut wren);
        let said = told.tell(news(&lark, told.version, &[]));
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[1].starts_with("the song can't be read as it is now, line 3: "), "{said:?}");
    }
}
