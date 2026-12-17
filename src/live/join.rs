// `patina join x.song --as lark`: be one of those who write a song, with nothing
// but a text editor.
//
// Lark gets a file, x.lark.song. Whatever is saved there the others hear, and
// what they do appears in it. Here is said, a line each, what the others did, what
// of lark's has arrived, what was set aside and why, what can't be read, and what
// somebody wishes (wish.rs). The same lines go to x.lark.said, where `--next`
// fetches them: an agent can't watch a program that runs, but it can start one that
// ends as soon as there is something new.
//
// With `--pipe` it is a cable instead: what the House says to somebody at the
// other end goes to stdout, and what they say comes from stdin.

use super::house::{House, News};
use super::wish::{wishes, About, Wish};
use super::{called, new_name, Aside};
use crate::hand::{Hand, Splice};
use std::collections::BTreeSet;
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
    left: Option<String>,
    stale: usize,
    unheard: Vec<(String, String)>,
    /// The song as it could be read last, to see whether all that everybody wrote
    /// can be read together.
    hand: Option<Hand>,
    unread: Option<String>,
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
            left: None,
            stale: news.stale,
            unheard: Vec::new(),
            hand: None,
            unread: None,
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
            let who = if yours { "you" } else { self.name(&aside.who) };
            if aside.asks {
                let again = if yours { ". If you mean it, save it once more" } else { "" };
                say.push(format!("set aside: what {who} wrote takes the whole song away, so the song stays{again}"));
                continue;
            }
            say.extend(set_aside(text, aside, who, yours, aside.by == news.me));
        }
        self.aside = news.aside.iter().map(|aside| aside.edit).collect();
        if news.stale > self.stale {
            let why = "what you saved is what the song said before others changed it, so it does nothing";
            say.push(format!("{why}. If you want it back that way, save it once more"));
            self.stale = news.stale;
        }
        if news.unheard != self.unheard {
            say.extend(self.missing(text, &news.unheard, &news.me));
            self.unheard = news.unheard;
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
        if news.left != self.left {
            say.extend(news.left.clone());
            self.left = news.left;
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

    /// What my own file didn't say when my last program was killed, if it's still in the song.
    fn missing(&self, text: &str, unheard: &[(String, String)], me: &str) -> Option<String> {
        let row = |(who, line): &(String, String)| {
            let n = 1 + text.lines().position(|it| it.trim_end() == line)?;
            let who = match called(who) {
                "" => "somebody",
                name if name == called(me) => "you",
                _ => self.name(who),
            };
            Some(format!("\n  {n} {who}  {}", short(line)))
        };
        let mut rows: Vec<String> = unheard.iter().filter_map(row).collect();
        let more = rows.len().saturating_sub(LINES);
        rows.truncate(LINES);
        if more > 0 {
            rows.push(format!("\n  and {more} more lines, see your file"));
        }
        let why = "when your last program was killed your file didn't say this, and it's in the song";
        let again = "If you had changed it or taken it out, do that once more";
        (!rows.is_empty()).then(|| format!("{why}:{}\n{again}", rows.concat()))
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

/// What was in the way, and every place that is set aside with it: whoever wrote there
/// has it nowhere else. If I was first, it's only so that I know. None: they wanted what is
/// there already.
fn set_aside(text: &str, aside: &Aside, who: &str, yours: bool, first: bool) -> Option<String> {
    let line = place(text, &aside.at).0;
    let why = match first && !yours {
        true => format!("yours stands, line {line}: you were first, and what {who} wrote there is set aside"),
        false => format!("set aside, line {line}: {}", aside.why),
    };
    if aside.puts.is_empty() && aside.lost.is_empty() {
        return Some(format!("{why}. {who} wanted to take something back"));
    }
    let all = wanted(text, &aside.puts);
    let most = if yours { all.len() } else { PLACES };
    let mut rows = String::new();
    for (n, now, new) in all.iter().take(most) {
        let or_nothing = |lines: &str| if lines.trim().is_empty() { "(nothing)".to_string() } else { lines.to_string() };
        for (i, line) in or_nothing(now).lines().enumerate() {
            rows += &format!("\n  {} now  {}", n + i, short(line));
        }
        or_nothing(new).lines().for_each(|line| rows += &format!("\n  {n} {who}  {line}"));
    }
    if all.len() > most {
        rows += &format!("\n  and {} more places", all.len() - most);
    }
    for lost in &aside.lost {
        let lost = if lost.trim().is_empty() { "(nothing)" } else { lost.trim() };
        rows += &format!("\n  what it was for isn't there any more, {who} wrote  {lost}");
    }
    let again = if yours { "\nWrite again what you still want" } else { "" };
    let whole = "What is saved at once goes in whole or not at all, so this isn't in";
    (!all.is_empty() || !aside.lost.is_empty()).then(|| format!("{why}. {whole}:{rows}{again}"))
}

/// What an edit wanted, as whole lines: the number of the first, what they say now and
/// what they would say. Where that is the same, there is nothing to say.
fn wanted(text: &str, puts: &[Splice]) -> Vec<(usize, String, String)> {
    // The lines, what has been put together for them, and up to where
    let mut all: Vec<(Range<usize>, String, usize)> = Vec::new();
    for put in puts {
        let end = put.at + put.old.len();
        let from = text[..put.at].rfind('\n').map_or(0, |i| i + 1);
        // (the end of a line belongs to the line)
        let last = end - usize::from(put.old.ends_with('\n'));
        let to = text[last..].find('\n').map_or(text.len(), |i| last + i).max(end);
        match all.last_mut() {
            Some((lines, new, done)) if from < lines.end || from == lines.start => {
                // (somebody may have put one word where these were two)
                *new += text.get(*done..put.at).unwrap_or(" ");
                *new += &put.new;
                (lines.end, *done) = (lines.end.max(to), end.max(*done));
            }
            _ => all.push((from..to, format!("{}{}", &text[from..put.at], put.new), end)),
        }
    }
    let whole = all.into_iter().map(|(lines, new, done)| {
        let n = 1 + text[..lines.start].matches('\n').count();
        let rest = text.get(done..lines.end).unwrap_or("");
        (n, text[lines].to_string(), new + rest)
    });
    whole.filter(|(_, now, new)| now.trim() != new.trim()).collect()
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
            aside: song.aside(),
            here: here.iter().map(|who| who.to_string()).collect(),
            broken: None,
            trouble: None,
            left: None,
            stale: 0,
            unheard: Vec::new(),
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
                "yours stands, line 3: you were first, and what wren wrote there is set aside. What is saved at once \
                 goes in whole or not at all, so this isn't in:\n  3 now  A4:1 F4\n  3 wren  G4:1 F4",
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

    /// Two have only the song's file, and the second takes out what the first has just
    /// written there: whoever is in the song is told so.
    #[test]
    fn what_goes_from_the_songs_file_is_said() {
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut file = Song::join("file.2");
        talk(&mut lark, &mut file);
        let mut told = Told::new(&news(&lark, 0, &[]), "x.song", None);
        file.outside(&format!("{BASS}E4 F4\n")).unwrap().unwrap();
        talk(&mut lark, &mut file);
        assert_eq!(told.tell(news(&lark, told.version, &[])), ["x.song: line 4 is now  E4 F4"]);
        file.outside(&BASS.replace("120", "90")).unwrap().unwrap();
        talk(&mut lark, &mut file);
        let said = told.tell(news(&lark, told.version, &[]));
        assert_eq!(said.len(), 2, "{said:?}");
        assert_eq!(said[0], "x.song: line 1 is now  bpm 90");
        assert!(said[1].starts_with("x.song: something went"), "{said:?}");
    }

    /// Three places in one save, and one of them was just taken: none of them is in, and
    /// all three are said. Without that one the other two are in.
    #[test]
    fn every_place_that_is_set_aside_is_said() {
        let text = "bpm 120\ntrack bass\nC4:1 D4 E4 F4\nG4:1 A4 B4 C5\nR:4\n";
        let mut lark = Song::open("lark.1", text).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = Told::new(&news(&wren, 0, &[]), "x.song", None);
        told.tell(news(&wren, told.version, &[]));
        change(&mut lark, "D4", "D5");
        let two = text.replace("A4", "A3").replace("R:4\n", "R:4\nC3:4\n");
        wren.outside(&two.replace("D4", "D3")).unwrap().unwrap();
        talk(&mut lark, &mut wren);
        assert_eq!(wren.text(), text.replace("D4", "D5"));
        let said = told.tell(news(&wren, told.version, &[]));
        assert_eq!(said.len(), 2, "{said:?}");
        assert_eq!(said[0], "lark: line 3 is now  C4:1 D5 E4 F4");
        let rows: Vec<&str> = said[1].lines().collect();
        assert!(rows[0].starts_with("set aside, line 3: lark was first. "), "{said:?}");
        assert_eq!(
            rows[1..],
            [
                "  3 now  C4:1 D5 E4 F4",
                "  3 you  C4:1 D3 E4 F4",
                "  4 now  G4:1 A4 B4 C5",
                "  4 you  G4:1 A3 B4 C5",
                "  6 now  (nothing)",
                "  6 you  C3:4",
                "Write again what you still want",
            ]
        );
        // The file has the song's text again, and there the two are written once more
        assert_eq!(wren.save(), Some(text.replace("D4", "D5").as_str()));
        wren.outside(&two.replace("D4", "D5")).unwrap().unwrap();
        assert_eq!(wren.text(), two.replace("D4", "D5"));
        assert_eq!(told.tell(news(&wren, told.version, &[])), ["yours: line 4, line 6 are in"]);
    }

    #[test]
    fn what_was_wanted_is_said_in_whole_lines() {
        let text = "bpm 120\nC4 D4 E4\nF4\nG4\n";
        let wants = |puts: &[(&str, &str, &str)]| {
            let put = |(before, old, new): &(&str, &str, &str)| {
                let at = text.find(before).unwrap() + before.len();
                assert!(text[at..].starts_with(old));
                Splice { at, old: old.to_string(), new: new.to_string() }
            };
            wanted(text, &puts.iter().map(put).collect::<Vec<_>>())
        };
        let is = |n: usize, now: &str, new: &str| (n, now.to_string(), new.to_string());
        // Two words of one line are one place, and one that is there already is none
        assert_eq!(wants(&[("0\n", "C4", "C5"), ("D4 ", "E4", "E5")]), [is(2, "C4 D4 E4", "C5 D4 E5")]);
        assert_eq!(wants(&[("0\n", "C4", "C4"), ("E4\n", "F4", "F5")]), [is(3, "F4", "F5")]);
        // A line that goes, one that comes before another, and one at the end
        assert_eq!(wants(&[("E4\n", "F4\n", "")]), [is(3, "F4\n", "")]);
        assert_eq!(wants(&[("E4\n", "", "A4\n")]), [is(3, "F4", "A4\nF4")]);
        assert_eq!(wants(&[("G4\n", "", "A4\n")]), [is(5, "", "A4\n")]);
        // Somebody has put one word where two were
        assert_eq!(wants(&[("E4\n", "F4", "A4"), ("E4\n", "F4", "B4")]), [is(3, "F4", "A4 B4")]);
    }

    /// Whoever takes the whole song away hears that it is still there, and how to go on.
    #[test]
    fn who_takes_the_whole_song_away_is_told() {
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = [&lark, &wren].map(|song| Told::new(&news(song, 0, &[]), "x.song", None));
        lark.ask("", false).unwrap();
        talk(&mut lark, &mut wren);
        let what = "wrote takes the whole song away, so the song stays";
        let said = told[0].tell(news(&lark, told[0].version, &[]));
        assert_eq!(said, [format!("set aside: what you {what}. If you mean it, save it once more")]);
        assert_eq!(told[1].tell(news(&wren, told[1].version, &[])), [format!("set aside: what lark {what}")]);
    }

    /// Whoever comes back after a kill hears once what their file didn't say, with what each
    /// line is now. What isn't there any more isn't said.
    #[test]
    fn what_was_missing_after_a_kill_is_said() {
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        change(&mut lark, "bpm 120\n", "bpm 120\n# lark\n");
        change(&mut wren, "D4\n", "D4\n# wren\n");
        talk(&mut lark, &mut wren);
        let mut told = Told::new(&news(&lark, 0, &[]), "x.song", None);
        let mut now = news(&lark, told.version, &[]);
        now.unheard = lark.lacks(BASS);
        now.unheard.push(("wren.1".to_string(), "# gone".to_string()));
        let said = told.tell(News { unheard: now.unheard.clone(), ..news(&lark, told.version, &[]) });
        assert_eq!(said.len(), 1, "{said:?}");
        let rows: Vec<&str> = said[0].lines().skip(1).collect();
        let again = "If you had changed it or taken it out, do that once more";
        assert_eq!(rows, ["  2 you  # lark", "  5 wren  # wren", again]);
        assert!(told.tell(now).is_empty());
        assert!(lark.lacks(lark.text()).is_empty());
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
