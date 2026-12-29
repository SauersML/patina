// `patina join x.song --as lark`: be one of those who write a song, with nothing
// but a text editor.
//
// Lark gets a file, x.lark.song. Whatever is saved there the others hear, and
// what they do appears in it. Here is said, a line each, what the others did, what
// of lark's has arrived, what all that does to the music (effect.rs), what was set
// aside and why, what can't be read, and what somebody wishes or asks (wish.rs). The
// same lines go to x.lark.said, where `--next` fetches them: an agent can't watch a
// program that runs, but it can start one that ends as soon as there is something new.
//
// With `--pipe` it is a cable instead: what the House says to somebody at the
// other end goes to stdout, and what they say comes from stdin.

use super::effect::{self, Hands};
use super::house::{can_come_back, House, News, FILE};
use super::journal::UNWRITTEN;
use super::wish::{wishes, About, Wish};
use super::{called, left, new_name, Aside, Change, Went};
use crate::hand::{Hand, Splice};
use crate::look::{tracks, Track};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const USAGE: &str = "\
patina join <x.song> --as <NAME>          write a song together with everyone who has
                                          it open, in a file of your own beside it,
                                          x.NAME.song. Leave it running: it says what
                                          the others do. Without --as you are an animal
patina join <x.song> --as <NAME> --next   wait until that one has said something new,
                                          say it and end (after 100 seconds anyway)
patina join <x.song> --pipe               the same for somebody elsewhere, line by line
                                          over stdin and stdout
patina join <x.song> --take <FILE>        put into the song what it doesn't have of
                                          x.before.song, which Patina has put beside it,
                                          and show it. The file goes then";
/// What somebody does within this time is said together.
const TOGETHER: Duration = Duration::from_millis(150);
/// By then it's in my own file. If not, it can't be written so soon, and it's said all the same.
const WRITTEN: Duration = Duration::from_secs(2);
/// How long to wait for a song that isn't there yet: it may come through a cable.
const PATIENCE: Duration = Duration::from_secs(60);
const NOW_AND_THEN: Duration = Duration::from_millis(200);
/// `--next` ends after so long, before whoever started it gives up on it.
const A_WHILE: Duration = Duration::from_secs(100);
/// And it gives the one that runs so long to begin.
const TO_BEGIN: Duration = Duration::from_secs(3);
/// If nobody fetches what was said, it begins anew after so many bytes.
const MOST_SAID: usize = 1 << 18;
/// How a line begins that says that something of one's own came in.
const YOURS: &str = "yours: ";
/// Said once, to whoever comes.
const WISHES: &str = "Everybody hears a wish at the same moment, so somebody else may already be doing it. If it \
                      leaves something open, choose. If whoever wished then writes the notes, theirs are the ones \
                      that were meant.";
/// If a save came to nothing.
const NOTHING: &str = "nothing of yours has arrived: your file was saved, and says nothing new. Look into it, \
                       and if what you wrote is missing, write it again";
/// If my text is refused, so long what the others do doesn't get into my file.
const LATER: &str = "that isn't in your file yet: it comes once you have corrected yours";
/// If what my file holds can't be written down.
const UNTIL: &str = "Until it can, nothing new comes into your file, but what you save there everyone hears";
/// So much of a line is said, of so many places, and so many lines of one.
const SHOWN: usize = 200;
const PLACES: usize = 8;
const LINES: usize = 12;

pub fn cli(args: &[String]) -> Result<(), String> {
    let (mut song, mut name, mut pipe, mut next, mut take) = (None, None, false, false, None);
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
            "--take" => take = Some(Path::new(args.next().ok_or("--take needs a file")?)),
            _ if arg.starts_with('-') || song.is_some() => return Err(format!("what is {arg}?\n{USAGE}")),
            _ => song = Some(Path::new(arg)),
        }
    }
    let song = song.ok_or(USAGE)?;
    match (pipe, next, name, take) {
        (true, false, None, None) => cable(song),
        (false, true, Some(name), None) => fetch(song, name),
        (false, false, name, None) => join(song, name),
        (false, false, None, Some(file)) => left::take(song, file).map(|said| println!("{}", said.join("\n"))),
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

/// Some may write only in the song's folder. If nothing can be written down nothing comes into their
/// file, so this says how they get another place for that.
fn with_a_way(why: String, song: &Path, name: Option<&str>) -> String {
    if !why.contains(UNWRITTEN) {
        return why;
    }
    let who = name.map_or(String::new(), |name| format!(" --as {name}"));
    let how = format!("PATINA_STATE=/a/folder/you/may/write patina join {}{who}", song.display());
    format!("{why}. To give it another folder for that, start `{how}`")
}

fn join(song: &Path, name: Option<&str>) -> Result<(), String> {
    // (or it has only given its place, and the new one is there in a moment)
    if !song.exists() && !can_come_back(song) {
        println!("{} isn't here yet. I wait for it for a minute", song.display());
    }
    let way = |why: String| with_a_way(why, song, name);
    let (house, own) = House::join(song, name, PATIENCE).map_err(way)?;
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
    said.say(WISHES);
    told.tell(house.news(version)).iter().for_each(|line| said.say(line));
    house.shown(told.version);
    while !STOP.load(Ordering::Relaxed) {
        if rang.recv_timeout(NOW_AND_THEN).is_ok() {
            std::thread::sleep(TOGETHER);
            let _ = rang.try_recv();
            // (whoever is told looks into their file at once, and writes from what it says)
            let since = Instant::now();
            let mut news = house.news(told.version);
            while !news.is_there && since.elapsed() < WRITTEN {
                std::thread::sleep(TOGETHER / 10);
                news = house.news(told.version);
            }
            told.tell(news).iter().for_each(|line| said.say(line));
            house.shown(told.version);
        }
    }
    house.leave().iter().for_each(|line| said.say(line));
    Ok(())
}

fn bell(house: &House) -> Receiver<()> {
    let (bell, rang) = sync_channel(1);
    house.on_news(move || {
        let _ = bell.try_send(());
    });
    rang
}

/// Everything that was said and not fetched yet, in x.lark.said. Its first line stays:
/// when something of lark's came in last, in seconds since 1970, and what.
struct Said(PathBuf);

impl Said {
    fn begin(path: PathBuf) -> Result<Self, String> {
        std::fs::write(&path, "\n").map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self(path))
    }

    fn say(&self, line: &str) {
        // (if nobody reads the one, there is still the other)
        let _ = writeln!(io::stdout(), "{line}");
        let _ = self.keep(line);
    }

    fn keep(&self, line: &str) -> io::Result<()> {
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        Self::change(&self.0, |last, said| {
            if let Some(what) = line.strip_prefix(YOURS).and_then(|line| line.split([':', '\n']).next()) {
                let lines = what.strip_suffix(" is in").or(what.strip_suffix(" are in"));
                *last = format!("{} {}", now(), lines.unwrap_or("something"));
            }
            if said.len() > MOST_SAID {
                said.clear();
            }
            said.push_str(line);
            said.push('\n');
        })
    }

    /// Fetch it, so that nobody is told twice, and with it when something of one's own
    /// came in last. Empty: nothing was said.
    fn fetch(path: &Path) -> io::Result<(String, String)> {
        Self::change(path, |last, said| (std::mem::take(said), came_last(last)))
    }

    /// Read both parts, change them and write them down, before anybody else does.
    fn change<T>(path: &Path, what: impl FnOnce(&mut String, &mut String) -> T) -> io::Result<T> {
        // (Windows neither locks nor shortens a file that is only open to append)
        let mut file = File::options().read(true).write(true).open(path)?;
        file.lock()?;
        let mut all = String::new();
        file.read_to_string(&mut all)?;
        let (last, said) = all.split_once('\n').unwrap_or_default();
        let (mut last, mut said) = (last.to_string(), said.to_string());
        let done = what(&mut last, &mut said);
        let new = format!("{last}\n{said}");
        if new != all {
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(new.as_bytes())?;
        }
        Ok(done)
    }
}

/// `of yours, line 79 came in last, 3 minutes ago`. Empty: nothing has yet.
fn came_last(last: &str) -> String {
    let Some((when, what)) = last.split_once(' ') else { return String::new() };
    let when = UNIX_EPOCH + Duration::from_secs(when.parse().unwrap_or(0));
    let ago = match SystemTime::now().duration_since(when).unwrap_or_default().as_secs() {
        s if s < 100 => format!("{s} seconds"),
        s => format!("{} minutes", (s + 30) / 60),
    };
    format!("of yours, {what} came in last, {ago} ago\n")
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
    let (since, mut was_there, mut of_yours) = (Instant::now(), false, String::new());
    while since.elapsed() < A_WHILE {
        match Said::fetch(&path) {
            Ok((said, last)) => {
                (was_there, of_yours) = (true, last);
                if !said.is_empty() {
                    let is_known = said.lines().any(|line| line.starts_with(YOURS));
                    print!("{said}{}", if is_known { "" } else { of_yours.as_str() });
                    return Ok(());
                }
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
    print!("nothing new for {} seconds\n{of_yours}", A_WHILE.as_secs());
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
    /// What went while no program of mine was there.
    went: Vec<Went>,
    saves: usize,
    /// It was said that nobody else is here.
    alone: bool,
    /// And how to ask how loud one's own track is.
    loud: bool,
    /// The song as it could be read last, to see whether all that everybody wrote
    /// can be read together.
    hand: Option<Hand>,
    unread: Option<String>,
    /// Since then I have changed something, and so has somebody else.
    mine: bool,
    others: bool,
    /// Which tracks are longer than the round, in words.
    over: BTreeSet<String>,
    /// What is wished, and by whom.
    wishes: BTreeMap<String, String>,
    /// The questions that stand in the song, and whether I asked.
    asked: BTreeMap<String, bool>,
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
            aside: news.aside.iter().map(|aside| aside.edit).filter(|edit| !news.unseen.contains(edit)).collect(),
            broken: None,
            trouble: None,
            left: None,
            stale: news.stale,
            went: news.went.clone(),
            saves: news.saves,
            alone: false,
            loud: false,
            hand: None,
            unread: None,
            mine: false,
            others: false,
            over: BTreeSet::new(),
            wishes: BTreeMap::new(),
            asked: BTreeMap::new(),
        }
    }

    /// Whoever writes in the song's own file has no other name.
    fn name<'b>(&'b self, who: &'b str) -> &'b str {
        if called(who) == "file" {
            &self.song
        } else {
            called(who)
        }
    }

    /// One line for each thing that is new, and each save of my own gets one, whatever
    /// came of it. (Where lines have changed, they come with it.)
    fn tell(&mut self, news: News) -> Vec<String> {
        let mut say = Vec::new();
        // Something was said about what I saved
        let mut answered = false;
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
        self.alone &= self.here.is_empty();

        // (together, however often each of them saved)
        let mut changes: Vec<(&str, BTreeSet<Place>)> = Vec::new();
        for change in news.changes.iter().filter(|change| !change.at.is_empty()) {
            let places = change.at.iter().map(|at| place(text, at));
            match changes.iter_mut().find(|(who, _)| *who == change.who) {
                Some((_, all)) => all.extend(places),
                None => changes.push((&change.who, places.collect())),
            }
        }
        let mut others = false;
        for (who, places) in changes {
            let places = together(places);
            if who == news.me {
                say.push(arrived(text, &places));
                answered = true;
                continue;
            }
            others = true;
            let who = self.name(who);
            say.extend(places.iter().take(PLACES).map(|place| format!("{who}: {}", describe(text, *place))));
            if places.len() > PLACES {
                say.push(format!("{who}: and {} more places, see your file", places.len() - PLACES));
            }
        }
        if others && news.broken.is_some() && news.broken == self.broken {
            say.push(LATER.to_string());
        }
        // (a wish or a question that goes is said below, words and all, as done or no longer asked: whoever
        // asked takes out the line with its answer, and that is nobody's loss)
        let words = |wish: String| wish.rsplit_once(" (").map_or(wish.clone(), |(words, _)| words.to_string());
        let now: BTreeSet<String> = wishes(text).iter().map(|wish| wish.to_string()).collect();
        let gone: BTreeSet<String> = self.wishes.keys().filter(|wish| !now.contains(*wish)).cloned().map(words).collect();
        let is_lost = |went: &&Went| !wishes(&went.was).into_iter().any(|wish| gone.contains(&words(wish.to_string())));
        let went = std::mem::take(&mut self.went);
        say.extend(went.iter().chain(&news.went).filter(is_lost).map(|went| self.lost(went)));
        say.extend(self.stays(&news.missed, text));
        if !answered && news.changes.iter().any(|change| change.yours) {
            say.push(format!("{YOURS}it came in, and somebody has changed it again since"));
            answered = true;
        }
        if answered && self.here.is_empty() && !self.alone {
            say.push(format!("nobody else is here now: it's in {}, and whoever comes finds it there", self.song));
            self.alone = true;
        }
        say.extend(sounds);

        let all = wishes(text);
        let mut there = BTreeMap::new();
        for wish in &all {
            if let Some(who) = self.wishes.get(&wish.to_string()) {
                there.insert(wish.to_string(), who.clone());
                continue;
            }
            let here = |at: &Range<usize>| at.start < wish.at.end && wish.at.start < at.end;
            let by = news.changes.iter().rev().find(|change| change.at.iter().any(here));
            let yours = by.is_some_and(|change| change.yours);
            let who = by.map_or("somebody", |change| self.name(&change.who));
            if !yours {
                say.push(self.wants(who, wish, text[wish.at.clone()].trim()));
            }
            there.insert(wish.to_string(), who.to_string());
            if wish.asks() {
                self.asked.insert(wish.words.clone(), yours);
            }
        }
        let is_answered = |gone: &str| {
            let mut asked = self.asked.keys().filter(|asked| gone.contains(asked.as_str()));
            asked.any(|asked| all.iter().any(|wish| wish.answer(asked).is_some()))
        };
        // Whoever has just taken a wish out has done it, if it wasn't their own
        let mut hands: Vec<&str> = news.changes.iter().map(|change| self.name(&change.who)).collect();
        hands.dedup();
        for (gone, by) in self.wishes.iter().filter(|(gone, _)| !there.contains_key(*gone) && !is_answered(gone)) {
            say.push(match hands[..] {
                _ if gone.contains('?') => format!("no longer asked: {gone}"),
                [who] if who == by => format!("no longer wished: {gone}"),
                // (it may have come in after they had read their file)
                [who] if who == called(&news.me) => {
                    format!("you took out this wish, so everybody takes it as done: {gone}. If it isn't, do it now")
                }
                [who] => format!("{who} has just done this wish: {gone}"),
                _ => format!("no longer wished: {gone}"),
            });
        }
        self.asked.retain(|asked, _| all.iter().any(|wish| wish.words.starts_with(asked.as_str())));
        self.wishes = there;

        for aside in news.aside.iter().filter(|aside| !self.aside.contains(&aside.edit)) {
            let yours = aside.who == news.me;
            let who = if yours { "you" } else { self.name(&aside.who) };
            answered |= yours;
            if aside.asks {
                let again = if yours { ". If you mean it, save it once more" } else { "" };
                say.push(format!("set aside: what {who} wrote takes the whole song away, so the song stays{again}"));
                continue;
            }
            match set_aside(text, aside, who, yours, aside.by == news.me) {
                None if yours => {
                    say.push(format!("what you wanted in line {} stands there already", place(text, &aside.at).0));
                }
                said => say.extend(said),
            }
        }
        self.aside = news.aside.iter().map(|aside| aside.edit).collect();
        if news.stale > self.stale {
            let why = "what you saved is what the song said before others changed it, so it does nothing";
            say.push(format!("{why}. If you want it back that way, save it once more"));
            self.stale = news.stale;
            answered = true;
        }
        if news.left != self.left {
            answered |= news.left.is_some();
            say.extend(news.left.clone());
            self.left = news.left;
        }

        let unanswered = news.saves > self.saves && !answered;
        self.saves = news.saves;
        match &news.broken {
            Some(why) if news.broken != self.broken || unanswered => {
                let how = "Nobody has heard this. Correct it and save again. Until then your file stays as you wrote \
                           it, without what the others change";
                say.push(format!("{why}. {how}"));
            }
            _ if unanswered => say.push(NOTHING.to_string()),
            _ => {}
        }
        self.broken = news.broken;
        if news.trouble != self.trouble {
            let better = || "that is all right again".to_string();
            let song = self.folder.unwrap_or(Path::new("")).join(&self.song);
            let way = |why: String| {
                let is_note = why.contains(UNWRITTEN);
                let why = if is_note { format!("{why}. {UNTIL}") } else { why };
                with_a_way(why, &song, Some(called(&news.me)))
            };
            say.push(news.trouble.clone().map_or_else(better, way));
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

    /// A line went that I had written, or somebody who has no name, so everybody hears it. All of it, for
    /// it may be nowhere else.
    fn lost(&self, went: &Went) -> String {
        let is_mine = went.whose.iter().any(|who| called(who) != FILE);
        let whose = if is_mine { "yours".to_string() } else { format!("saved in {}", self.song) };
        let who = self.name(&went.by);
        let now = went.now.as_ref().map_or("taken it out".to_string(), |now| format!("saved `{}` there", now.trim()));
        format!("line {} was `{}`, {whose}; {who} has {now}", went.line, went.was.trim())
    }

    /// My save lacks what somebody else has changed, though I had been told of it. An old
    /// copy, or I don't want it: only I know. So I hear what became of it.
    fn stays(&self, (save, missed): &(usize, Vec<Change>), text: &str) -> Vec<String> {
        let is_known = |change: &&Change| *save > self.saves && change.edit < self.version;
        let mut all: BTreeMap<&str, BTreeSet<Place>> = BTreeMap::new();
        for change in missed.iter().filter(is_known) {
            all.entry(&change.who).or_default().extend(change.at.iter().map(|at| place(text, at)));
        }
        let say = |(who, places): (&str, BTreeSet<Place>)| {
            let who = self.name(who);
            let had =
                "what you saved still had the old one. If you want the old one back, put back only that and save \
                       it twice: the first time it looks like an old copy";
            format!("{who}'s {}: {had}", numbers(&together(places), "stays", "stay"))
        };
        all.into_iter().filter(|(_, places)| !places.is_empty()).map(say).collect()
    }

    /// What somebody wishes, asks or answers, and what is to be done about it.
    fn wants(&self, who: &str, wish: &Wish, line: &str) -> String {
        let answers = self.asked.iter().find_map(|(asked, yours)| Some((asked, *yours, wish.answer(asked)?)));
        match answers {
            Some((asked, true, answer)) => {
                format!("{who} answers your question `{asked}`: {answer}. Now take out the line `{line}`")
            }
            Some((asked, false, answer)) => format!("{who} answers the question `{asked}`: {answer}"),
            None if wish.asks() => {
                let how = "If you know, write the answer behind it, in the same line";
                format!("{who} asks{} {how}: `{line} ...`", wished(wish))
            }
            None => {
                let others: Vec<&str> = self.here.iter().map(|who| called(who)).filter(|other| *other != who).collect();
                let too = match others[..] {
                    [] => String::new(),
                    [one] => format!(". {one} hears this too, and whoever saves first has done it"),
                    _ => ". The others hear this too, and whoever saves first has done it".to_string(),
                };
                format!("{who} wishes{}. Do it and take out the line `{line}` in the same save{too}", wished(wish))
            }
        }
    }

    /// What all that has changed does to the music, once it can be read.
    fn sounds(&mut self, now: Option<&Hand>, news: &News) -> Vec<String> {
        self.mine |= news.changes.iter().any(|change| change.yours);
        self.others |= news.changes.iter().any(|change| !change.yours);
        let Some(now) = now else { return Vec::new() };
        let places = |yours: bool| {
            let changes = news.changes.iter().filter(|change| change.yours == yours);
            changes.flat_map(|change| change.at.clone()).collect()
        };
        let hands = Hands {
            me: &news.me,
            mine: self.mine,
            others: self.others,
            my_places: places(true),
            their_places: places(false),
            written: &news.written,
        };
        let mut say = self.hand.as_ref().map_or(Vec::new(), |was| effect::said(was, now, &hands));
        let all = tracks(now);
        let is_own = |track: &&Track| !track.notes.is_empty() && track.notes.iter().all(|note| hands.wrote(note));
        if let Some(own) = all.iter().find(is_own).filter(|_| self.mine && !self.loud && all.len() > 1) {
            let file = Path::new(&self.song).with_extension(format!("{}.song", called(&news.me)));
            say.push(format!("how loud {} is beside the others: `patina listen {}`", own.name, file.display()));
            self.loud = true;
        }
        // (what nobody hears is news to whoever comes, to whoever did it and to whose it is)
        let mut over = BTreeSet::new();
        for track in all {
            let Some(long) = track.too_long(now) else { continue };
            let is_told = self.hand.is_none() || self.mine || track.unheard(now).any(|note| hands.wrote(note));
            if is_told && !self.over.contains(&long) {
                say.push(long.clone());
            }
            over.insert(long);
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

/// `yours: line 3 is in:  C4:1 D4`, and of several places each with its first line.
fn arrived(text: &str, places: &[Place]) -> String {
    let first = |(from, to, there): &Place| match (there, from == to) {
        (false, _) => "(something went)".to_string(),
        (true, true) => short(line(text, *from)),
        (true, false) => format!("{} ...", short(line(text, *from))),
    };
    let rows = match places {
        [place] => format!(":  {}", first(place)),
        _ => places.iter().take(PLACES).map(|place| format!("\n  {}  {}", place.0, first(place))).collect(),
    };
    format!("{YOURS}{} in{rows}", numbers(places, "is", "are"))
}

/// `line 3 is`, `lines 3-4, line 7 are`
fn numbers(places: &[Place], one: &str, more: &str) -> String {
    let named = |(from, to, _): &Place| if from == to { format!("line {from}") } else { format!("lines {from}-{to}") };
    let verb = if matches!(places, [(from, to, _)] if from == to) { one } else { more };
    format!("{} {verb}", places.iter().map(named).collect::<Vec<_>>().join(", "))
}

/// What somebody else has changed, with the line above and the one below:
///
///   line 4 is now
///     3  track bass
///   > 4  C4:1 F4
///     5  G4:4
fn describe(text: &str, (from, to, there): Place) -> String {
    let is_new = |n: &usize| there && (from..=to).contains(n);
    let row = |n: usize| format!("\n  {} {n}  {}", if is_new(&n) { '>' } else { ' ' }, short(line(text, n)));
    let above = from.saturating_sub(1).max(1);
    let mut rows: String = (above..=to).take(LINES + 1).map(row).collect();
    match to - from >= LINES {
        true => rows += "\n  ... the rest is in your file",
        false => rows.extend((to + 1..=text.lines().count().min(to + 1)).map(row)),
    }
    match (there, from == to) {
        (false, _) => format!("something went, and line {from} is now{rows}"),
        (true, true) => format!("line {from} is now{rows}"),
        (true, false) => format!("lines {from}-{to} are now{rows}"),
    }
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
    // (whoever saves in the song's own file has no name, so nobody else would know)
    let most = if yours || called(&aside.who) == FILE { all.len() } else { PLACES };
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
    let again = match yours {
        true => "\nWrite again what you still want".to_string(),
        false => format!("\n{who} knows it: nothing for you to do"),
    };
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
        About::Song => Some("whole song".to_string()),
        About::Part(name) => Some(format!("section {name}")),
        About::Track(name) => Some(format!("track {name}")),
        About::Phrase(name) => Some(format!("phrase {name}")),
    };
    let bars = wish.bars.map(|(a, b)| if a == b { format!("bar {a}") } else { format!("bars {a}-{b}") });
    let all: Vec<String> = about.into_iter().chain(bars).collect();
    format!(" ({}): {}", all.join(", "), wish.words)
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
mod trial;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand::Splice;
    use crate::live::Song;

    const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";
    /// Somebody who is here all the time and does nothing.
    const HERE: &[&str] = &["robin.3"];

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
            left: None,
            stale: 0,
            went: song.went(&(since.max(1)..song.version()).collect::<Vec<_>>()),
            unseen: Vec::new(),
            saves: 0,
            missed: (0, Vec::new()),
            is_there: true,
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
                "yours: line 1 is in:  bpm 90",
                "wren: lines 3-4 are now\n    2  track bass\n  > 3  C4:1 F4\n  > 4  #? 1-2 less busy",
                "bass: bar 1 is different",
                "wren wishes (whole song, bars 1-2): less busy. Do it and take out the line `#? 1-2 less busy` in the \
                 same save",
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
                "yours: line 3 is in:  A4:1 F4",
                "nobody else is here now: it's in x.song, and whoever comes finds it there",
                "yours stands, line 3: you were first, and what wren wrote there is set aside. What is saved at once \
                 goes in whole or not at all, so this isn't in:\n  3 now  A4:1 F4\n  3 wren  G4:1 F4\nwren knows it: \
                 nothing for you to do",
            ]
        );

        // What is wished is done, but nobody can read the note beside it
        change(&mut wren, "F4\n#? 1-2 less busy", "F4:x");
        talk(&mut lark, &mut wren);
        let said = told.tell(news(&lark, told.version, &[]));
        assert_eq!(
            said[..2],
            [
                "wren: line 3 is now\n    2  track bass\n  > 3  A4:1 F4:x",
                "no longer wished: 1-2 less busy (whole song)",
            ]
        );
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
        assert_eq!(told.tell(news(&lark, told.version, &[])), [""; 0]);
        file.outside(&format!("{BASS}E4 F4\n")).unwrap().unwrap();
        talk(&mut lark, &mut file);
        assert_eq!(
            told.tell(news(&lark, told.version, &[])),
            ["x.song: line 4 is now\n    3  C4:1 D4\n  > 4  E4 F4", "bass: bar 1 is different"]
        );
        file.outside(&BASS.replace("120", "90")).unwrap().unwrap();
        talk(&mut lark, &mut file);
        let said = told.tell(news(&lark, told.version, &[]));
        assert_eq!(said.len(), 4, "{said:?}");
        assert_eq!(said[0], "x.song: line 1 is now\n  > 1  bpm 90\n    2  track bass");
        assert!(said[1].starts_with("x.song: something went"), "{said:?}");
        // (and all of what went: whoever writes in the song's file has no name, so everybody hears it)
        assert_eq!(said[2], "line 4 was `E4 F4`, saved in x.song; x.song has taken it out");
        assert_eq!(said[3], "bass: bar 1 is different");
    }

    /// Two write nearly the same line in the same place, and the second hasn't read the first.
    /// It stands there once, and whoever was first hears what it says now. In a drum row the
    /// steps can all be others.
    #[test]
    fn whose_new_line_says_something_else_is_told() {
        for (text, first, second, above) in [
            (BASS, "C4:1 D4 E4 F4", "C4:1 D4 E4 G4", "C4:1 D4"),
            ("bpm 120\ntrack kit\nHH=x.x.x.x.\n", "BD=x...x...", "BD=..x...x.", "HH=x.x.x.x."),
        ] {
            let mut lark = Song::open("lark.1", text).unwrap();
            let mut wren = Song::join("wren.2");
            talk(&mut lark, &mut wren);
            // (their file has said both, one after the other)
            assert!(wren.save().is_some());
            let mut told = Told::new(&news(&lark, 0, HERE), "x.song", None);
            change(&mut lark, &format!("{above}\n"), &format!("{above}\n{first}\n"));
            talk(&mut lark, &mut wren);
            assert!(wren.save().is_some());
            told.tell(news(&lark, told.version, HERE));
            wren.outside(&format!("{text}{second}\n")).unwrap().unwrap();
            talk(&mut lark, &mut wren);
            assert_eq!(lark.text(), format!("{text}{second}\n"));
            let said = told.tell(news(&lark, told.version, HERE));
            assert_eq!(said[0], format!("wren: line 4 is now\n    3  {above}\n  > 4  {second}"));
        }
    }

    /// Three places in one save, and one of them was just taken: none of them is in, and
    /// all three are said. Without that one the other two are in.
    #[test]
    fn every_place_that_is_set_aside_is_said() {
        let text = "bpm 120\ntrack bass\nC4:1 D4 E4 F4\nG4:1 A4 B4 C5\nR:4\n";
        let mut lark = Song::open("lark.1", text).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = Told::new(&news(&wren, 0, HERE), "x.song", None);
        told.tell(news(&wren, told.version, HERE));
        change(&mut lark, "D4", "D5");
        let two = text.replace("A4", "A3").replace("R:4\n", "R:4\nC3:4\n");
        wren.outside(&two.replace("D4", "D3")).unwrap().unwrap();
        talk(&mut lark, &mut wren);
        assert_eq!(wren.text(), text.replace("D4", "D5"));
        let said = told.tell(news(&wren, told.version, HERE));
        assert_eq!(said.len(), 3, "{said:?}");
        assert_eq!(
            said[..2],
            [
                "lark: line 3 is now\n    2  track bass\n  > 3  C4:1 D5 E4 F4\n    4  G4:1 A4 B4 C5",
                "bass: bar 1 is different",
            ]
        );
        let rows: Vec<&str> = said[2].lines().collect();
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
        let said = told.tell(news(&wren, told.version, HERE));
        assert_eq!(said[0], "yours: line 4, line 6 are in\n  4  G4:1 A3 B4 C5\n  6  C3:4");
    }

    /// Whoever goes on writing in a text that was refused writes beside an old one.
    #[test]
    fn a_refused_text_is_without_what_the_others_change() {
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = Told::new(&news(&wren, 0, HERE), "x.song", None);
        told.tell(news(&wren, told.version, HERE));
        let refused = |song: &Song, since| News { broken: Some("line 3: no".into()), ..news(song, since, HERE) };
        let said = told.tell(refused(&wren, told.version));
        assert!(said.len() == 1 && said[0].ends_with("without what the others change"), "{said:?}");
        change(&mut lark, "D4", "F4");
        talk(&mut lark, &mut wren);
        let said = told.tell(refused(&wren, told.version));
        assert!(said[0].starts_with("lark: line 3 is now") && said[1] == LATER, "{said:?}");
        change(&mut lark, "F4", "D4");
        talk(&mut lark, &mut wren);
        assert!(!told.tell(news(&wren, told.version, HERE)).contains(&LATER.to_string()));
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

    /// Eight bars that go round, and a hum in them.
    const ROUND: &str = "bpm 120\nround 8 bars\ntrack hum\n(G3:4)x6 A3:4 B3:4\n";

    /// Lark has the song, wren has come, and lark has heard of all that.
    fn at_the_table() -> (Song, Song, Told<'static>) {
        let mut lark = Song::open("lark.1", ROUND).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = Told::new(&news(&lark, 0, HERE), "x.song", None);
        assert!(told.tell(news(&lark, told.version, HERE)).is_empty());
        (lark, wren, told)
    }

    /// Whoever saves something hears if it sounds in other bars than before, and else
    /// nothing. Only with the first track of their own they hear how to ask for its loudness.
    #[test]
    fn a_save_with_nothing_to_say_about_it_is_silent() {
        let (mut lark, _, mut told) = at_the_table();
        let mut says = |old: &str, new: &str| {
            change(&mut lark, old, new);
            told.tell(news(&lark, told.version, HERE))
        };
        let floor = "B3:4\ntrack floor\n#? 8 only the E\n(E2:4)x3 E2:16\n";
        assert_eq!(
            says("B3:4\n", floor),
            [
                "yours: lines 5-7 are in:  track floor ...",
                "floor: bars 1-7 are new, bar 8 is empty",
                "how loud floor is beside the others: `patina listen x.lark.song`",
            ]
        );
        let done = says("#? 8 only the E\n(E2:4)x3", "(E2:4)x2 [E2 B2]:4");
        assert_eq!(done[1..], ["no longer wished: 8 only the E (track floor)"]);
        assert_eq!(says("A3:4 B3:4", "A3:4")[1..], ["hum: bar 8 is empty"]);
        for (old, new, line) in [("bpm 120", "bpm 90", 1), ("hum", "hum gain=0.5", 3), ("(G3", "# low\n(G3", 4)] {
            let said = says(old, new);
            assert!(said.len() == 1 && said[0].starts_with(&format!("yours: line {line} is in:  ")), "{said:?}");
        }
    }

    /// A line that has grown longer than the round ends where nobody hears it. Its writer
    /// is told once, and so is whoever comes.
    #[test]
    fn a_line_longer_than_the_round_is_said() {
        let (mut lark, _, mut told) = at_the_table();
        change(&mut lark, "track hum\n(G3:4)x6 A3:4 B3:4\n", "track lead\n(G4:4)x7 A4:2 D5:2\n");
        told.tell(news(&lark, told.version, HERE));
        change(&mut lark, "A4:2", "A4:6");
        assert_eq!(
            told.tell(news(&lark, told.version, HERE)),
            [
                "yours: line 4 is in:  (G4:4)x7 A4:6 D5:2",
                "lead: your D5 was in bar 8 and is in bar 9 now",
                "lead is 36 beats long, 4 more than the round has: from bar 9 on it isn't heard",
            ]
        );
        assert!(told.tell(news(&lark, told.version, HERE)).is_empty());
        let mut new = Told::new(&news(&lark, 0, HERE), "x.song", None);
        let says = "lead is 36 beats long, 4 more than the round has: from bar 9 on it isn't heard";
        assert_eq!(new.tell(news(&lark, new.version, HERE)), [says]);
        change(&mut lark, "A4:6", "A4:2");
        let back = ["yours: line 4 is in:  (G4:4)x7 A4:2 D5:2", "lead: your D5 was in bar 9 and is in bar 8 now"];
        assert_eq!(told.tell(news(&lark, told.version, HERE)), back);
    }

    /// Lark puts a bar in, and wren's note behind it comes a bar later: both are told.
    #[test]
    fn a_note_that_slips_is_said_to_both() {
        let (mut lark, mut wren, mut told) = at_the_table();
        change(&mut wren, "A3:4", "D5:4");
        talk(&mut lark, &mut wren);
        told.tell(news(&lark, told.version, HERE));
        let mut wrens = Told::new(&news(&wren, 0, HERE), "x.song", None);
        wrens.tell(news(&wren, wrens.version, HERE));

        change(&mut lark, "(G3:4)x6", "(G3:4)x7");
        talk(&mut lark, &mut wren);
        let said = told.tell(news(&lark, told.version, HERE));
        assert_eq!(
            said,
            [
                "yours: line 4 is in:  (G3:4)x7 D5:4 B3:4",
                "hum: wren's D5 was in bar 7 and is in bar 8 now, and one more note has moved with it",
                "hum is 36 beats long, 4 more than the round has: from bar 9 on it isn't heard",
            ]
        );
        assert_eq!(
            wrens.tell(news(&wren, wrens.version, HERE))[1..],
            ["hum: bars 7-8 are different", "hum: your D5 was in bar 7 and is in bar 8 now",]
        );

        // within its bar as well
        change(&mut lark, "(G3:4)x7", "(G3:4)x5 G3:4.5");
        talk(&mut lark, &mut wren);
        told.tell(news(&lark, told.version, HERE));
        wrens.tell(news(&wren, wrens.version, HERE));
        change(&mut lark, "G3:4.5", "G3:4");
        talk(&mut lark, &mut wren);
        assert_eq!(
            wrens.tell(news(&wren, wrens.version, HERE))[1..],
            ["hum: bars 6-8 are different", "hum: your D5 in bar 7 comes 0.5 beats earlier now",]
        );
    }

    /// Who is asked can answer, who asked hears the answer, and nobody takes either for
    /// a wish.
    #[test]
    fn a_question_goes_to_all_and_the_answer_to_whoever_asked() {
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut larks = Told::new(&news(&lark, 0, HERE), "x.song", None);
        let mut wrens = Told::new(&news(&wren, 0, HERE), "x.song", None);
        larks.tell(news(&lark, larks.version, HERE));
        wrens.tell(news(&wren, wrens.version, HERE));

        change(&mut wren, "C4:1", "#? 1 is the D4 meant?\nC4:1");
        talk(&mut lark, &mut wren);
        assert_eq!(larks.tell(news(&lark, larks.version, HERE))[1..], [
            "wren asks (track bass, bar 1): is the D4 meant? If you know, write the answer behind it, in the same line: \
             `#? 1 is the D4 meant? ...`",
        ]);
        assert_eq!(wrens.tell(news(&wren, wrens.version, HERE)), ["yours: line 3 is in:  #? 1 is the D4 meant?"]);

        change(&mut lark, "meant?", "meant? yes");
        talk(&mut lark, &mut wren);
        assert_eq!(larks.tell(news(&lark, larks.version, HERE)), ["yours: line 3 is in:  #? 1 is the D4 meant? yes"]);
        assert_eq!(
            wrens.tell(news(&wren, wrens.version, HERE))[1..],
            ["lark answers your question `is the D4 meant?`: yes. Now take out the line `#? 1 is the D4 meant? yes`",]
        );

        change(&mut wren, "#? 1 is the D4 meant? yes\n", "");
        talk(&mut lark, &mut wren);
        let gone = "no longer asked: 1 is the D4 meant? yes (track bass)";
        assert_eq!(larks.tell(news(&lark, larks.version, HERE))[1..], [gone]);
    }

    /// Whoever takes the whole song away hears that it is still there, and how to go on.
    #[test]
    fn who_takes_the_whole_song_away_is_told() {
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        let mut told = [&lark, &wren].map(|song| Told::new(&news(song, 0, &[]), "x.song", None));
        lark.ask("").unwrap();
        talk(&mut lark, &mut wren);
        let what = "wrote takes the whole song away, so the song stays";
        let said = told[0].tell(news(&lark, told[0].version, &[]));
        assert_eq!(said, [format!("set aside: what you {what}. If you mean it, save it once more")]);
        assert_eq!(told[1].tell(news(&wren, told[1].version, &[])), [format!("set aside: what lark {what}")]);
    }

    /// A line of one's own that somebody else has changed or taken out is said once and in full, however
    /// long it is, and what stands there now. Whoever did that knows it, and so does everybody else.
    #[test]
    fn who_wrote_a_line_hears_all_of_it_when_it_goes() {
        let long = format!("# {}\n", "so many words ".repeat(40));
        let mut lark = Song::open("lark.1", BASS).unwrap();
        let mut wren = Song::join("wren.2");
        talk(&mut lark, &mut wren);
        change(&mut lark, "bpm 120\n", &format!("bpm 97\n{long}"));
        talk(&mut lark, &mut wren);
        let mut told = [&lark, &wren].map(|song| Told::new(&news(song, 0, HERE), "x.song", None));
        change(&mut wren, &long, "");
        change(&mut wren, "bpm 97", "bpm 143");
        talk(&mut lark, &mut wren);
        let says = |told: &mut Told, song: &Song| -> Vec<String> {
            let said = told.tell(news(song, told.version, HERE));
            said.into_iter().filter(|it| it.contains(" was `")).collect()
        };
        let mine = says(&mut told[0], &lark);
        let taken = format!("line 2 was `{}`, yours; wren has taken it out", long.trim());
        assert_eq!(mine, ["line 1 was `bpm 97`, yours; wren has saved `bpm 143` there".to_string(), taken]);
        assert!(says(&mut told[0], &lark).is_empty() && says(&mut told[1], &wren).is_empty());
    }

    /// Whoever was away hears what went meanwhile, and what they had seen going isn't said again.
    #[test]
    fn who_was_away_hears_what_went() {
        let mut file = Song::open("file.1", BASS).unwrap();
        let talks = |a: &mut Song, b: &mut Song| {
            let links = [a.connect(), b.connect()];
            let go_on = move |a: &mut Song, b: &mut Song| loop {
                let (from_a, from_b) = (a.lines(links[0]), b.lines(links[1]));
                if from_a.is_empty() && from_b.is_empty() {
                    break;
                }
                a.hear(links[0], &from_b.join("\n")).unwrap();
                b.hear(links[1], &from_a.join("\n")).unwrap();
            };
            go_on(a, b);
            go_on
        };
        let mut lark = Song::join("lark.2");
        let go_on = talks(&mut file, &mut lark);
        assert!(lark.unseen().is_empty(), "nobody has written down anything about lark");
        change(&mut lark, "bpm 120\n", "bpm 120\n# one\n# two\n");
        go_on(&mut file, &mut lark);
        lark.shown(Some(1), 0, lark.version());
        go_on(&mut file, &mut lark);
        change(&mut file, "# one\n", "");
        go_on(&mut file, &mut lark);
        assert_eq!(lark.went(&lark.unseen()).len(), 1);
        lark.shown(Some(1), 0, lark.version());
        lark.goodbye();
        go_on(&mut file, &mut lark);
        change(&mut file, "# two\n", "# three\n");
        let mut later = Song::join("lark.3");
        talks(&mut file, &mut later);
        let went = later.went(&later.unseen());
        let was: Vec<_> = went.iter().map(|went| (went.was.as_str(), went.now.as_deref())).collect();
        assert_eq!(was, [("# two", Some("# three"))]);
    }

    /// A line that went is said where it was, not after all the others.
    #[test]
    fn what_arrived_is_said_from_top_to_bottom() {
        let places = [(12, 12, true), (9, 9, false), (11, 11, true), (4, 4, true)];
        let text = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\n";
        let said = "yours: line 4, line 9, lines 11-12 are in\n  4  d\n  9  (something went)\n  11  k ...";
        assert_eq!(arrived(text, &together(places.into())), said);
        assert_eq!(arrived(text, &together([(3, 3, true), (3, 3, false)].into())), "yours: line 3 is in:  c");
    }

    /// Two hear the same wish. The one who comes second hears who has done it.
    #[test]
    fn who_has_done_a_wish_is_said() {
        let (mut lark, mut wren, _) = at_the_table();
        let mut wrens = Told::new(&news(&wren, 0, HERE), "x.song", None);
        wrens.tell(news(&wren, wrens.version, HERE));
        let mut robin = Song::join("robin.3");
        talk(&mut lark, &mut robin);
        let mut larks = Told::new(&news(&lark, 0, HERE), "x.song", None);
        change(&mut robin, "track hum", "#? 8 only the B\n\ntrack hum");
        talk(&mut lark, &mut robin);
        talk(&mut lark, &mut wren);
        let said = wrens.tell(news(&wren, wrens.version, &["robin.3", "lark.1"]));
        let wish =
            "robin wishes (whole song, bar 8): only the B. Do it and take out the line `#? 8 only the B` in the \
                    same save. lark hears this too, and whoever saves first has done it";
        assert_eq!(said.last().map(String::as_str), Some(wish));
        larks.tell(news(&lark, larks.version, HERE));
        change(&mut lark, "#? 8 only the B\n\n", "");
        let said = larks.tell(news(&lark, larks.version, HERE));
        let yours =
            "you took out this wish, so everybody takes it as done: 8 only the B (whole song). If it isn't, do it now";
        assert_eq!(said.last().map(String::as_str), Some(yours));
        talk(&mut lark, &mut wren);
        let said = wrens.tell(news(&wren, wrens.version, &["robin.3", "lark.1"]));
        assert_eq!(said.last().map(String::as_str), Some("lark has just done this wish: 8 only the B (whole song)"));
    }

    /// A save that is gone before anybody could read it, one that can't be read twice in
    /// a row, and one that arrives: each gets a line within five seconds. Whoever saves
    /// nothing hears nothing.
    #[test]
    fn no_save_is_met_with_silence() {
        let dir = std::env::temp_dir().join(format!("patina-silence-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("x.song");
        std::fs::write(&song, BASS).unwrap();
        let (house, own) = House::join(&song, Some("lark"), PATIENCE).unwrap();
        let mut told = Told::new(&house.news(0), "x.song", Some(&dir));
        let mut hears = |most: Duration| {
            let since = Instant::now();
            loop {
                let said = told.tell(house.news(told.version));
                if !said.is_empty() || since.elapsed() > most {
                    break said;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let (soon, quiet) = (Duration::from_secs(5), Duration::from_secs(3));
        assert_eq!(hears(quiet), [""; 0]);

        std::fs::write(&own, format!("{BASS}E4\n")).unwrap();
        std::fs::write(&own, BASS).unwrap();
        assert_eq!(hears(soon), [NOTHING]);
        assert_eq!(hears(quiet), [""; 0]);

        for end in ["", "# again\n"] {
            std::fs::write(&own, BASS.replace("D4", "D4:x") + end).unwrap();
            let said = hears(soon);
            assert!(said.len() == 1 && said[0].contains("Nobody has heard this"), "{end:?} {said:?}");
        }
        std::fs::write(&own, BASS.replace("D4", "E4")).unwrap();
        assert_eq!(hears(soon)[0], "yours: line 3 is in:  C4:1 E4");
        assert_eq!(hears(quiet), [""; 0]);
        drop(house);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// From the file nobody can tell whether lark has an old copy or doesn't want what robin
    /// did. So it stays, and lark hears that, unless lark hadn't heard of it before either.
    /// And the old one comes back in the way that is said there: if robin has changed a
    /// note, and if robin has added a line.
    #[test]
    fn a_save_without_what_somebody_else_did_says_that_it_stays_and_how_it_goes() {
        let robins = [("D4", "F4", format!("{BASS}E4\n"), 3), ("D4\n", "D4\nG4\n", BASS.replace("C4", "C3"), 4)];
        for (n, (old, new, larks, line)) in robins.into_iter().enumerate() {
            let dir = std::env::temp_dir().join(format!("patina-stays-{n}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let song = dir.join("x.song");
            std::fs::write(&song, BASS).unwrap();
            let (house, own) = House::join(&song, Some("lark"), PATIENCE).unwrap();
            let (robin, _) = House::join(&song, Some("robin"), PATIENCE).unwrap();
            let mut told = Told::new(&house.news(0), "x.song", Some(&dir));
            let mut hears = |what: &str| {
                let since = Instant::now();
                loop {
                    let said = told.tell(house.news(told.version));
                    if said.iter().any(|line| line.contains(what)) {
                        break said;
                    }
                    assert!(since.elapsed() < Duration::from_secs(5), "{what}: {said:?}");
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            let comes = |text: &str| {
                let since = Instant::now();
                while std::fs::read_to_string(&own).map_or(true, |own| own != text) {
                    assert!(since.elapsed() < Duration::from_secs(5), "{text}");
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            let stays = format!("robin's line {line} stays: what you saved still had the old one.");
            let splice = Splice { at: BASS.find(old).unwrap(), old: old.to_string(), new: new.to_string() };
            robin.edit(robin.news(0).version, &[splice]).unwrap().unwrap();
            hears(new.trim().lines().last().unwrap());
            comes(&BASS.replace(old, new));

            let before = house.news(0);
            std::fs::write(&own, &larks).unwrap();
            assert!(hears(YOURS).iter().any(|line| line.starts_with(&stays)));
            let both = larks.replace(old, new);
            comes(&both);
            assert_eq!(house.news(0).text, both);

            let mut late = Told::new(&before, "x.song", Some(&dir));
            late.version = 1;
            let said = late.tell(house.news(1));
            assert!(!said.iter().any(|line| line.starts_with(&stays)), "{said:?}");

            // Only that put back, and saved twice
            std::fs::write(&own, &larks).unwrap();
            hears("so it does nothing. If you want it back that way, save it once more");
            comes(&both);
            std::fs::write(&own, &larks).unwrap();
            hears(YOURS);
            assert_eq!(house.news(0).text, larks);
            drop((house, robin));
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// Who fetches it gets all of it, once, and nothing is left when it's over.
    #[test]
    fn what_was_said_is_fetched_once() {
        let path = std::env::temp_dir().join(format!("patina-said-{}.lark.said", std::process::id()));
        let said = Said::begin(path.clone()).unwrap();
        let fetch = || Said::fetch(&path).unwrap();
        assert_eq!(fetch(), (String::new(), String::new()));
        said.say("one");
        said.say("two");
        assert_eq!(fetch(), ("one\ntwo\n".to_string(), String::new()));
        // and what of one's own came in last stays known
        said.say("yours: line 3 is in:  C4:1 D4");
        assert_eq!(fetch().0, "yours: line 3 is in:  C4:1 D4\n");
        said.say("three");
        for what in ["three\n", ""] {
            let (said, last) = fetch();
            assert!(said == what && last.starts_with("of yours, line 3 came in last, "), "{said:?} {last:?}");
        }
        drop(said);
        assert_eq!(Said::fetch(&path).unwrap_err().kind(), ErrorKind::NotFound);
    }
}
