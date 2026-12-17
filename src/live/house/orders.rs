//! Every order in which somebody saves a song's file while a House has it.
//!
//! A House does a few steps at its file, and somebody who saves has steps of their
//! own. Here the House stops before each of its steps (disk.rs), and whoever saves
//! does none, one or more of theirs there, in every way there is. The House may
//! also leave, or be killed at any of these stops, and then the next one has the
//! file.
//!
//! Nothing here knows how a House goes about it. What counts is the end: each
//! change is in the song, or was built on by somebody who had read it, or is set
//! aside, or lies in a file with a name. What doesn't is printed with its order.
//!
//! No threads, no waiting, no chance: clock and files are the test's own. Two stops count
//! as the same if the step, all files and what everybody has done are the same,
//! and those who save are asked at the first two of them only.

use super::*;
use crate::live::disk::{self, files, follow, forget, Files, Inside, Step};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

const FILE_AT: &str = "x.song";
const SONG: &str = "bpm 120\ntrack bass\nC4:1 D4\n# one\n# two\n# three\n# four\n# shared\n";
const PLACES: [&str; 4] = ["# one\n", "# two\n", "# three\n", "# four\n"];
const CROW: usize = 0;
const LARK: usize = 1;
const NEWT: usize = 2;
/// So long an editor has a file open at most, and one that lingers at least.
const OPEN: Duration = Duration::from_millis(150);
const LINGER: Duration = Duration::from_millis(2500);

/// How somebody saves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// Opens the file, and later empties it and writes.
    Slowly,
    /// Opens and empties it, and later writes.
    InPlace,
    /// The same, but two and a half seconds later.
    Lingers,
    /// Puts a new file where it was.
    Beside,
}

/// And what they change.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// A line more, where nobody else puts one.
    Adds,
    /// The line that others change too.
    Changes,
    /// All of it: another song.
    Another,
    /// All of it, and nothing comes instead.
    Nothing,
}
use How::*;
use What::*;

type Saves = &'static [(How, What)];

#[derive(Clone, Copy, Debug)]
struct Plan {
    /// Two files can change places on this disk.
    swaps: bool,
    /// What each of those with an editor saves, one after the other.
    editors: &'static [Saves],
    /// Who writes something from a window, and before which look.
    says: &'static [(usize, What, usize)],
    /// The first House looks so often, and then it leaves or stays.
    looks: usize,
    leaves: bool,
    /// It may be killed.
    dies: bool,
    /// newt comes after the last of these looks, and is next.
    arrives: bool,
    /// It isn't the song's file but somebody's own, and they come back.
    own: bool,
    /// Everybody ends with it, and opens the song again.
    alone: bool,
}

fn song() -> Option<String> {
    files(|files| files.text(FILE_AT.as_ref()))
}

fn inside(file: &Inside) -> String {
    String::from_utf8(file.borrow().0.clone()).unwrap()
}

/// `text` with this change. None: it isn't that song.
fn changed(text: &str, what: What, token: &str, place: usize) -> Option<String> {
    let at = PLACES[place];
    let shared = || text.lines().find(|line| line.starts_with("# shared"));
    match what {
        Adds => text.contains(at).then(|| text.replace(at, &format!("{at}# {token}\n"))),
        Changes => shared().map(|line| text.replace(line, &format!("# shared {token}"))),
        Another => (!text.is_empty()).then(|| format!("bpm 90\ntrack lead\nE5:1 G5\n# {token}\n")),
        Nothing => (!text.is_empty()).then(String::new),
    }
}

/// One order: which way was taken wherever there was more than one.
#[derive(Default)]
struct Order {
    taken: Vec<u8>,
    of: Vec<u8>,
    story: Vec<String>,
}

impl Order {
    fn choose(&mut self, ways: usize) -> usize {
        let at = self.of.len();
        self.of.push(ways as u8);
        if at == self.taken.len() {
            self.taken.push(0);
        }
        let way = usize::from(self.taken[at]);
        assert!(way < ways, "the same order went another way: {}", self.story.join("\n"));
        way
    }
}

/// A change that somebody has made.
struct Made {
    token: String,
    /// What they had read, and what it was with their change.
    read: String,
    text: String,
    /// A House has read it.
    seen: bool,
    /// Another editor has written over it before that, or had put this file away.
    over: bool,
}

#[derive(Default)]
struct Editor {
    done: usize,
    /// What it has read last, and what it's about to save.
    read: Option<String>,
    text: Option<String>,
    open: Option<(Inside, disk::Instant)>,
}

/// What is on the table: the editors, and the letters from the House.
struct Table {
    plan: Plan,
    order: Order,
    editors: Vec<Editor>,
    made: Vec<Made>,
    /// The files in whose place an editor has put another one.
    gone: Vec<Inside>,
    stops: HashMap<(String, u64), u32>,
    /// To crow, to lark and to newt.
    letters: [Option<Receiver<String>>; 3],
    kept: [String; 3],
    may_die: bool,
    /// When it was killed, and the files as they were then.
    died: Option<(disk::Instant, Files)>,
    /// Nobody is asked any more: what is under way is done.
    hurry: bool,
    /// It hasn't begun yet.
    asleep: bool,
}

impl Table {
    fn tell(&mut self, what: String) {
        self.order.story.push(what);
    }

    fn is_open(&self, i: usize, least: Duration) -> bool {
        self.editors[i].open.as_ref().is_some_and(|(_, since)| since.elapsed() >= least)
    }

    /// Is there something this editor could do here that it couldn't before?
    fn can_save(&self, i: usize) -> bool {
        let editor = &self.editors[i];
        let Some((how, _)) = self.plan.editors[i].get(editor.done) else { return false };
        match (&editor.text, &editor.open) {
            (None, _) => song().is_some_and(|now| editor.read.as_ref() != Some(&now)),
            (Some(_), _) => *how != Lingers || self.editors[i].open.is_none() || self.is_open(i, LINGER),
        }
    }

    /// This is written where `before` stood. If that was somebody's, and no House has
    /// read it, nobody can know of it any more.
    fn over(&mut self, before: &str, read: &str, text: &str) {
        for made in &mut self.made {
            let was = |text: &str| text.contains(&made.token[..]);
            made.over |= !made.seen && was(before) && !was(text) && !was(read);
        }
    }

    /// The editor's next step.
    fn save(&mut self, i: usize) {
        let who = format!("                    editor {}", i + 1);
        let (how, what) = self.plan.editors[i][self.editors[i].done];
        let token = format!("e{}{}", i + 1, self.editors[i].done + 1);
        let Some(text) = self.editors[i].text.clone() else {
            let Some(now) = song() else { return };
            let place = 2 + i.max(self.editors[i].done);
            self.editors[i].text = changed(&now, what, &token, place);
            self.editors[i].read = Some(now);
            return self.tell(format!("{who} reads"));
        };
        let read = self.editors[i].read.clone().unwrap();
        let mut over = false;
        match (how, self.editors[i].open.take()) {
            (Beside, _) => {
                self.over(&song().unwrap_or_default(), &read, &text);
                self.gone.extend(files(|files| files.all.get(Path::new(FILE_AT)).cloned()));
                files(|files| files.put(FILE_AT.as_ref(), text.as_bytes()));
                self.tell(format!("{who} puts a new file there: {token}"));
            }
            (_, None) => {
                let file = files(|files| files.open(FILE_AT.as_ref()));
                if how != Slowly {
                    self.over(&inside(&file), &read, "");
                    files(|files| files.fill(&file, b""));
                }
                self.editors[i].open = Some((file, disk::Instant::now()));
                return self.tell(format!("{who} {} the file", if how == Slowly { "opens" } else { "empties" }));
            }
            (_, Some((file, _))) => {
                self.over(&inside(&file), &read, &text);
                files(|files| files.fill(&file, text.as_bytes()));
                over = self.gone.iter().any(|gone| Rc::ptr_eq(gone, &file));
                self.tell(format!("{who} writes: {token}"));
            }
        }
        if what != Nothing {
            self.made.push(Made { token, read, text, seen: false, over });
        }
        self.editors[i] = Editor { done: self.editors[i].done + 1, ..Editor::default() };
    }

    /// What the House has told them so far.
    fn take(&mut self, who: usize) -> String {
        let mut all = std::mem::take(&mut self.kept[who]);
        all.extend(self.letters[who].iter().flat_map(|letters| letters.try_iter()));
        all
    }

    /// The House does nothing more. What it still does is done in a copy that
    /// nobody looks at.
    fn die(&mut self) {
        self.tell("KILLED".to_string());
        self.kept = [CROW, LARK, NEWT].map(|who| self.take(who));
        self.letters = Default::default();
        let left = files(|files| {
            let copy = files.copy();
            std::mem::replace(files, copy)
        });
        (self.died, self.may_die) = (Some((disk::Instant::now(), left)), false);
    }

    /// What is in all the files, and what everybody has done.
    fn state(&self) -> u64 {
        // (the hidden ones have the time in their names)
        let name = |path: &Path| path.to_string_lossy().strip_prefix('.').map_or(path.to_string_lossy().into_owned(), |_| String::new());
        let mut all: Vec<_> = files(|files| files.all.iter().map(|(path, file)| (name(path), file.borrow().0.clone())).collect());
        all.sort();
        let does = |editor: &Editor| (editor.done, editor.read.clone(), editor.text.is_some(), editor.open.is_some());
        let all = format!("{all:?} {} {:?}", self.made.len(), self.editors.iter().map(does).collect::<Vec<_>>());
        crate::live::lines::hash(all.as_bytes())
    }

    fn hear(&mut self, step: Step) {
        if self.died.is_some() || self.asleep {
            return;
        }
        let step = match step {
            Step::Before(step) => step.to_string(),
            Step::Read(text) => {
                let text = String::from_utf8_lossy(text);
                return self.made.iter_mut().filter(|made| text.contains(&made.token[..])).for_each(|made| made.seen = true);
            }
        };
        let all = 0..self.editors.len();
        for i in all.clone() {
            let lingers = self.plan.editors[i].get(self.editors[i].done).is_some_and(|(how, _)| *how == Lingers);
            while self.is_open(i, OPEN) && !lingers || self.hurry && self.can_save(i) {
                self.save(i);
            }
        }
        let times = self.stops.entry((step.clone(), self.state())).or_default();
        *times += 1;
        if *times <= 2 && !self.hurry {
            loop {
                let can: Vec<_> = all.clone().filter(|i| self.can_save(*i)).collect();
                let ways = 1 + can.len() + usize::from(self.may_die);
                match if ways > 1 { self.order.choose(ways) } else { 0 } {
                    0 => break,
                    way if way <= can.len() => self.save(can[way - 1]),
                    _ => return self.die(),
                }
            }
        }
        self.tell(format!("the House {step}"));
    }
}

/// Everybody who has the song open. crow's is the place where the next one has the
/// file, unless newt has come, and crow hears everything one look later than lark,
/// and is heard so. If the file is somebody's own, crow has the song.
struct Play {
    table: Rc<RefCell<Table>>,
    host: Host,
    guests: [Host; 3],
    /// Their links, at the House's end and at their own, and what they say.
    links: [Option<(usize, usize, Receiver<String>)>; 3],
    late: Option<String>,
    own: bool,
    alone: bool,
    said: usize,
    looks: usize,
}

fn link(inner: &Inner) -> (usize, Receiver<String>) {
    let (to_them, lines) = channel();
    let mut room = inner.room.lock();
    let link = room.song.connect();
    room.ways.push((link, to_them));
    inner.send(&mut room);
    (link, lines)
}

impl Play {
    fn meet(&mut self, who: usize) {
        let (theirs, letters) = link(&self.host.inner);
        let (ours, answers) = link(&self.guests[who].inner);
        self.table.borrow_mut().letters[who] = Some(letters);
        self.links[who] = Some((theirs, ours, answers));
        self.talk(who);
    }

    /// Both hear what the other says, until nobody says anything more.
    fn talk(&mut self, who: usize) {
        while let Some((theirs, ours, answers)) = &self.links[who] {
            let heard = self.table.borrow_mut().take(who);
            let nothing = heard.is_empty();
            if !nothing {
                self.guests[who].heed(Word::Heard(*ours, heard));
            }
            let lines: String = answers.try_iter().collect();
            if self.is_dead() || nothing && lines.is_empty() {
                return;
            }
            self.host.heed(Word::Heard(*theirs, lines));
        }
    }

    /// Before a look: who has something to say says it, and letters arrive.
    fn letters(&mut self) {
        let says = self.table.borrow().plan.says;
        while let Some((who, what, _)) = says.get(self.said).filter(|(.., look)| *look <= self.looks) {
            self.said += 1;
            let token = format!("{}{}", ["c", "l"][*who], self.said);
            let guest = &self.guests[*who].inner;
            let read = guest.room.lock().song.text().to_string();
            let Some(text) = changed(&read, *what, &token, *who) else { continue };
            let splice = Splice { at: 0, old: read.clone(), new: text.clone() };
            guest.act(|song| song.edit(song.version(), &[splice])).unwrap().unwrap();
            let mut table = self.table.borrow_mut();
            table.tell(format!("          {} writes from a window: {token}", ["crow", "lark"][*who]));
            table.made.push(Made { token, read, text, seen: true, over: false });
        }
        self.talk(LARK);
        self.talk(NEWT);
        let Some(late) = self.late.take() else { return self.talk(CROW) };
        let Some((theirs, ours, answers)) = &self.links[CROW] else { return };
        if !late.is_empty() {
            self.host.heed(Word::Heard(*theirs, late));
        }
        let heard = self.table.borrow_mut().take(CROW);
        if !heard.is_empty() {
            self.guests[CROW].heed(Word::Heard(*ours, heard));
        }
        self.late = Some(answers.try_iter().collect());
    }

    fn look(&mut self) {
        self.letters();
        self.looks += 1;
        self.host.look();
        if !self.is_dead() {
            disk::sleep(LOOK_EVERY);
        }
        // (they need a moment to find the new one)
        for who in [CROW, LARK] {
            if self.links[who].is_none() {
                self.meet(who);
            }
        }
    }

    fn is_dead(&self) -> bool {
        self.table.borrow().died.is_some()
    }

    fn leave(&mut self) {
        self.letters();
        self.table.borrow_mut().tell("the House leaves".to_string());
        for (theirs, ..) in self.links.iter().flatten() {
            self.host.inner.post.send(Word::Gone(*theirs)).unwrap();
        }
        let away = Host::new(Song::join("nobody.aaaaa"), FILE_AT.as_ref(), Paper::Nowhere, None);
        std::mem::replace(&mut self.host, away).leave();
    }

    /// crow's place is next, or newt's.
    fn next(&mut self) {
        let next = if self.links[NEWT].is_some() { NEWT } else { CROW };
        for who in [CROW, LARK, NEWT] {
            let heard = self.table.borrow_mut().take(who);
            let Some((_, ours, _)) = self.links[who].take() else { continue };
            if !heard.is_empty() {
                self.guests[who].heed(Word::Heard(ours, heard));
            }
            self.guests[who].heed(Word::Gone(ours));
        }
        if self.alone {
            let seat = |name| Host::new(Song::join(name), FILE_AT.as_ref(), Paper::Nowhere, None);
            self.guests = ["crow.bbbbb", "lark.bbbbb", "newt.bbbbb"].map(seat);
        }
        // (what a killed one still does when it's dropped is not done here)
        let away = Host::new(Song::join("nobody.aaaaa"), FILE_AT.as_ref(), Paper::Nowhere, None);
        drop(std::mem::replace(&mut self.host, away));
        let mut table = self.table.borrow_mut();
        if let Some((then, left)) = table.died.take() {
            disk::back_to(then);
            files(|files| *files = left);
        }
        table.may_die = false;
        table.tell("the next House has the file".to_string());
        drop(table);
        self.late = None;
        let paper = match self.own {
            true => Paper::Own(FILE_AT.into()),
            false => Paper::Its(Beginning::of(FILE_AT.as_ref(), &self.guests[next].inner)),
        };
        self.host = Host::new(Song::join("file.bbbbb"), FILE_AT.as_ref(), paper, None);
        self.meet(next);
    }
}

/// How a change was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Loss {
    /// Nobody ever heard of it.
    Unheard,
    /// It was heard, and then somebody who hadn't read it took it out, and nobody is told.
    Replaced,
    /// The same, but everybody sees what went.
    Taken,
    Twice,
    /// A file is left there that nobody is told of.
    Litter,
    /// The song, its file and the others don't say the same.
    Apart,
    /// Another editor wrote over it before any House looked. No program of ours can
    /// know of it.
    Over,
    /// It was heard, and then another editor of the same file took it out. Two who have
    /// nothing but the file are one and the same here, and everybody is told what went.
    Told,
}

impl Loss {
    fn is_a_fault(self) -> bool {
        !matches!(self, Loss::Over | Loss::Told)
    }
}

/// One order from its beginning to its end. What was lost, if anything was.
fn play(plan: Plan, taken: Vec<u8>) -> (Order, Vec<(Loss, String)>) {
    let path = Path::new(FILE_AT);
    let mut start = Files::default();
    if !plan.own {
        start.put(path, SONG.as_bytes());
    }
    let table = Rc::new(RefCell::new(Table {
        plan,
        order: Order { taken, ..Order::default() },
        editors: plan.editors.iter().map(|_| Editor::default()).collect(),
        made: Vec::new(),
        gone: Vec::new(),
        stops: HashMap::new(),
        letters: Default::default(),
        kept: Default::default(),
        may_die: plan.dies,
        died: None,
        hurry: false,
        asleep: true,
    }));
    let there = Rc::clone(&table);
    follow(start, plan.swaps, move |step| there.borrow_mut().hear(step));
    let seat = |name: &str| Host::new(Song::join(name), path, Paper::Nowhere, None);
    let (host, crow) = if plan.own {
        let crow = Host::new(Song::open("crow.aaaaa", SONG).unwrap(), path, Paper::Nowhere, None);
        (Host::new(Song::join("file.aaaaa"), path, Paper::Own(path.into()), None), crow)
    } else {
        let (sheet, text) = Sheet::open(path).unwrap();
        (Host::new(Song::open("file.aaaaa", &text).unwrap(), path, Paper::Open(sheet), None), seat("crow.aaaaa"))
    };
    let guests = [crow, seat("lark.aaaaa"), seat("newt.aaaaa")];
    let links = Default::default();
    let mut all = Play { table: Rc::clone(&table), host, guests, links, late: None, own: plan.own, alone: plan.alone, said: 0, looks: 0 };
    all.meet(CROW);
    all.meet(LARK);
    all.talk(CROW);
    if plan.own {
        all.host.look();
        assert!(song().is_some(), "their own file isn't there");
    }
    all.late = Some(String::new());
    table.borrow_mut().asleep = false;
    while all.looks < plan.looks && !all.is_dead() {
        all.look();
        if plan.arrives && all.looks == plan.looks && !all.is_dead() {
            table.borrow_mut().tell("          newt comes".to_string());
            all.meet(NEWT);
        }
    }
    if plan.leaves && !all.is_dead() {
        all.leave();
    }
    let changes_hands = plan.leaves || all.is_dead();
    table.borrow_mut().may_die = false;
    if changes_hands {
        all.next();
    }
    // (the next one waits for somebody who knows more, and that takes ten looks)
    let until = all.looks + if changes_hands { 13 } else { 2 };
    while all.looks < until {
        all.look();
    }
    table.borrow_mut().hurry = true;
    let is_busy = |table: &Table| table.editors.iter().any(|editor| editor.text.is_some());
    let mut quiet = 0;
    while quiet < 110 {
        all.look();
        assert!(all.looks < 1000, "never quiet: {}", table.borrow().order.story.join("\n"));
        quiet = if is_busy(&table.borrow()) { 0 } else { quiet + 1 };
    }
    let (text, is_told) = {
        let room = all.host.inner.room.lock();
        // (the file can't be read, and everybody is told so)
        (room.song.text().to_string(), room.broken.is_some())
    };
    let mut table = table.borrow_mut();
    let mut lost = Vec::new();
    let (mut named, mut of_file) = (String::new(), None);
    for (name, file) in files(|files| std::mem::take(&mut files.all)) {
        let name = name.to_string_lossy().into_owned();
        if name == FILE_AT {
            of_file = Some(inside(&file));
        } else if name.contains(".before") {
            named += &inside(&file);
        } else {
            lost.push((Loss::Litter, "a hidden file".to_string()));
        }
    }
    {
        let room = all.guests[LARK].inner.room.lock();
        let brings = |edit: usize, token: &str| room.song.edits[edit].brings.contains(token);
        let aside = room.song.aside();
        let changes = room.song.changes(0);
        for made in &table.made {
            let has = |text: &str| text.contains(&made.token[..]);
            let there = text.matches(&made.token[..]).count();
            let built_on = || table.made.iter().any(|other| has(&other.read) && !has(&other.text));
            let is_aside = || aside.iter().any(|aside| brings(aside.edit, &made.token));
            let is_told = || changes.iter().any(|change| change.gone.iter().any(|gone| has(gone)));
            let is_editors = made.token.starts_with('e');
            let loss = match there {
                1 => continue,
                // (what they had written in a window may have ended with them)
                0 if plan.alone && !is_editors => continue,
                0 if built_on() || is_aside() || has(&named) => continue,
                0 if (0..room.song.edits.len()).any(|edit| brings(edit, &made.token)) => {
                    match is_told() {
                        true if is_editors => Loss::Told,
                        true => Loss::Taken,
                        false => Loss::Replaced,
                    }
                }
                0 if made.over => Loss::Over,
                0 => Loss::Unheard,
                _ => Loss::Twice,
            };
            lost.push((loss, made.token.clone()));
        }
        let is_song = PLACES.iter().all(|line| text.contains(line)) || plan.editors.iter().flat_map(|all| *all).any(|(_, what)| matches!(what, Another | Nothing));
        if !is_song || of_file.as_ref() != Some(&text) && !is_told || room.song.text() != text {
            lost.push((Loss::Apart, "the song".to_string()));
        }
    }
    lost.sort();
    lost.dedup();
    let order = std::mem::take(&mut table.order);
    drop(table);
    forget();
    (order, lost)
}

type Finds = BTreeMap<Vec<(Loss, String)>, (usize, String)>;

/// All orders of this plan, those with the fewest steps in between first, several
/// at once. For each kind of loss the shortest story.
fn all(name: &str, plan: Plan) -> Finds {
    let most: f64 = std::env::var("ORDERS_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(5.0);
    let start = std::time::Instant::now();
    let todo = Mutex::new((VecDeque::from([Vec::new()]), 0));
    let finds: Mutex<Finds> = Mutex::default();
    let count = AtomicUsize::new(0);
    let is_over = || start.elapsed().as_secs_f64() > most;
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                while !is_over() {
                    let mut all = todo.lock();
                    let Some(taken) = all.0.pop_front() else {
                        if all.1 == 0 {
                            break;
                        }
                        drop(all);
                        std::thread::yield_now();
                        continue;
                    };
                    all.1 += 1;
                    drop(all);
                    let from = taken.len();
                    let (order, lost) = play(plan, taken);
                    count.fetch_add(1, Ordering::Relaxed);
                    let mut all = todo.lock();
                    for at in from..order.of.len() {
                        for way in 1..order.of[at] {
                            all.0.push_back(order.taken[..at].iter().copied().chain([way]).collect());
                        }
                    }
                    all.1 -= 1;
                    drop(all);
                    if !lost.is_empty() {
                        let story = order.story.join("\n");
                        let mut finds = finds.lock();
                        let find = finds.entry(lost).or_insert_with(|| (0, story.clone()));
                        find.0 += 1;
                        if story.len() < find.1.len() {
                            find.1 = story;
                        }
                    }
                }
            });
        }
    });
    let (finds, count, left) = (finds.into_inner(), count.into_inner(), todo.into_inner().0.len());
    let mut kinds: BTreeMap<Loss, usize> = BTreeMap::new();
    for (lost, (times, _)) in &finds {
        let mut of: Vec<Loss> = lost.iter().map(|(loss, _)| *loss).collect();
        of.dedup();
        of.into_iter().for_each(|loss| *kinds.entry(loss).or_default() += times);
    }
    let all = if left == 0 { "all".to_string() } else { format!("NOT ALL, {left} begun and not played, of") };
    println!("ORDERS {name}: {all} {count} orders, {:.1} s: {kinds:?}", start.elapsed().as_secs_f64());
    finds
}

/// Each of these, on both kinds of disk. What is nobody's fault here is printed too.
fn every(editors: &[&'static [Saves]], plans: &[(&str, Plan)]) {
    let mut bad = 0;
    for ((name, plan), swaps) in plans.iter().flat_map(|plan| [(plan, true), (plan, false)]) {
        for editors in editors {
            let saves = |saves: &Saves| saves.iter().map(|save| format!("{save:?}")).collect::<Vec<_>>().join("-then-");
            let who: Vec<_> = editors.iter().map(saves).collect();
            let name = format!("{name} {} {}", who.join(" beside "), if swaps { "swaps" } else { "can't-swap" });
            let name = name.replace(", ", "+").replace(['(', ')'], "").replace(' ', "_");
            for (lost, (times, story)) in all(&name, Plan { swaps, editors: *editors, ..*plan }) {
                bad += usize::from(lost.iter().any(|(loss, _)| loss.is_a_fault()));
                println!("ORDER {name}, {times} times: {lost:?}\n{story}\n");
            }
        }
    }
    assert!(bad == 0, "{bad} kinds of loss, see above");
}

const PLAN: Plan = Plan {
    swaps: true,
    editors: &[],
    says: &[(LARK, Adds, 0), (CROW, Adds, 1)],
    looks: 3,
    leaves: false,
    dies: false,
    arrives: false,
    own: false,
    alone: false,
};
const ONE: [&[Saves]; 3] = [&[&[(Slowly, Adds)]], &[&[(InPlace, Adds)]], &[&[(Beside, Adds)]]];

#[test]
fn one_save_while_others_write() {
    every(&ONE, &[("one", PLAN)]);
}

#[test]
fn two_saves_of_one_editor() {
    let two: [&[Saves]; 4] = [
        &[&[(InPlace, Adds), (InPlace, Adds)]],
        &[&[(InPlace, Adds), (Beside, Adds)]],
        &[&[(Beside, Adds), (InPlace, Adds)]],
        &[&[(Beside, Adds), (Beside, Adds)]],
    ];
    every(&two, &[("two", PLAN)]);
}

#[test]
fn two_editors_at_once() {
    let two: [&[Saves]; 4] = [
        &[&[(InPlace, Adds)], &[(InPlace, Adds)]],
        &[&[(InPlace, Adds)], &[(Beside, Adds)]],
        &[&[(Slowly, Adds)], &[(Beside, Adds)]],
        &[&[(Beside, Adds)], &[(Beside, Adds)]],
    ];
    every(&two, &[("both", Plan { says: &[(LARK, Adds, 0)], looks: 2, ..PLAN })]);
}

#[test]
fn the_same_line_as_somebody_else() {
    let one: [&[Saves]; 3] = [&[&[(Slowly, Changes)]], &[&[(InPlace, Changes)]], &[&[(Beside, Changes)]]];
    every(&one, &[("same-line", Plan { says: &[(LARK, Changes, 1)], ..PLAN })]);
}

#[test]
fn an_empty_file_and_another_song() {
    let one: [&[Saves]; 4] =
        [&[&[(Lingers, Adds)]], &[&[(InPlace, Another)]], &[&[(Beside, Another)]], &[&[(InPlace, Nothing)]]];
    every(&one, &[("empty", PLAN)]);
}

#[test]
fn the_one_with_the_file_leaves() {
    let leaves = Plan { looks: 1, leaves: true, ..PLAN };
    every(&ONE, &[("leaves-1", leaves), ("leaves-2", Plan { looks: 2, ..leaves })]);
}

#[test]
fn the_one_with_the_file_is_killed() {
    let killed = Plan { looks: 2, dies: true, ..PLAN };
    every(&ONE, &[("killed", killed), ("all-killed", Plan { alone: true, ..killed })]);
}

#[test]
fn somebody_has_just_come_and_is_next() {
    every(&ONE, &[("arrives", Plan { leaves: true, arrives: true, ..PLAN })]);
}

#[test]
fn a_file_of_ones_own() {
    let own = Plan { looks: 2, own: true, ..PLAN };
    every(&ONE, &[("own", own), ("own-leaves", Plan { leaves: true, ..own }), ("own-killed", Plan { dies: true, ..own })]);
}
