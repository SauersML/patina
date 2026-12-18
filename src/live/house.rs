// The House: one of those who have a song open, whoever it is.
//
// A window, an agent with a file of its own and a cable to another machine are
// the same thing here: a song (live.rs) with a name, and ways to the others. A
// thread of its own hears what they say. Whoever asks a House for something
// waits for one short step of that thread at most, and it never comes near the
// sound.
//
// The song's file belongs to one more House, called `file`, in the program that
// keeps the song's door (door.rs). So whoever writes in the file with an editor
// is one of the others too, and the window is as much a guest as somebody far
// away. If that program goes, one of the guests has door and file from then on,
// and what the song is the new `file` hears from there.

use super::door::{Door, Knock};
use super::sheet::{bring_back, can_come_back, clear_up, end_of, had_read, keep_beside, patiently, set_aside_before};
use super::sheet::{Sheet, BLINK, GONE};
use super::{called, fence, hash, left, new_name, noted, since, Adopted, Aside, Change, Refused, Song, Stays, LONGEST_LINE};
use crate::hand::{Hand, Splice};
use parking_lot::Mutex;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// How often a file is looked at. A text counts once two looks agree.
const LOOK_EVERY: Duration = Duration::from_millis(40);
/// Nobody waits longer than about this for the thread, however much it hears.
const STEP: Duration = Duration::from_millis(8);
/// How long somebody who leaves waits until the others have heard everything.
const LAST: Duration = Duration::from_secs(1);
/// How long somebody who comes waits for the song.
const COMES: Duration = Duration::from_secs(5);
/// How long somebody may still be here who was killed.
const GHOST: Duration = Duration::from_millis(500);
/// If the file says something that nobody has said, how long to wait for a guest
/// who knows about it. (The one that had the file may have gone just then.)
const KNOWS_MORE: Duration = Duration::from_millis(400);
/// If there is only a file at both ends of a cable, how long the second waits
/// for the first.
const YOU_FIRST: Duration = Duration::from_secs(2);
/// How often a text that can't be read is tried again: a recording it names may
/// have come.
const TRY_AGAIN: Duration = Duration::from_secs(1);
/// So long it is said that something was left there.
const LEFT: Duration = Duration::from_secs(20);
/// What the one that has the file is called, and one with a cable.
const FILE: &str = "file";
const CABLE: &str = "cable";
/// Who doesn't say a name gets one of these.
const ANIMALS: [&str; 24] = [
    "otter", "heron", "vole", "lynx", "newt", "finch", "stoat", "moth", "ibex", "crane", "tapir", "gecko", "quail",
    "seal", "mole", "robin", "dormouse", "badger", "toad", "swift", "hare", "marten", "plover", "wombat",
];

/// Cheap to clone. With the last of them the House is left.
#[derive(Clone)]
pub struct House(Arc<Roof>);

struct Roof {
    inner: Arc<Inner>,
    thread: Option<JoinHandle<()>>,
    /// The one that has the file is in somebody else's place.
    place: Option<Arc<Place>>,
}

/// At the song's door on this machine, before it or behind it.
#[derive(Default)]
struct Place {
    door: OnceLock<Door>,
    /// The one that has the file, if the door is ours.
    keeper: Mutex<Option<House>>,
}

/// What somebody wants to know when there is something new.
pub struct News {
    /// My own name.
    pub me: String,
    pub version: usize,
    pub text: String,
    /// Since the version that was asked about. The places are in `text`.
    pub changes: Vec<Change>,
    /// Who wrote what in it, from the first place to the last.
    pub written: Vec<(Range<usize>, String)>,
    /// All that is set aside.
    pub aside: Vec<Aside>,
    /// Everyone else who has the song open.
    pub here: Vec<String>,
    /// What somebody wrote in the file (my own, if I have one) can't be read, with
    /// line and reason. Nobody has heard of it, and nothing new is written there
    /// until it can.
    pub broken: Option<String>,
    /// Why the song isn't in its file now, or the others don't hear me.
    pub trouble: Option<String>,
    /// Somebody saved something too late for the song, as the one that had the file went
    /// for example. Where that is now. (Only for a while.)
    pub left: Option<String>,
    /// How often my own file was saved as the song was before others changed it.
    /// That does nothing, unless it's saved once more.
    pub stale: usize,
    /// My last program was killed, and my own file didn't say this then: who wrote it, and the
    /// line. It's in the song, for nobody can tell whether I had taken it out.
    pub unheard: Vec<(String, String)>,
    /// How often my own file was saved, also if nothing came of it.
    pub saves: usize,
    /// The last of these saves from which something came in, and what others had changed that
    /// wasn't in it. That stands as it did.
    pub missed: (usize, Vec<Change>),
    /// My own file says all of this by now, if I have one. (Or it won't for a while: it can't
    /// be written, or says something that can't be read.)
    pub is_there: bool,
}

/// A save, so that no two are the same: its number, and the edits it didn't know.
pub type Save = (usize, Vec<(String, usize)>);

struct Inner {
    version: AtomicUsize,
    room: Mutex<Room>,
    post: SyncSender<Word>,
    bells: Mutex<Vec<Box<dyn Fn() + Send>>>,
}

struct Room {
    song: Song,
    /// To everyone there is a link to, what they should hear.
    ways: Vec<(usize, Sender<String>)>,
    /// There is a file of one's own.
    own: bool,
    stale: usize,
    unheard: Vec<(String, String)>,
    saves: usize,
    missed: (usize, Vec<usize>),
    broken: Option<String>,
    trouble: Option<String>,
    /// Files with what came too late for the song, what is said of them, and since when.
    left: Option<(Vec<String>, String, Instant)>,
    /// What the last ones who were here have changed, and what an old copy has undone of it
    /// since they left, and when we heard of that (since.rs).
    note: String,
    undone: Option<(String, Instant)>,
    /// The way to the one that has the file.
    home: Option<usize>,
    /// This is one with a cable, the way there, and why it ended.
    far: bool,
    cable: Option<usize>,
    ended: Option<String>,
    /// Somebody elsewhere has the song open too.
    fenced: bool,
    /// The cable has looked at the text of this version, and passes nothing on any
    /// more.
    checked: usize,
    shut: bool,
}

impl Room {
    /// Does the song say again what it said before the last ones changed it, and didn't `before`?
    /// It's said once.
    fn has_come_back(&mut self, song: &Path, before: &str) {
        if let Some(what) = since::undone(song, &self.note, before, self.song.text()) {
            (self.note, self.undone) = (String::new(), Some((what, Instant::now())));
        }
    }
}

/// Who is at the other end.
enum Is {
    Home,
    Guest,
    Cable,
}

/// What reaches the thread.
enum Word {
    Heard(usize, String),
    Gone(usize),
    /// Have a file of one's own there, and say whether it is.
    Own(PathBuf, SyncSender<Result<(), String>>),
    Over,
}

/// Where a House writes the song down.
enum Paper {
    Nowhere,
    /// In the song's own file, once it's clear what the song is.
    Its(Beginning),
    /// In one's own file, once the song has come.
    Own(PathBuf),
    Open(Sheet),
}

/// What the one that has just got the file knows about the song.
struct Beginning {
    /// Whose place it is.
    guest: Weak<Inner>,
    since: Instant,
    /// What the file says, if the guest's song has said it.
    old: Option<String>,
    /// When the other end of the guest's cable was first heard.
    spoke: Option<Instant>,
    /// Since when there is no file, or none that can be read.
    gone: Option<Instant>,
}

impl House {
    /// Open the song at this path together with everyone who has it open.
    /// Without a name one is an animal.
    pub fn open(song: &Path, name: Option<&str>) -> Result<House, String> {
        find(song).map_err(|e| format!("{}: {e}", song.display()))?;
        Self::enter(song, name, COMES)
    }

    /// The same with a file of one's own beside the song's: `x.lark.song`. What
    /// is saved there the others hear, and what they do is written there. A song
    /// that isn't here yet may still come through a cable.
    pub fn join(song: &Path, name: Option<&str>, patience: Duration) -> Result<(House, PathBuf), String> {
        let house = Self::enter(song, name, patience)?;
        let own = song.with_extension(format!("{}.song", called(&house.name())));
        let (to_us, answer) = sync_channel(1);
        let _ = house.0.inner.post.send(Word::Own(own.clone(), to_us));
        answer.recv().map_err(|_| "the song is closed".to_string())??;
        Ok((house, own))
    }

    /// The same for somebody at the other end of a cable: what they say comes from
    /// `ear`, and what they should hear goes to `mouth`. A song that isn't here
    /// comes from there.
    pub fn cable(
        song: &Path,
        ear: impl Read + Send + 'static,
        mouth: impl Write + Send + 'static,
    ) -> Result<House, String> {
        let house = Self::guest(song, CABLE)?;
        house.0.inner.room.lock().far = true;
        house.go_in(song)?;
        // (what we have goes into the first line, so first we have to have it)
        let since = Instant::now();
        while !house.is_in() {
            if since.elapsed() > COMES {
                return Err(format!("{}: whoever has it open doesn't answer", song.display()));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        house.0.inner.meet(ear, mouth, Is::Cable);
        Ok(house)
    }

    fn enter(song: &Path, name: Option<&str>, patience: Duration) -> Result<House, String> {
        loop {
            let house = Self::guest(song, name.unwrap_or(any_animal()))?;
            house.go_in(song)?;
            house.wait_for_the_song(song, patience)?;
            // (who else is here is said right after the song)
            std::thread::sleep(LOOK_EVERY);
            let me = house.name();
            let is_taken = || house.news(0).here.iter().any(|who| called(who) == called(&me));
            // (whoever was killed is still here for an instant)
            let since = Instant::now();
            while name.is_some() && is_taken() && since.elapsed() < GHOST {
                std::thread::sleep(LOOK_EVERY / 2);
            }
            if !is_taken() {
                return Ok(house);
            }
            if name.is_some() {
                return Err(format!("somebody here is called {} already", called(&me)));
            }
        }
    }

    fn guest(song: &Path, name: &str) -> Result<House, String> {
        if !song.extension().is_some_and(|e| e.eq_ignore_ascii_case("song")) {
            return Err(format!("{}: only a .song has a text that several can change", song.display()));
        }
        Ok(Self::start(Song::join(&new_name(name)), song, Paper::Nowhere, Some(Arc::default())))
    }

    /// To the others who have the song open on this machine. If nobody has, door
    /// and file are ours.
    fn go_in(&self, song: &Path) -> Result<(), String> {
        let Some(place) = &self.0.place else { return Ok(()) };
        let (guest, there, path) = (Arc::downgrade(&self.0.inner), Arc::downgrade(place), song.to_path_buf());
        let door = Door::at(song, move |knock| {
            let (Some(guest), Some(place)) = (guest.upgrade(), there.upgrade()) else { return };
            match knock {
                Knock::Mine => {
                    let keeper = House::keep(&path, &guest);
                    *place.keeper.lock() = Some(keeper);
                }
                Knock::Came(ear, mouth) => match &*place.keeper.lock() {
                    Some(keeper) => keeper.0.inner.meet(ear, mouth, Is::Guest),
                    None => guest.meet(ear, mouth, Is::Home),
                },
            }
        })?;
        let _ = place.door.set(door);
        Ok(())
    }

    /// Have I heard what those here have, or is there nobody?
    fn is_in(&self) -> bool {
        let first = self.0.place.as_ref().is_some_and(|place| place.keeper.lock().is_some());
        first || self.0.inner.room.lock().song.is_told()
    }

    /// The one that has the file, with its first guest.
    fn keep(path: &Path, guest: &Arc<Inner>) -> House {
        let said = |text: &String| guest.room.lock().song.has_said(text);
        let old = patiently(|| std::fs::read_to_string(path)).ok().filter(said);
        let beginning = Beginning { guest: Arc::downgrade(guest), since: Instant::now(), old, spoke: None, gone: None };
        let house = Self::start(Song::join(&new_name(FILE)), path, Paper::Its(beginning), None);
        let bell = Arc::downgrade(guest);
        house.on_news(move || bell.upgrade().into_iter().for_each(|guest| guest.ring()));
        let ((their_ear, mouth), (ear, their_mouth)) = (tube(), tube());
        guest.meet(ear, mouth, Is::Home);
        house.0.inner.meet(their_ear, their_mouth, Is::Guest);
        house
    }

    fn start(song: Song, path: &Path, paper: Paper, place: Option<Arc<Place>>) -> House {
        let (post, words) = sync_channel(256);
        let room = Room {
            song,
            ways: Vec::new(),
            own: false,
            stale: 0,
            unheard: Vec::new(),
            saves: 0,
            missed: (0, Vec::new()),
            broken: None,
            trouble: None,
            left: None,
            note: String::new(),
            undone: None,
            home: None,
            far: false,
            cable: None,
            ended: None,
            fenced: false,
            checked: 0,
            shut: false,
        };
        let (version, room) = (AtomicUsize::new(0), Mutex::new(room));
        let inner = Arc::new(Inner { version, room, post, bells: Mutex::new(Vec::new()) });
        let guest = if let Paper::Its(beginning) = &paper { Weak::clone(&beginning.guest) } else { Weak::new() };
        let host = Host {
            guest,
            inner: Arc::clone(&inner),
            place: place.clone(),
            words,
            song: path.to_path_buf(),
            paper,
            has_song: false,
            hand: None,
            late: None,
            old: None,
            before: None,
            doubt: None,
            tried: Instant::now(),
            portion: 10,
            cleared: Instant::now(),
        };
        let thread = std::thread::spawn(move || host.run());
        House(Arc::new(Roof { inner, thread: Some(thread), place }))
    }

    fn wait_for_the_song(&self, song: &Path, patience: Duration) -> Result<(), String> {
        let since = Instant::now();
        loop {
            if let Some(why) = self.trouble() {
                return Err(why);
            }
            let room = self.0.inner.room.lock();
            if room.song.version() > 0 && room.song.is_told() {
                return Ok(());
            }
            drop(room);
            if since.elapsed() > patience {
                let why = if song.exists() { "nobody tells me the song" } else { "there is no such song yet" };
                return Err(format!("{}: {why}", song.display()));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Ask the one that has the file, if it's here.
    fn keeper<T>(&self, what: impl FnOnce(&Room) -> Option<T>) -> Option<T> {
        let keeper = self.0.place.as_ref()?.keeper.lock();
        let room = keeper.as_ref()?.0.inner.room.lock();
        what(&room)
    }

    /// See `News::trouble`.
    pub fn trouble(&self) -> Option<String> {
        let own = self.0.inner.room.lock().trouble.clone();
        own.or_else(|| self.keeper(|room| room.trouble.clone()))
    }

    /// Why the cable ended, once it has. Empty: they left.
    pub fn ended(&self) -> Option<String> {
        self.0.inner.room.lock().ended.clone()
    }

    pub fn name(&self) -> String {
        self.0.inner.room.lock().song.me().to_string()
    }

    /// Goes up with every change. Quick enough to be asked in every frame.
    pub fn version(&self) -> usize {
        self.0.inner.version.load(Ordering::Acquire)
    }

    /// This is called whenever something came from somebody else, on another
    /// thread: be quick.
    pub fn on_news(&self, bell: impl Fn() + Send + 'static) {
        self.0.inner.bells.lock().push(Box::new(bell));
    }

    /// What is new since this version (0: everything).
    pub fn news(&self, since: usize) -> News {
        let mut trouble = self.trouble();
        let mut broken = self.keeper(|room| room.broken.clone());
        let left = |room: &Room| room.left.clone().filter(|(_, _, since)| since.elapsed() < LEFT);
        let theirs = self.keeper(left);
        let undone = |room: &Room| room.undone.clone().filter(|(_, since)| since.elapsed() < LEFT);
        let undone_there = self.keeper(undone);
        // (what the keeper tells may be on its way to me only now)
        let there = self.keeper(|room| Some(room.song.text().to_string()));
        let room = self.0.inner.room.lock();
        if room.own {
            let theirs = broken.take().map(|why| format!("nothing is written in the song's own file: {why}"));
            trouble = trouble.or(theirs);
        }
        let song = &room.song;
        let (_, edits) = &room.missed;
        let left = left(&room).or(theirs).map(|(_, said, _)| said);
        let undone = undone(&room).or(undone_there).map(|(what, _)| what);
        let mut missed = edits.iter().min().map_or(Vec::new(), |first| song.changes(*first));
        missed.retain(|change| edits.contains(&change.edit));
        let is_written = song.unsaved().is_none() && there.is_none_or(|text| text == song.text());
        let is_there = !room.own || is_written || room.broken.is_some() || room.trouble.is_some();
        News {
            me: song.me().to_string(),
            version: song.version(),
            text: song.text().to_string(),
            changes: song.changes(since),
            written: song.written(),
            aside: song.aside(),
            here: song.here().into_iter().filter(|who| is_somebody(who)).collect(),
            broken: room.broken.clone().or(broken),
            trouble,
            left: [left, undone].into_iter().flatten().reduce(|a, b| format!("{a}. {b}")),
            stale: room.stale,
            unheard: room.unheard.clone(),
            saves: room.saves,
            missed: (room.missed.0, missed),
            is_there,
        }
    }

    /// My edit: what the text said in `version`, and what it says instead. If it
    /// doesn't fit any more it is set aside (`News::aside`).
    pub fn edit(&self, version: usize, splices: &[Splice]) -> Result<Option<usize>, Refused> {
        self.0.inner.act(|song| song.edit(version, splices))
    }

    /// What stands although the last save in the song's file still had what was there before
    /// (`Song::stays`), which save that was, and the version the places are in. Only for
    /// whoever has the file: the save is heard there, and there the edits have other numbers.
    pub fn stays(&self) -> (usize, Save, Vec<Stays>) {
        let save = self.keeper(|room| {
            let (save, missed) = &room.missed;
            Some((*save, missed.iter().filter_map(|edit| room.song.signed(*edit)).collect()))
        });
        let save: Save = save.unwrap_or_default();
        let room = self.0.inner.room.lock();
        let song = &room.song;
        // (one of them may still be on its way to me, and then it is as if nobody had saved)
        let missed: Option<Vec<usize>> = save.1.iter().map(|signed| song.signed_so(signed)).collect();
        match missed {
            Some(missed) => (song.version(), save, song.stays(&missed)),
            None => (0, Save::default(), Vec::new()),
        }
    }

    /// What was there before these edits, as one of mine, if nobody has changed it since.
    pub fn put_back(&self, edits: &[usize]) -> Result<Option<usize>, Refused> {
        self.0.inner.act(|song| song.put_back(edits))
    }

    /// Take back my own last change that still stands.
    pub fn undo(&self) -> Result<usize, Refused> {
        self.0.inner.act(Song::undo)
    }

    /// Take back this one, whoever made it.
    pub fn take_back(&self, edit: usize) -> Result<usize, Refused> {
        self.0.inner.act(|song| song.take_back(edit))
    }

    /// Would that be done now?
    pub fn can_take_back(&self, edit: usize) -> bool {
        self.0.inner.room.lock().song.can_take_back(edit)
    }

    /// Make one that was set aside once more, on top of what is there now.
    pub fn again(&self, edit: usize) -> Result<Option<usize>, Refused> {
        self.0.inner.act(|song| song.again(edit))
    }
}

/// First nobody else comes in, then the guest goes, then the one that has the
/// file, and last the door is somebody else's.
impl Drop for Roof {
    fn drop(&mut self) {
        let door = self.place.as_ref().and_then(|place| place.door.get());
        door.into_iter().for_each(Door::close);
        let _ = self.inner.post.send(Word::Over);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let keeper = self.place.as_ref().and_then(|place| place.keeper.lock().take());
        drop(keeper);
    }
}

impl Inner {
    /// Something of my own, and the others hear it at once.
    fn act<T>(&self, what: impl FnOnce(&mut Song) -> T) -> T {
        let mut room = self.room.lock();
        let done = what(&mut room.song);
        self.send(&mut room);
        done
    }

    /// Everyone hears what they should hear next. Who has said goodbye, or
    /// something that isn't so, hears nothing more.
    fn send(&self, room: &mut Room) {
        if room.far && room.checked != room.song.version() {
            room.checked = room.song.version();
            if let Err(why) = fence::check(room.song.text()) {
                (room.ended, room.shut) = (Some(why), true);
            }
        }
        if room.shut {
            room.ways.clear();
            return;
        }
        let Room { song, ways, .. } = room;
        for (link, way) in ways.iter() {
            let lines = song.lines(*link);
            if !lines.is_empty() {
                let _ = way.send(lines.join("\n") + "\n");
            }
        }
        ways.retain(|(link, _)| song.is_linked(*link));
        self.version.store(song.version(), Ordering::Release);
    }

    /// There is somebody else: what they say comes from `ear`, and what they
    /// should hear goes to `mouth`, line by line. It ends when either does. When
    /// we are done with them, `mouth` is dropped, and that has to end `ear` on the
    /// other side.
    fn meet(&self, ear: impl Read + Send + 'static, mouth: impl Write + Send + 'static, is: Is) {
        let (to_them, lines) = channel();
        let mut room = self.room.lock();
        if room.shut {
            return;
        }
        let link = room.song.connect();
        room.ways.push((link, to_them));
        match is {
            Is::Home => room.home = Some(link),
            Is::Cable => room.cable = Some(link),
            Is::Guest => {}
        }
        self.send(&mut room);
        drop(room);
        let post = self.post.clone();
        std::thread::spawn(move || speak(lines, mouth));
        std::thread::spawn(move || listen(ear, link, post));
    }

    fn ring(&self) {
        self.bells.lock().iter().for_each(|bell| bell());
    }
}

/// The House's own thread, and what only that needs.
struct Host {
    inner: Arc<Inner>,
    place: Option<Arc<Place>>,
    words: Receiver<Word>,
    song: PathBuf,
    paper: Paper,
    /// If this is the one that has the file: whose place it is.
    guest: Weak<Inner>,
    /// The door knows that we could have the file next.
    has_song: bool,
    /// The song as it was read last, so that its recordings needn't be opened
    /// again.
    hand: Option<Hand>,
    /// What somebody wrote in the file just before we did, and what can't be read
    /// yet.
    late: Option<(String, u64)>,
    /// An older text that was saved in one's own file last.
    old: Option<String>,
    /// What one's own file said when we came, until all that was left there is in the song. And
    /// what had come there last, if that's written down.
    before: Option<(String, Option<String>)>,
    /// Since when the file's text can't be read, and when that was last tried.
    doubt: Option<Instant>,
    tried: Instant,
    /// So many lines are heard in one step.
    portion: usize,
    /// When we last cleared up after those who haven't come back.
    cleared: Instant,
}

impl Host {
    fn run(mut self) {
        let mut next = None;
        let mut looked = Instant::now();
        loop {
            let rest = LOOK_EVERY.saturating_sub(looked.elapsed());
            match next.take().or_else(|| self.words.recv_timeout(rest).ok()) {
                Some(Word::Over) => break,
                Some(word) => next = self.heed(word),
                None => {}
            }
            if looked.elapsed() >= LOOK_EVERY {
                self.look();
                looked = Instant::now();
            }
        }
        self.leave();
    }

    /// Gives back what came after it and is something else.
    fn heed(&mut self, word: Word) -> Option<Word> {
        let (link, mut lines) = match word {
            Word::Heard(link, line) => (link, line),
            Word::Gone(link) => {
                self.has_gone(link);
                return None;
            }
            Word::Own(path, answer) => {
                self.paper = Paper::Own(path);
                let _ = answer.send(self.write_down());
                return None;
            }
            Word::Over => return Some(Word::Over),
        };
        let mut next = None;
        for _ in 1..self.portion {
            match self.words.try_recv() {
                Ok(Word::Heard(from, line)) if from == link => lines.push_str(&line),
                Ok(other) => {
                    next = Some(other);
                    break;
                }
                Err(_) => break,
            }
        }
        let since = Instant::now();
        let mut room = self.inner.room.lock();
        let (home, cable) = (room.home == Some(link), room.cable == Some(link));
        let sent = room.song.sent();
        let heard = room.song.hear(link, &lines);
        // (somebody is there now who hears what was done alone. With the same count it's the same
        // edit, whoever tells it, so the note has that first)
        if let Paper::Open(sheet) = &mut self.paper {
            if room.song.sent() > sent {
                sheet.note(Some(room.song.note(None)));
            }
        }
        match heard {
            // (they may go on talking after we have hung up: the first reason stays)
            _ if cable && room.ended.is_some() => {}
            Err(Refused::OtherSong) if room.far => {
                let name = self.song.file_name().unwrap_or_default().to_string_lossy();
                let why = format!("both sides have a {name}, and they are two songs. Give one of them another name");
                room.ended = Some(why);
            }
            Err(why) if cable => room.ended = Some(why.to_string()),
            Err(why) if home => {
                (room.home, room.trouble) = (None, Some(format!("I can't get to the song's file: {why}")));
            }
            Ok(()) if home => room.trouble = None,
            Ok(()) if cable && !room.song.is_linked(link) => room.ended = Some(String::new()),
            _ => {}
        }
        if !room.fenced && (room.far || room.song.here().iter().any(|who| called(who) == CABLE)) {
            room.fenced = true;
            fence::put_up();
        }
        self.inner.send(&mut room);
        drop(room);
        match since.elapsed() {
            took if took > STEP => self.portion = (self.portion / 2).max(1),
            took if took < STEP / 4 => self.portion = (self.portion * 2).min(1000),
            _ => {}
        }
        self.inner.ring();
        next
    }

    /// Nothing more comes from there. (If that was the way to the file, the door
    /// finds another.)
    fn has_gone(&mut self, link: usize) {
        let mut room = self.inner.room.lock();
        room.song.leave(link);
        self.inner.send(&mut room);
        if room.home == Some(link) {
            room.home = None;
        }
        if room.cable == Some(link) && room.ended.is_none() {
            room.ended = Some(String::new());
        }
        drop(room);
        self.inner.ring();
    }

    /// Has somebody written in the file, and does something new have to go there?
    fn look(&mut self) {
        self.tell_the_door();
        self.clear_up();
        if matches!(self.paper, Paper::Its(_) | Paper::Own(_)) {
            let done = self.write_down();
            self.trouble(done.err());
        }
        let Paper::Open(sheet) = &mut self.paper else { return };
        if self.doubt.is_some() && self.tried.elapsed() > TRY_AGAIN {
            sheet.unread();
        }
        let late = self.late.take().map(|(text, stood)| (Ok(text), Some(stood)));
        if let Some((text, mut stood)) = late.or_else(|| sheet.look()) {
            if let (Ok(text), Some(_)) = (&text, stood) {
                let room = self.inner.room.lock();
                let song = &room.song;
                // (it never got into the file, but the song has it from who made it)
                if sheet.is_own() && (song.has_said(text) || song.has_noted(text)) {
                    return;
                }
                let from_there = |what: &u64| match sheet.is_left() {
                    true => song.goes_on_from(text, *what),
                    false => song.remembers(*what),
                };
                stood = stood.filter(from_there);
                drop(room);
                if stood.is_none() {
                    return self.set_aside();
                }
            }
            if text.is_err() && stood.is_some() {
                return self.set_aside();
            }
            // (an editor may still have the file open that nobody could place, or one from before
            // all that is known)
            let from_there = |song: &mut Song, text: &str| song.is_from_unclear(text) || song.is_from_before(text);
            let is_unclear = |text: &&String| stood.is_none() && from_there(&mut self.inner.room.lock().song, text);
            if let Some(text) = text.as_ref().ok().filter(is_unclear) {
                match sheet.keep(text) {
                    Ok(there) => {
                        self.inner.room.lock().song.is_unclear(text);
                        self.say_where(&there);
                    }
                    Err(why) => {
                        sheet.unread();
                        self.trouble(Some(why));
                    }
                }
                return;
            }
            let read = match &text {
                Ok(text) if text.trim().is_empty() => Ok(()),
                Ok(text) => self.can_be_read(text),
                Err(why) => Err(why.clone()),
            };
            let asks = read.is_ok() && text.as_ref().is_ok_and(|text| self.has_to_ask(text));
            self.tried = Instant::now();
            self.doubt = (text.is_ok() && read.is_err()).then(|| self.doubt.unwrap_or(self.tried));
            let in_doubt = self.is_in_doubt();
            let Paper::Open(sheet) = &mut self.paper else { return };
            match (&text, stood) {
                // (what it names may be missing for an instant only)
                (Ok(text), Some(stood)) if in_doubt => return self.late = Some((text.clone(), stood)),
                (Ok(_), None) if in_doubt => return sheet.unread(),
                (Ok(text), Some(_)) if read.is_err() => {
                    if !sheet.put_back(text) {
                        self.set_aside();
                    }
                    return;
                }
                _ => {}
            }
            let left = stood.is_some() && sheet.is_left();
            let is_saved = sheet.answered() || stood.is_some() && !left;
            let when = sheet.when();
            let mut room = self.inner.room.lock();
            room.saves += usize::from(is_saved);
            let was = room.broken.take();
            let before = room.song.text().to_string();
            room.broken = match read.and(text) {
                Ok(text) => {
                    let made = take(&mut room, &mut self.old, text, (stood, when), asks, left);
                    made.err().map(|why| why.to_string())
                }
                Err(why) => Some(why),
            };
            room.has_come_back(&self.song, &before);
            // (what can't be read in the song's file still stands there)
            if stood.is_some() && room.broken.is_none() {
                room.broken.clone_from(&was);
            }
            let is_told = !is_saved && was.is_some() && was == room.broken;
            // (if we end before the others have heard of it, nobody will know that edit)
            sheet.note(Some(room.song.note(None)));
            self.inner.send(&mut room);
            drop(room);
            if !is_told {
                self.inner.ring();
            }
        }
        let Paper::Open(sheet) = &mut self.paper else { return };
        if sheet.came_to_nothing() {
            sheet.answered();
            self.inner.room.lock().saves += 1;
            self.inner.ring();
        }
        let mut room = self.inner.room.lock();
        if sheet.is_unclear() || sheet.is_gone() || room.broken.is_some() {
            return;
        }
        sheet.alone = !room.own && room.song.here().iter().filter(|who| called(who) != FILE).count() <= 1;
        let unsaved = room.song.unsaved();
        let unsaved = unsaved.map(|(version, text)| (version, room.song.note(Some((version, &text))), text));
        let before = self.before.take();
        if let Some((left, had)) = &before {
            room.unheard = room.song.lacks(left);
            // (what hadn't come there yet isn't missing)
            let had_it = |line: &str| had.as_ref().is_none_or(|had| had.lines().any(|it| it.trim_end() == line));
            room.unheard.retain(|(_, line)| had_it(line));
        }
        drop(room);
        if before.is_some() {
            self.inner.ring();
        }
        let Some((version, note, text)) = unsaved else {
            sheet.is_written();
            sheet.note(None);
            return self.trouble(None);
        };
        // (what can't be written now is tried again at the next look)
        let done = sheet.write(&text, note);
        if done == Ok(true) {
            self.inner.room.lock().song.came(version, text, sheet.came());
        }
        self.trouble(done.err());
    }

    /// Somebody wrote this where the file stood before, and it can't go into the song: it
    /// can't be read, or the song doesn't remember what had been read there. But everybody
    /// can see that it's there.
    fn set_aside(&mut self) {
        let Paper::Open(sheet) = &mut self.paper else { return };
        match sheet.set_aside() {
            Ok(to) => {
                // (they can compare it with the song themselves)
                self.before.take_if(|(left, _)| std::fs::read_to_string(&to).is_ok_and(|text| text == *left));
                sheet.answered();
                self.inner.room.lock().saves += 1;
                self.say_where(&to);
            }
            Err(why) => self.trouble(Some(why)),
        }
    }

    /// Whoever has the song's file looks once a minute for what somebody has left there who
    /// was killed and hasn't come back. (Whoever comes back hears the song from this thread,
    /// so they are here before they look there themselves.)
    fn clear_up(&mut self) {
        if self.cleared.elapsed() < GONE || !matches!(self.paper, Paper::Open(_)) {
            return;
        }
        self.cleared = Instant::now();
        let room = self.inner.room.lock();
        let (own, here) = (room.own, room.song.here());
        // (the window waits for the room at every picture, and a folder can be slow)
        drop(room);
        if own {
            return;
        }
        let is_here = |name: &str| here.iter().any(|who| called(who) == name);
        let shown = clear_up(&self.song, is_here, |text| self.inner.room.lock().song.remembers(text));
        shown.iter().for_each(|to| self.say_where(to));
    }

    /// This has a name now that everybody sees.
    fn say_where(&self, to: &Path) {
        let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut room = self.inner.room.lock();
        let mut files = room.left.take().map_or(Vec::new(), |(files, _, _)| files);
        files.push(name);
        let said = left::said(&self.song, &files);
        room.left = Some((files, said, Instant::now()));
        drop(room);
        self.inner.ring();
    }

    /// The file's text can't be read, but nobody has been told yet.
    fn is_in_doubt(&self) -> bool {
        self.doubt.is_some_and(|since| since.elapsed() < BLINK)
    }

    /// If the one that has the file goes, we can be next.
    fn tell_the_door(&mut self) {
        let door = self.place.as_ref().and_then(|place| place.door.get());
        if let Some(door) = door.filter(|_| !self.has_song) {
            let room = self.inner.room.lock();
            self.has_song = room.song.version() > 0 && room.song.is_told();
            drop(room);
            if self.has_song {
                door.have_song();
            }
        }
    }

    /// Something is wrong with the file, or no longer.
    fn trouble(&self, why: Option<String>) {
        let mut room = self.inner.room.lock();
        // (whether the way there is all right only `heed` knows)
        let away = self.place.is_some() && room.home.is_none();
        if room.trouble != why && !(why.is_none() && away) {
            room.trouble = why;
            drop(room);
            self.inner.ring();
        }
    }

    /// Once the song has come, put it on paper. Or nobody has it, and it's what the
    /// file says.
    fn write_down(&mut self) -> Result<(), String> {
        let others = self.inner.room.lock().ways.len() > 1;
        let (mut begin, mut far, mut found) = (false, false, None);
        if let Paper::Its(beginning) = &mut self.paper {
            match Sheet::open(&self.song) {
                Ok(sheet) => (found, beginning.gone) = (Some(sheet), None),
                Err(_) if beginning.gone.get_or_insert_with(Instant::now).elapsed() < BLINK => return Ok(()),
                Err(why) if self.song.exists() => return Err(why),
                Err(_) => {}
            }
            if let Some(guest) = beginning.guest.upgrade() {
                let room = guest.room.lock();
                (begin, far) = (may_begin(&room, others, &mut beginning.spoke), room.far);
            }
        }
        let mut room = self.inner.room.lock();
        let has = room.song.version() > 0;
        let begins = |song: &mut Song, path: &Path, stood: Option<u64>| {
            let sheet = Sheet::new(path, song.text(), song.note(Some((song.version(), song.text()))), stood)?;
            song.save_anew(sheet.came());
            Ok::<_, String>(sheet)
        };
        let mut sheet = match &self.paper {
            Paper::Nowhere | Paper::Open(_) => return Ok(()),
            Paper::Its(_) if !has && begin => {
                let Some((sheet, text)) = found else {
                    // (whoever had it may have been stopped while they wrote it. The next
                    // look finds it)
                    bring_back(&self.song);
                    return Ok(());
                };
                room.song.start(&text).map_err(|why| format!("{}: {why}", self.song.display()))?;
                room.song.began_with(noted::find(&self.song));
                room.note = since::come(&self.song).unwrap_or_default();
                room.has_come_back(&self.song, "");
                sheet
            }
            _ if !has || !room.song.is_told() => return Ok(()),
            Paper::Its(beginning) if found.is_some() => {
                let Some((mut sheet, text)) = found else { return Ok(()) };
                let has_said = beginning.old.as_ref() == Some(&text) || room.song.has_said(&text);
                if !has_said && beginning.since.elapsed() < KNOWS_MORE {
                    return Ok(());
                }
                let noted = room.song.recall(&noted::find(&self.song));
                if has_said {
                    room.song.is_behind(&text);
                } else {
                    let song = &room.song;
                    let has_all = |before, there| song.has_what_came(before, there, &text);
                    let is = hash(text.as_bytes());
                    let stood = had_read(&self.song, is, |text| song.remembers(text), &noted, has_all);
                    match room.song.adopt(&text, stood) {
                        Adopted::Behind => {}
                        Adopted::Another if far => {
                            let why = "is another song than the one that comes through the cable. Give it another name";
                            return Err(format!("{} {why}", self.song.display()));
                        }
                        // (`look` finds it)
                        Adopted::New | Adopted::Another => sheet.unread(),
                        Adopted::Unclear => drop(keep_beside(&self.song, &text)?),
                    }
                }
                sheet
            }
            Paper::Its(_) => {
                room.song.recall(&noted::find(&self.song));
                begins(&mut room.song, &self.song, None)?
            }
            Paper::Own(path) => {
                let (noted, mut stood) = (room.song.recall(&noted::find(path)), None);
                if path.exists() {
                    let left = patiently(|| std::fs::read(path)).map_err(|e| format!("{}: {e}", path.display()))?;
                    let song = &room.song;
                    let says = String::from_utf8_lossy(&left);
                    let has_all = |before, there| song.has_what_came(before, there, &says);
                    let last = had_read(path, hash(&left), |text| song.remembers(text), &noted, has_all);
                    self.before = String::from_utf8(left).ok().map(|left| (left, song.text_noted(last)));
                    stood = Some(last);
                }
                begins(&mut room.song, path, stood)?
            }
        };
        sheet.inherit();
        sheet.unheard(|stood| room.song.has_lost(stood));
        sheet.note(Some(room.song.note(None)));
        room.own = matches!(self.paper, Paper::Own(_));
        self.inner.send(&mut room);
        drop(room);
        let still = set_aside_before(&end_of(if let Paper::Own(path) = &self.paper { path } else { &self.song }));
        self.paper = Paper::Open(sheet);
        self.inner.ring();
        still.iter().for_each(|there| self.say_where(there));
        Ok(())
    }

    /// Does this text take the whole song away, and is it perhaps not meant? An empty one
    /// always has to be saved twice. But whoever works alone may begin a new song with
    /// one save, and where there is no note yet nobody loses any.
    fn has_to_ask(&self, text: &str) -> bool {
        let beside = self.guest.upgrade().is_some_and(|guest| guest.room.lock().own);
        let room = self.inner.room.lock();
        if !room.song.takes_all(text) {
            return false;
        }
        if text.trim().is_empty() {
            return true;
        }
        // (the window beside the song's own file belongs to whoever writes there)
        let own = usize::from(!room.own && !beside);
        let others = room.song.here().iter().filter(|who| is_somebody(who)).count() > own;
        let now = room.song.text().to_string();
        drop(room);
        let has_notes = || match Hand::read(&now, self.song.parent()) {
            Ok(hand) => (0..hand.steps.len()).any(|i| hand.is_grip(i)),
            // (what else can't be read may have some)
            Err(why) => !why.contains("song contains no events"),
        };
        others && has_notes()
    }

    /// Whether the song reader takes this text. What it didn't take before, a
    /// recording that isn't on this machine for example, is not this writer's
    /// doing.
    fn can_be_read(&mut self, text: &str) -> Result<(), String> {
        if self.inner.room.lock().fenced {
            fence::check(text)?;
        }
        let folder = self.song.parent();
        let read = |hand: &Option<Hand>, text: &str| match hand {
            Some(hand) => hand.again(text),
            None => Hand::read(text, folder),
        };
        let why = match read(&self.hand, text) {
            Ok(hand) => {
                self.hand = Some(hand);
                return Ok(());
            }
            Err(why) => why,
        };
        let now = self.inner.room.lock().song.text().to_string();
        match read(&self.hand, &now) {
            Err(before) if without_line(&before) == without_line(&why) => Ok(()),
            _ => Err(why),
        }
    }

    /// What was just written in the file still counts, and the others hear
    /// everything before we go.
    fn leave(mut self) {
        let began = Instant::now();
        let mut since = began;
        let mut looks = 0;
        loop {
            // (an old file is looked at as long as ever. If somebody goes on and on writing
            // there it's left for the next one, before whoever comes gives up on us)
            let has_old = began.elapsed() < COMES
                && matches!(&self.paper, Paper::Open(sheet) if sheet.has_old())
                && is_last(&self.inner.room.lock());
            // (what stands in no file any more has to come in, however slow the disk
            // is, and then it has as long to be written. And no empty file stays behind)
            let waits = |sheet: &Sheet| sheet.has_before() || sheet.is_blank();
            let is_late = self.late.is_some() || matches!(&self.paper, Paper::Open(sheet) if waits(sheet));
            if has_old || is_late {
                since = Instant::now();
            }
            let unclear = match &self.paper {
                Paper::Open(sheet) => {
                    let room = self.inner.room.lock();
                    let is_read = room.broken.is_none() && !sheet.is_gone();
                    let unsaved = is_read && room.song.unsaved().is_some();
                    let waits = has_old || sheet.is_unclear() || sheet.is_blank();
                    unsaved || waits || self.late.is_some() || self.is_in_doubt()
                }
                // (the song has come, but isn't in its file yet)
                Paper::Its(_) => self.inner.room.lock().song.version() > 0,
                Paper::Nowhere | Paper::Own(_) => break,
            };
            if looks >= 3 && !(unclear && since.elapsed() < LAST) {
                if !self.goes() {
                    break;
                }
                (since, looks) = (Instant::now(), 0);
            }
            self.look();
            std::thread::sleep(LOOK_EVERY / 2);
            looks += 1;
        }
        let mut room = self.inner.room.lock();
        if matches!(self.paper, Paper::Open(_)) && !room.own && is_last(&room) {
            since::leave(&self.song, room.song.began(), room.song.text(), &room.song.written());
            // (its file is gone, and some of the song is in no other. So there is one again)
            match (room.song.unsaved(), &self.paper) {
                _ if self.song.exists() => {}
                (Some((version, text)), _) => {
                    let _ = Sheet::new(&self.song, &text, room.song.note(Some((version, &text))), None);
                }
                (None, Paper::Open(sheet)) => sheet.lie_beside(room.song.text()),
                _ => {}
            }
        }
        room.song.goodbye();
        self.inner.send(&mut room);
        let mut with = std::mem::take(&mut room.ways).len();
        drop(room);
        if let Paper::Open(sheet) = &mut self.paper {
            sheet.come_back();
        }
        let since = Instant::now();
        while with > 0 {
            match self.words.recv_timeout(LAST.saturating_sub(since.elapsed())) {
                Ok(Word::Gone(_)) => with -= 1,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }

    /// One's own file goes with its owner, unless it says something that nobody has heard.
    /// False: it stays, or has gone already.
    fn goes(&mut self) -> bool {
        let Paper::Open(sheet) = &mut self.paper else { return false };
        let room = self.inner.room.lock();
        let goes = room.own && room.broken.is_none() && room.song.unsaved().is_none();
        goes && !sheet.is_gone() && sheet.go()
    }
}

/// Take what somebody has written in the file. An older text may be an old copy, so
/// it does nothing. But whoever saves it in their own file twice wants it back. One
/// that `asks` is set aside first. (What is found where the file stood before is no second
/// save: the same text may lie there twice, or come back into its place. And an old one that
/// was `left` by somebody who was killed is nothing they have to be told of.)
fn take(
    room: &mut Room,
    old: &mut Option<String>,
    text: String,
    (stood, when): (Option<u64>, SystemTime),
    asks: bool,
    left: bool,
) -> Result<(), Refused> {
    let song = &mut room.song;
    let is_meant = stood.is_none() && old.as_ref() == Some(&text);
    let made = if is_meant {
        let all = Splice { at: 0, old: song.text().to_string(), new: text.clone() };
        song.edit(song.version(), &[all])?
    } else if asks {
        song.ask(&text, stood.is_some())?
    } else if let Some(stood) = stood {
        song.outside_before(&text, stood)?
    } else {
        song.outside_at(&text, when)?
    };
    let is_old = room.own && !left && made.is_none() && text != song.text();
    room.stale += usize::from(is_old);
    // (saved twice, so they have seen it)
    if made.is_some() && !is_meant && !left {
        room.missed = (room.saves, song.missed().to_vec());
    }
    if stood.is_none() {
        *old = is_old.then_some(text);
    }
    Ok(())
}

/// The song's file is there, or whoever has it, or will have it, brings it back.
fn find(song: &Path) -> std::io::Result<()> {
    let there = patiently(|| std::fs::metadata(song).map(drop));
    there.or_else(|e| if can_come_back(song) { Ok(()) } else { Err(e) })
}

/// Not the one that has the file, and not one with a cable.
pub(super) fn is_somebody(who: &str) -> bool {
    ![FILE, CABLE].contains(&called(who))
}

/// Is the song what its file says? Only if nobody has it: not the guest whose
/// place this is, and not the other end of a cable. If there is only a file at
/// both ends, the names decide who is first. But nobody `others` came for the
/// song waits for a cable.
fn may_begin(guest: &Room, others: bool, spoke: &mut Option<Instant>) -> bool {
    if guest.song.version() > 0 || !guest.far || others {
        return guest.song.version() == 0;
    }
    guest.song.neighbours().filter(|who| called(who) != FILE).any(|who| {
        let since = spoke.get_or_insert_with(Instant::now);
        called(who) != CABLE || guest.song.me() < who || since.elapsed() > YOU_FIRST
    })
}

/// Does nobody have this file after us? The song's is next for those who are here.
fn is_last(room: &Room) -> bool {
    room.own || room.ways.is_empty()
}

/// `line 12: that is no note` without the first part: lines move.
fn without_line(why: &str) -> &str {
    why.split_once(": ").filter(|(line, _)| line.starts_with("line ")).map_or(why, |(_, why)| why)
}

fn any_animal() -> &'static str {
    // (the letters behind the dot are drawn anew each time)
    let drawn = new_name("").bytes().fold(0, |sum, b| (sum * 31 + b as usize) % 1009);
    ANIMALS[drawn % ANIMALS.len()]
}

/// Say to somebody what comes, until nothing more does or they are gone.
fn speak(lines: Receiver<String>, mut mouth: impl Write) {
    for lines in lines {
        if mouth.write_all(lines.as_bytes()).and_then(|()| mouth.flush()).is_err() {
            break;
        }
    }
}

/// Hear what somebody says, to the end.
fn listen(ear: impl Read, link: usize, post: SyncSender<Word>) {
    let mut ear = BufReader::new(ear);
    loop {
        let mut line = Vec::new();
        let read = ear.by_ref().take(LONGEST_LINE as u64 + 1).read_until(b'\n', &mut line);
        // (without its end a line was cut off, or is too long)
        let whole = read.is_ok() && line.last() == Some(&b'\n');
        let Some(line) = String::from_utf8(line).ok().filter(|_| whole) else { break };
        if post.send(Word::Heard(link, line)).is_err() {
            return;
        }
    }
    let _ = post.send(Word::Gone(link));
}

/// What goes in at one end comes out at the other, inside this program.
fn tube() -> (Ear, Mouth) {
    let (to, from) = channel();
    (Ear { from, has: Vec::new(), at: 0 }, Mouth(to))
}

struct Mouth(Sender<Vec<u8>>);

struct Ear {
    from: Receiver<Vec<u8>>,
    has: Vec<u8>,
    at: usize,
}

impl Write for Mouth {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.send(bytes.to_vec()).map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Ear {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.at == self.has.len() {
            let Ok(has) = self.from.recv() else { return Ok(0) };
            (self.has, self.at) = (has, 0);
        }
        let n = into.len().min(self.has.len() - self.at);
        into[..n].copy_from_slice(&self.has[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}
