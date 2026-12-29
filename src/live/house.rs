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
// away. If that program goes, one of the guests has door and file from then on.
//
// Whoever has a file writes down all that happens to it (journal.rs), before anybody else hears of
// it and before anything is moved. So the next one, tomorrow or after a kill, reads the song there,
// and only then looks at what has been saved since.

use super::door::{Door, Knock};
use super::journal::{Book, Stood};
use super::sheet::{patiently, set_aside_before, Found, Sheet, BLINK};
use super::{called, fence, hash, left, new_name, Aside, Change, Refused, Saved, Song, Stays, Went, LONGEST_LINE};
use crate::aside::{self, end_of};
use crate::hand::{Hand, Splice};
use parking_lot::{Mutex, MutexGuard};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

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
/// If there is only a file at both ends of a cable, how long the second waits
/// for the first.
const YOU_FIRST: Duration = Duration::from_secs(2);
/// How often a text that can't be read is tried again: a recording it names may
/// have come.
const TRY_AGAIN: Duration = Duration::from_secs(1);
/// So long it is said that something was left there.
const LEFT: Duration = Duration::from_secs(20);
/// What somebody else's Patina has moved aside is only named if it still lies there after this.
const STRANGE: Duration = Duration::from_secs(60);
/// What the one that has the file is called, and one with a cable.
pub(super) const FILE: &str = "file";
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
    /// Something in the file couldn't come in as it was saved there: what became of it, and where it
    /// is. (Only for a while.)
    pub left: Option<String>,
    /// How often my own file was saved as the song was before others changed it.
    /// That does nothing, unless it's saved once more.
    pub stale: usize,
    /// The lines that went, mine and those of whoever has no name. If everything was asked for, those
    /// that no program of mine has shown yet, and `unseen` are the edits that none has.
    pub went: Vec<Went>,
    pub unseen: Vec<usize>,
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
    saves: usize,
    missed: (usize, Vec<usize>),
    broken: Option<String>,
    trouble: Option<String>,
    /// Why nothing that is done to the file can be written down.
    unwritten: Option<String>,
    /// Files with what came too late for the song, what is said of them, and since when.
    left: Option<(Vec<String>, String, Instant)>,
    /// What became of the last save, if it isn't what anybody would think, and since when.
    said: Option<(String, Instant)>,
    /// The way to the one that has the file.
    home: Option<usize>,
    /// That one has another song.
    is_other: bool,
    /// Whoever sits here has said a name, so somebody can write down what they have been shown: up to
    /// this version, so far.
    named: bool,
    shown: usize,
    /// Nothing goes out now: it isn't written down yet.
    held: bool,
    /// This is one with a cable, the way there, and why it ended.
    far: bool,
    cable: Option<usize>,
    ended: Option<String>,
    /// We have left, and this may not have arrived.
    unkept: Option<String>,
    /// Somebody elsewhere has the song open too.
    fenced: bool,
    /// The cable has looked at the text of this version, and passes nothing on any
    /// more.
    checked: usize,
    shut: bool,
}

impl Room {
    /// Everyone who could lose something, but for so many.
    fn others(&self, but: usize) -> bool {
        self.song.here().iter().filter(|who| is_somebody(who)).count() > but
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

/// What the one that has just got the file knows about the song, if no journal says what it is.
struct Beginning {
    /// Whose place it is.
    guest: Weak<Inner>,
    /// When the other end of the guest's cable was first heard.
    spoke: Option<Instant>,
}

/// How the file was left, until all that lies there has been read.
struct First {
    /// The last text that the journal knows. It may have been about to come.
    ours: u64,
    version: usize,
    /// Everybody had left, and when the file was written then.
    over: Option<u64>,
}

impl House {
    /// Open the song at this path together with everyone who has it open.
    /// Without a name one is an animal.
    pub fn open(song: &Path, name: Option<&str>) -> Result<House, String> {
        find(song).map_err(|e| format!("{}: {e}", song.display()))?;
        Self::enter(song, name, COMES, false)
    }

    /// The same with a file of one's own beside the song's: `x.lark.song`. What
    /// is saved there the others hear, and what they do is written there. A song
    /// that isn't here yet may still come through a cable.
    pub fn join(song: &Path, name: Option<&str>, patience: Duration) -> Result<(House, PathBuf), String> {
        let house = Self::enter(song, name, patience, true)?;
        let own = own_file(song, &house.name());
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
        let house = Self::guest(song, &new_name(CABLE), None)?;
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

    fn enter(song: &Path, name: Option<&str>, patience: Duration, own: bool) -> Result<House, String> {
        let mut is_other = false;
        loop {
            let me = new_name(name.unwrap_or(any_animal()));
            let known = own.then(|| Book::open(&me, &own_file(song, &me)));
            let house = Self::guest(song, &me, known.map(|known| if is_other { known.1.anew(&me) } else { known }))?;
            house.0.inner.room.lock().named = name.is_some();
            house.go_in(song)?;
            let done = house.wait_for_the_song(song, patience);
            // (what had been written down for this file belongs to another song)
            if done.is_err() && own && !is_other && house.0.inner.room.lock().is_other {
                is_other = true;
                continue;
            }
            done?;
            // (who else is here is said right after the song)
            std::thread::sleep(LOOK_EVERY);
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

    fn guest(song: &Path, me: &str, known: Option<(Song, Book)>) -> Result<House, String> {
        if !song.extension().is_some_and(|e| e.eq_ignore_ascii_case("song")) {
            return Err(format!("{}: only a .song has a text that several can change", song.display()));
        }
        let known = known.unwrap_or_else(|| (Song::join(me), Book::default()));
        Ok(Self::start(known, song, Paper::Nowhere, Some(Arc::default())))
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
        let me = new_name(FILE);
        let (mut song, mut book) = Book::open(&me, path);
        let room = guest.room.lock();
        let is_other = room.song.version() > 0 && room.song.began() != song.began();
        // (somebody at the other end of a cable has the same text, but not what was done to it here.
        // So if nobody was in the middle of something the song begins with its file)
        let is_far = room.far && room.song.version() == 0 && book.known.is_over;
        drop(room);
        if !book.is_new() && (is_other || is_far) {
            (song, book) = book.anew(&me);
        }
        let beginning = Beginning { guest: Arc::downgrade(guest), spoke: None };
        let house = Self::start((song, book), path, Paper::Its(beginning), None);
        let bell = Arc::downgrade(guest);
        house.on_news(move || bell.upgrade().into_iter().for_each(|guest| guest.ring()));
        let ((their_ear, mouth), (ear, their_mouth)) = (tube(), tube());
        guest.meet(ear, mouth, Is::Home);
        house.0.inner.meet(their_ear, their_mouth, Is::Guest);
        house
    }

    fn start((song, book): (Song, Book), path: &Path, paper: Paper, place: Option<Arc<Place>>) -> House {
        let (post, words) = sync_channel(256);
        let room = Room {
            song,
            ways: Vec::new(),
            own: false,
            stale: 0,
            saves: 0,
            missed: (0, Vec::new()),
            broken: None,
            trouble: None,
            unwritten: None,
            left: None,
            said: None,
            home: None,
            is_other: false,
            named: false,
            shown: 0,
            // (whoever comes hears of the song once it's clear what it is)
            held: matches!(paper, Paper::Its(_)),
            far: false,
            cable: None,
            ended: None,
            unkept: None,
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
            book,
            first: None,
            late: Vec::new(),
            beside: None,
            unclear: None,
            kept: 0,
            asked: None,
            leaves: false,
            strange: Some(Instant::now()),
            doubt: None,
            tried: Instant::now(),
            portion: 10,
            away: None,
            back: false,
        };
        let thread = std::thread::spawn(move || host.run());
        House(Arc::new(Roof { inner, thread: Some(thread), place }))
    }

    fn wait_for_the_song(&self, song: &Path, patience: Duration) -> Result<(), String> {
        let since = Instant::now();
        loop {
            let theirs = self.keeper(|room| room.trouble.clone());
            let room = self.0.inner.room.lock();
            if room.song.version() > 0 && room.song.is_told() {
                return Ok(());
            }
            if let Some(why) = room.trouble.clone().or(theirs) {
                return Err(why);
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
        let why = |room: &Room| room.trouble.clone().or_else(|| room.unwritten.clone());
        let own = why(&self.0.inner.room.lock());
        own.or_else(|| self.keeper(why))
    }

    /// Leave the song, and hear what may not have arrived.
    pub fn leave(self) -> Option<String> {
        let inner = Arc::clone(&self.0.inner);
        drop(self);
        let room = inner.room.lock();
        room.unkept.clone()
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
        let said = |room: &Room| room.said.clone().filter(|(_, since)| since.elapsed() < LEFT);
        let said_there = self.keeper(said);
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
        let said = said(&room).or(said_there).map(|(what, _)| what);
        let unseen = if since == 0 { song.unseen() } else { Vec::new() };
        let went = song.went(&if since == 0 { unseen.clone() } else { (since..song.version()).collect() });
        let mut missed = edits.iter().min().map_or(Vec::new(), |first| song.changes(*first));
        missed.retain(|change| edits.contains(&change.edit));
        let is_written = song.unsaved().is_none() && there.is_none_or(|text| text == song.text());
        let waits = room.broken.is_some() || room.trouble.is_some() || room.unwritten.is_some();
        let is_there = !room.own || is_written || waits;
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
            left: [left, said].into_iter().flatten().reduce(|a, b| format!("{a}. {b}")),
            stale: room.stale,
            went,
            unseen,
            saves: room.saves,
            missed: (room.missed.0, missed),
            is_there,
        }
    }

    /// Whoever sits here has been shown all of this version now. What goes later they are told, also if
    /// they are away until then.
    pub fn shown(&self, version: usize) {
        let mut room = self.0.inner.room.lock();
        if room.named && room.shown < version {
            let (home, before) = (room.home, room.shown);
            room.shown = version;
            room.song.shown(home, before, version);
            self.0.inner.send(&mut room);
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
        if room.held {
            return;
        }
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
            // (they may never have heard what I have been shown)
            Is::Home => (room.home, room.shown) = (Some(link), 0),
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
    /// What has happened to the file, if it's ours.
    book: Book,
    /// Until all that lay there when we came has been read.
    first: Option<First>,
    /// What lies aside and can't be read yet.
    late: Vec<Found>,
    /// The song's file says this, and it can't go into the song. It lies beside it as soon as the song
    /// stands there.
    beside: Option<Stood>,
    /// What the song's file said that nobody could place. An editor may still have it open, and what it
    /// lacks would go out of the song.
    unclear: Option<String>,
    /// The song's own file has the first so many changes, as the one says that has it. And when that
    /// was asked last: on which link, and for how many.
    kept: usize,
    asked: Option<(usize, usize)>,
    /// We are about to leave.
    leaves: bool,
    /// Until what others have left there has been named.
    strange: Option<Instant>,
    /// Since when the file's text can't be read, and when that was last tried.
    doubt: Option<Instant>,
    tried: Instant,
    /// So many lines are heard in one step.
    portion: usize,
    /// Since when the song's file isn't there, though it was. And whether the song is to come there
    /// all the same.
    away: Option<Instant>,
    back: bool,
}

impl Host {
    fn run(mut self) {
        if matches!(self.paper, Paper::Its(_)) {
            if !self.book.is_new() {
                self.comes_to(&self.song.clone());
            }
            let mut room = self.inner.room.lock();
            room.held = false;
            self.inner.send(&mut room);
        }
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
        let heard = room.song.hear(link, &lines);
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
                room.is_other = why == Refused::OtherSong;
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
        let took = since.elapsed();
        passes_on(&self.inner, &mut self.book, &mut room);
        drop(room);
        match took {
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
        if matches!(self.paper, Paper::Its(_) | Paper::Own(_)) {
            let done = self.write_down();
            self.trouble(done.err());
        }
        let Paper::Open(sheet) = &mut self.paper else { return };
        if self.doubt.is_some() && self.tried.elapsed() > TRY_AGAIN {
            sheet.unread();
        }
        let late = (!self.late.is_empty()).then(|| self.late.remove(0));
        if let Some(found) = late.or_else(|| sheet.look()) {
            // (a network drive has only now moved the song away for a program that was killed: here is
            // where it went, so it comes back. Who moves it away themselves keeps it)
            if found.aside.is_some() && sheet.is_missing() {
                self.inner.room.lock().song.stands(String::new());
                self.back = true;
            }
            self.takes(found);
        }
        let Paper::Open(sheet) = &mut self.paper else { return };
        if sheet.came_to_nothing() {
            sheet.answered();
            self.inner.room.lock().saves += 1;
            self.inner.ring();
        }
        self.puts();
        self.tidies();
    }

    /// The song goes into its file, unless somebody has just written there. While nothing can be written
    /// down only whoever is alone goes on: then all of it stands in the file itself.
    fn puts(&mut self) {
        let Paper::Open(sheet) = &mut self.paper else { return };
        let mut room = self.inner.room.lock();
        // (what others have done here and what I have done meanwhile)
        passes_on(&self.inner, &mut self.book, &mut room);
        if room.broken.is_some() || sheet.is_unclear() || sheet.is_gone() || !self.late.is_empty() {
            return;
        }
        // (whoever has taken the file away keeps it: nothing new comes where it stood, and after an
        // instant everybody hears why. Once it's back the song goes into it again)
        if sheet.is_away() && !self.back {
            drop(room);
            let since = *self.away.get_or_insert_with(Instant::now);
            if since.elapsed() > BLINK {
                let name = self.song.file_name().unwrap_or_default().to_string_lossy();
                self.trouble(Some(format!("{name} isn't there any more. The song goes into it again once it is back")));
            }
            return;
        }
        self.away = None;
        let may = self.book.is_whole() || !room.own && !room.others(1);
        let unsaved = room.song.unsaved();
        // (somebody has saved just what the song says: so it has come there without us)
        let version = room.song.version();
        if unsaved.is_none() && self.book.is_behind(version) {
            let text = room.song.text.clone();
            if let Some((stood, seen)) = sheet.stands(&text) {
                room.song.has_come(version, Some(text), seen);
                self.book.came(&room.song, version, stood, seen);
                passes_on(&self.inner, &mut self.book, &mut room);
            }
        }
        drop(room);
        let Some((version, text)) = unsaved.filter(|_| may) else {
            return self.trouble(None);
        };
        // (what can't be written now is tried again at the next look)
        match sheet.write(&text) {
            Ok(Some(put)) => {
                self.back = false;
                let mut room = self.inner.room.lock();
                room.song.put = self.book.known.put(sheet.mark(), put.number).unwrap_or(room.song.put + 1);
                room.song.has_come(version, Some(text), put.seen);
                self.book.came(&room.song, version, put.stood, put.seen);
                passes_on(&self.inner, &mut self.book, &mut room);
                drop(room);
                let beside = self.beside.take().and_then(|stood| sheet.that_said(stood));
                self.trouble(None);
                if let Some(aside) = beside {
                    self.set_aside(&aside);
                }
            }
            Ok(None) => {}
            Err(why) => self.trouble(Some(why)),
        }
    }

    /// What had made way goes once the song has all of it, on the disk too. And whoever waits to hear
    /// that the song's file has theirs hears it now.
    fn tidies(&mut self) {
        let Paper::Open(sheet) = &mut self.paper else { return };
        let mut room = self.inner.room.lock();
        let is_there = room.song.unsaved().is_none() && room.broken.is_none();
        let may = self.book.is_whole() || !room.own && !room.others(1);
        if room.own {
            let version = room.song.version();
            self.asked.take_if(|(link, _)| room.home != Some(*link));
            if let Some((_, asked)) = self.asked.take_if(|(link, _)| room.song.is_kept(*link)) {
                self.kept = asked;
            }
            let wants = (sheet.has_old() || self.leaves) && self.kept < version && self.asked.is_none();
            if let Some(home) = room.home.filter(|_| wants) {
                room.song.asks_to_keep(home);
                self.asked = Some((home, version));
                self.inner.send(&mut room);
            }
        } else if is_there && self.book.is_whole() {
            let version = room.song.version();
            room.song.keeps(version);
            self.inner.send(&mut room);
        }
        let kept = room.own.then_some(self.kept);
        drop(room);
        // (while a text that can't be read stands in the song's place, what lies aside may be all that
        // is left of the song)
        if may && !sheet.is_put_back() {
            sheet.clear(|_, stood| self.book.has(&stood, kept));
        }
        if self.strange.is_some_and(|since| since.elapsed() > STRANGE) {
            self.strange = None;
            let [_, theirs] = sheet.others();
            self.names(&theirs, "somebody else's Patina has moved it there, perhaps on another computer");
        }
    }

    /// Somebody has saved this in the file, or in the one that lay there before.
    fn takes(&mut self, found: Found) {
        let Paper::Open(sheet) = &mut self.paper else { return };
        let Found { text, stood, aside } = &found;
        let is_ours = self.first.as_ref().is_some_and(|first| first.ours == stood.is);
        // (what lies aside under the same name with the same text was read already)
        let is_there = aside.as_ref().is_some_and(|aside| self.book.knows_there(aside, stood));
        let mut room = self.inner.room.lock();
        if self.book.knows(stood) || is_ours || is_there {
            let version = self.first.as_ref().map_or(0, |first| first.version);
            let is_known = self.book.knows(stood);
            match (aside, text) {
                (None, Ok(text)) if is_known => room.song.stands(text.clone()),
                // (whoever was here had just put it there)
                (None, Ok(text)) => {
                    let seen = sheet.now();
                    room.song.has_come(version, Some(text.clone()), seen);
                    self.book.came(&room.song, version, *stood, seen);
                }
                (Some(_), Ok(text)) if !is_known => {
                    let knew = (version, Vec::new());
                    let took = super::Took { knew, made: None, other: false, once: false, cut: false };
                    self.book.read(&room.song, *stood, aside.as_ref(), &took, text);
                }
                _ => {}
            }
            return;
        }
        let is_empty = is_blank(text) && !room.song.text().trim().is_empty();
        drop(room);
        // (nobody has saved that: the power went, or a program was stopped)
        if (self.first.is_some() || aside.is_some()) && (is_empty || text.is_err()) {
            return self.lies_beside(found);
        }
        // (an editor may still have open what nobody could place. Saved as it was, nothing comes of it,
        // and with more in it, it lies beside the song too)
        let unclear = self.unclear.clone().filter(|_| aside.is_none());
        if let (Some(unclear), Ok(text)) = (unclear, text) {
            if self.inner.room.lock().song.is_from(&unclear, text) {
                if *text == unclear {
                    self.book.known.files.insert(*stood, 0);
                    self.inner.room.lock().song.stands(unclear);
                    return;
                }
                self.unclear = Some(text.clone());
                return self.lies_beside(found);
            }
        }
        let read = match text {
            Ok(text) if text.trim().is_empty() => Ok(()),
            Ok(text) => self.can_be_read(text),
            Err(why) => Err(why.clone()),
        };
        self.tried = Instant::now();
        self.doubt = (text.is_ok() && read.is_err()).then(|| self.doubt.unwrap_or(self.tried));
        let in_doubt = self.is_in_doubt();
        let Paper::Open(sheet) = &mut self.paper else { return };
        match aside {
            // (what it names may be missing for an instant only)
            Some(_) if in_doubt => return self.late.push(found),
            None if in_doubt => return sheet.unread(),
            Some(aside) if read.is_err() => {
                if !sheet.put_back(aside) {
                    self.lies_beside(found);
                }
                return;
            }
            _ => {}
        }
        let now = sheet.now();
        // (whoever saved it when nobody was here had read the last text, also if it's an older one, out
        // of git for example. Unless it's as old as it says: then a power cut has brought it back)
        let was_over = self.first.as_ref().and_then(|first| Some((first.over?, first.version)));
        let is_later = |(when, _): &(u64, usize)| aside.is_none() && stood.when > *when;
        let how = Saved {
            when: if stood.when > now { 0 } else { stood.when },
            aside: aside.as_ref().and_then(|aside| self.book.known.put(&aside.mark, aside.number)),
            knew: was_over.filter(is_later).filter(|_| !self.inner.room.lock().own).map(|(_, version)| version),
            cut: self.first.as_ref().is_some_and(|first| first.over.is_none()),
        };
        let asks = read.is_ok() && how.knew.is_none() && text.as_ref().is_ok_and(|text| self.has_to_ask(text));
        let Paper::Open(sheet) = &mut self.paper else { return };
        let is_first = self.first.is_some();
        let is_saved = sheet.answered() || !is_first;
        let mut room = self.inner.room.lock();
        room.saves += usize::from(is_saved && !is_first);
        let was = room.broken.take();
        self.book.record(&room.song);
        let mut is_older = false;
        match read.and(text.as_ref().map_err(String::clone)) {
            Ok(text) => {
                match if asks { room.song.asks(text, how) } else { room.song.takes(text, how) } {
                    Ok(took) => {
                        self.book.read(&room.song, *stood, aside.as_ref(), &took, text);
                        says(&mut room, &took, text, asks, is_first);
                    }
                    Err(Refused::Older) => is_older = true,
                    Err(why) => room.broken = Some(why.to_string()),
                }
            }
            Err(why) => room.broken = Some(why),
        }
        // (what can't be read in the song's file still stands there)
        if is_older || aside.is_some() && room.broken.is_none() {
            room.broken.clone_from(&was);
        }
        let is_told = !is_saved && was.is_some() && was == room.broken;
        passes_on(&self.inner, &mut self.book, &mut room);
        drop(room);
        if is_older {
            self.lies_beside(found);
        } else if !is_told {
            self.inner.ring();
        }
    }

    /// This can't go into the song: it can't be read, or nobody knows what it was made from. But
    /// everybody can see that it's there.
    fn lies_beside(&mut self, found: Found) {
        // (in an empty one there is nothing that anybody could miss. But an old file that somebody
        // has emptied is theirs, as one that can't be read is)
        if is_blank(&found.text) && found.aside.is_none() {
            self.book.known.files.insert(found.stood, 0);
            let mut room = self.inner.room.lock();
            room.song.stands(String::new());
            say(&mut room, "the file was empty, and nobody had taken the song out. So it stands there again".to_string());
            return;
        }
        match &found.aside {
            Some(aside) => self.set_aside(aside),
            // (it stays until the song is there)
            None => {
                self.beside = Some(found.stood);
                self.inner.room.lock().song.stands(found.text.unwrap_or_default());
            }
        }
    }

    fn set_aside(&mut self, aside: &aside::Aside) {
        let Paper::Open(sheet) = &mut self.paper else { return };
        match sheet.set_aside(aside) {
            Ok(to) => {
                // (they can compare it with the song themselves)
                sheet.answered();
                self.inner.room.lock().saves += usize::from(self.first.is_none());
                self.say_where(&to);
            }
            Err(why) => self.trouble(Some(why)),
        }
    }

    /// These lie beside the song, and why.
    fn names(&self, all: &[PathBuf], why: &str) {
        if !all.is_empty() {
            let name = |path: &PathBuf| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let all: Vec<String> = all.iter().map(name).collect();
            let lies = if all.len() == 1 { "lies" } else { "lie" };
            say(&mut self.inner.room.lock(), format!("{} {lies} beside the song: {why}", all.join(", ")));
            self.inner.ring();
        }
    }

    /// This has a name now that everybody sees.
    fn say_where(&self, to: &Path) {
        let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut room = self.inner.room.lock();
        let mut files = room.left.take().map_or(Vec::new(), |(files, _, _)| files);
        // (it may have been named already, as it was set aside)
        if !files.contains(&name) {
            files.push(name);
        }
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
        let unwritten = self.book.why.clone().filter(|_| matches!(self.paper, Paper::Open(_)));
        let is_new = room.trouble != why && !(why.is_none() && away);
        if is_new || room.unwritten != unwritten {
            if is_new {
                room.trouble = why;
            }
            room.unwritten = unwritten;
            drop(room);
            self.inner.ring();
        }
    }

    /// Once the song has come, put it on paper. Or nobody has it, and it's what the
    /// file says.
    fn write_down(&mut self) -> Result<(), String> {
        let path = match &self.paper {
            Paper::Its(_) => self.song.clone(),
            Paper::Own(path) => path.clone(),
            Paper::Nowhere | Paper::Open(_) => return Ok(()),
        };
        let (mut begin, mut far) = (false, false);
        let room = self.inner.room.lock();
        let (has, others) = (room.song.version() > 0, room.ways.len() > 1);
        if let Paper::Its(beginning) = &mut self.paper {
            if let Some(guest) = beginning.guest.upgrade() {
                let theirs = guest.room.lock();
                (begin, far) = (may_begin(&theirs, others, &mut beginning.spoke), theirs.far);
            }
            if !has && !begin {
                return Ok(());
            }
        }
        if has && !room.song.is_told() {
            return Ok(());
        }
        let own = matches!(self.paper, Paper::Own(_));
        drop(room);
        match &self.book.why {
            Some(why) if own => return Err(why.clone()),
            // (no song yet: it may come over a cable, or somebody is just putting it there)
            _ if !has && !path.exists() && !can_come_back(&path) => return Ok(()),
            _ => {}
        }
        if !self.book.is_new() {
            self.comes_to(&path);
            return Ok(());
        }
        // Nothing is written down yet
        let back = if own { None } else { aside::back(&path, |_| None) };
        let mut sheet = Sheet::open(&path, Vec::new());
        let found = sheet.first();
        let mut room = self.inner.room.lock();
        room.own = own;
        if !has {
            let Some(found) = found else { return Ok(()) };
            let name = |why: String| format!("{}: {why}", path.display());
            room.song.start(&found.text.map_err(name)?).map_err(|why| name(why.to_string()))?;
            self.book.begin(&mut room.song, sheet.mark());
            let (text, seen) = (room.song.text().to_string(), sheet.now());
            room.song.has_come(1, Some(text), seen);
            self.book.came(&room.song, 1, found.stood, seen);
            self.paper = Paper::Open(sheet);
        } else {
            let is_one = |text: &String| room.song.is_one_with(text);
            if far && found.as_ref().is_some_and(|found| found.text.as_ref().is_ok_and(|text| !is_one(text))) {
                let why = "is another song than the one that comes through the cable. Give it another name";
                return Err(format!("{} {why}", path.display()));
            }
            self.book.begin(&mut room.song, sheet.mark());
            // (it may be from long ago, from before a cable broke, say)
            room.song.may_have_any();
            self.paper = Paper::Open(sheet);
            drop(room);
            let is_said = |text: &String| self.inner.room.lock().song.has_said(text);
            match found {
                // (it brings nothing, so once it has made way for the song it may go)
                Some(Found { text: Ok(text), stood, .. }) if is_said(&text) => {
                    let mut room = self.inner.room.lock();
                    self.book.record(&room.song);
                    let took = super::Took { knew: (0, Vec::new()), made: None, other: false, once: false, cut: false };
                    self.book.read(&room.song, stood, None, &took, &text);
                    room.song.stands(text);
                }
                // (what was read there nobody knows, for that file has no journal, or another song's)
                Some(found) if own => self.lies_beside(found),
                // (nor if it has a line that came later than the text it's closest to)
                Some(found) if found.text.as_ref().is_ok_and(|text| self.inner.room.lock().song.knew_more(text)) => {
                    self.unclear = found.text.clone().ok();
                    self.lies_beside(found)
                }
                Some(found) => self.takes(found),
                None => {}
            }
            room = self.inner.room.lock();
        }
        passes_on(&self.inner, &mut self.book, &mut room);
        drop(room);
        self.is_open(&path, back);
        Ok(())
    }

    /// The file is ours, and the journal says what the song is. So now comes what was saved there since,
    /// the oldest first.
    fn comes_to(&mut self, path: &Path) {
        let back = aside::back(path, |all| self.book.last_of(all));
        let mut sheet = Sheet::open(path, self.book.known.marks.clone());
        let mut room = self.inner.room.lock();
        room.own = matches!(self.paper, Paper::Own(_));
        let over = self.book.known.last.as_ref().filter(|_| self.book.known.is_over).map(|(_, stood, _)| stood.when);
        // (others may have told me more by now, but of that nothing can stand there)
        let version = self.book.known.version;
        let ours = hash(room.song.text_in(version).as_bytes());
        self.first = Some(First { ours, version, over });
        // (stopped between the file and its line here, and somebody has saved on top of that since)
        let came = self.book.known.last.as_ref().map_or(0, |(version, ..)| *version);
        room.song.may_have_come(came + 1..=version);
        self.book.begin(&mut room.song, sheet.mark());
        drop(room);
        let mut all: Vec<Found> = sheet.first().into_iter().chain(sheet.all_old()).collect();
        all.sort_by_key(|found| (found.stood.when, found.aside.is_none()));
        self.paper = Paper::Open(sheet);
        all.into_iter().for_each(|found| self.takes(found));
        self.is_open(path, back);
    }

    /// All that lay there has been read.
    fn is_open(&mut self, path: &Path, back: Option<String>) {
        self.puts();
        self.first = None;
        if let Some(back) = back {
            say(&mut self.inner.room.lock(), back);
        }
        if let Paper::Open(sheet) = &self.paper {
            let [ours, _] = sheet.others();
            self.names(&ours, "Patina was stopped while it wrote the song. It goes as soon as the song has all of it");
        }
        set_aside_before(&end_of(path)).iter().for_each(|there| self.say_where(there));
        self.inner.ring();
    }

    /// Does this text take the whole song away, and is it perhaps not meant? An empty one
    /// always has to be saved twice. But whoever works alone may begin a new song with
    /// one save, and where there is no note yet nobody loses any.
    fn has_to_ask(&self, text: &str) -> bool {
        let guest = self.guest.upgrade().map(|guest| {
            let room = guest.room.lock();
            (room.own, room.song.me().to_string())
        });
        let beside = guest.as_ref().is_some_and(|(own, _)| *own);
        let mut room = self.inner.room.lock();
        if !room.song.takes_all(text) {
            return false;
        }
        if text.trim().is_empty() {
            return true;
        }
        // (the window beside the song's own file belongs to whoever writes there. Whose place this is
        // is here also before it has said so: what lay in the file is read before anybody is heard)
        let here = room.song.here();
        let unheard = guest.is_some_and(|(_, me)| is_somebody(&me) && !here.contains(&me));
        let count = here.iter().filter(|who| is_somebody(who)).count() + usize::from(unheard);
        let others = count > usize::from(!room.own && !beside);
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
        self.leaves = true;
        loop {
            // (an old file is looked at as long as ever. If somebody goes on and on writing
            // there it's left for the next one, before whoever comes gives up on us)
            let has_old = began.elapsed() < COMES
                && matches!(&self.paper, Paper::Open(sheet) if sheet.has_old())
                && is_last(&self.inner.room.lock());
            // (what stands in no file any more has to come in, however slow the disk
            // is, and then it has as long to be written. And no empty file stays behind)
            let waits = |sheet: &Sheet| sheet.has_before() || sheet.is_blank();
            let is_late = !self.late.is_empty() || matches!(&self.paper, Paper::Open(sheet) if waits(sheet));
            if has_old || is_late {
                since = Instant::now();
            }
            let unclear = match &self.paper {
                Paper::Open(sheet) => {
                    let room = self.inner.room.lock();
                    let is_read = room.broken.is_none() && !sheet.is_gone();
                    let unsaved = is_read && room.song.unsaved().is_some();
                    let waits = has_old || sheet.is_unclear() || sheet.is_blank() || !self.is_kept(&room);
                    unsaved || waits || !self.late.is_empty() || self.is_in_doubt()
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
            // (the one that has the song's file answers)
            let mut next = self.words.try_recv().ok();
            while let Some(word) = next.take() {
                next = self.heed(word).or_else(|| self.words.try_recv().ok());
            }
            self.look();
            std::thread::sleep(LOOK_EVERY / 2);
            looks += 1;
        }
        self.ends();
        let mut room = self.inner.room.lock();
        room.song.goodbye();
        self.inner.send(&mut room);
        let mut with = std::mem::take(&mut room.ways).len();
        drop(room);
        let since = Instant::now();
        while with > 0 {
            match self.words.recv_timeout(LAST.saturating_sub(since.elapsed())) {
                Ok(Word::Gone(_)) => with -= 1,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }

    /// Has the song's own file all that I have, if this is somebody with another one?
    fn is_kept(&self, room: &Room) -> bool {
        !room.own || self.kept >= room.song.version()
    }

    /// Everybody has left this file, and that's written down if it says all that it should. If not it
    /// stays, and whoever comes next goes on from there.
    fn ends(&mut self) {
        let Paper::Open(sheet) = &mut self.paper else { return };
        let mut room = self.inner.room.lock();
        if !is_last(&room) {
            return;
        }
        let is_read = !sheet.has_old() && room.broken.is_none() && self.late.is_empty();
        if room.own {
            if is_read && self.book.is_whole() && self.kept >= room.song.version() && sheet.is_gone() {
                self.book.end();
                self.book.flush();
                return;
            }
            sheet.come_back();
            let is_mine = |edit: usize| called(room.song.who(edit)) == called(room.song.me());
            if (self.kept..room.song.version()).any(is_mine) {
                let (name, me) = (self.song.file_name().unwrap_or_default().to_string_lossy(), called(room.song.me()));
                let own = own_file(&self.song, me);
                let own = own.file_name().unwrap_or_default().to_string_lossy();
                let why = format!("{name} may not have what you saved last. It's in {own}, so start again as {me}");
                room.unkept = Some(why);
            }
            return;
        }
        // (a save that only asked has nobody left whom it asked: whoever has the file next begins
        // without it. That is written down also if an old file still lies there)
        room.song.lapse();
        passes_on(&self.inner, &mut self.book, &mut room);
        // (somebody has moved it away, and nobody else has the last text)
        if !self.song.exists() && room.song.version() > 0 {
            room.song.stands(String::new());
            self.back = true;
            drop(room);
            self.puts();
            room = self.inner.room.lock();
        }
        if is_read && self.book.is_whole() && room.song.unsaved().is_none() {
            self.book.end();
            self.book.flush();
        }
    }

    /// One's own file goes with its owner, unless it says something that nobody has heard.
    /// False: it stays, or has gone already.
    fn goes(&mut self) -> bool {
        let is_whole = self.book.is_whole();
        let Paper::Open(sheet) = &mut self.paper else { return false };
        let room = self.inner.room.lock();
        let goes = room.own && room.broken.is_none() && room.song.unsaved().is_none();
        goes && is_whole && self.kept >= room.song.version() && !sheet.is_gone() && sheet.go()
    }
}

/// All that has come into the song is on the disk, and only then it goes out. (The window asks this
/// room at every picture, so nobody keeps it closed while the disk takes its time.)
fn passes_on(inner: &Inner, book: &mut Book, room: &mut MutexGuard<Room>) {
    book.record(&room.song);
    if book.is_late() {
        let was = std::mem::replace(&mut room.held, true);
        MutexGuard::unlocked(room, || book.flush());
        room.held = was;
    }
    inner.send(room);
}

/// Everybody at this program hears that, for a while.
fn say(room: &mut Room, what: String) {
    let before = room.said.take().filter(|(said, since)| since.elapsed() < Duration::from_secs(1) && *said != what);
    let what = before.map_or(what.clone(), |(said, _)| format!("{said}. {what}"));
    room.said = Some((what, Instant::now()));
}

/// What has come of a save, where that isn't what whoever saved it would think.
fn says(room: &mut Room, took: &super::Took, text: &str, asks: bool, is_first: bool) {
    let file = if room.own { "your file" } else { "the song's file" };
    let is_old = took.made.is_none() && text != room.song.text();
    if took.cut {
        let why = "whoever saved it may have been stopped in the middle, so that end stays";
        say(room, format!("the end of the song is missing in {file}: {why}. If it was meant, save it once more"));
    } else if room.own && is_old && !asks && !is_first {
        room.stale += 1;
    } else if is_old && !asks {
        let why = "that's what the song said before others changed it, so nothing goes";
        say(room, format!("{file} was saved with an older text: {why}. If it was meant, save it once more"));
    }
    let twins = room.song.twins(took);
    if let [one, ..] = twins[..] {
        let line = |n: usize| room.song.text().lines().nth(n).unwrap_or("").trim().to_string();
        let says = format!(
            "lines {one} and {} may be the same one, changed: `{}` and `{}`. If so, take one of them out",
            one + 1,
            line(one - 1),
            line(one)
        );
        say(room, says);
    }
    if took.made.is_some() && !is_first {
        room.missed = (room.saves, room.song.missed().to_vec());
    }
}

fn is_blank(text: &Result<String, String>) -> bool {
    text.as_ref().is_ok_and(|text| text.trim().is_empty())
}

/// `x.lark.song`
fn own_file(song: &Path, who: &str) -> PathBuf {
    song.with_extension(format!("{}.song", called(who)))
}

/// The song's file is there, or whoever has it, or will have it, brings it back.
fn find(song: &Path) -> std::io::Result<()> {
    let there = patiently(|| std::fs::metadata(song).map(drop));
    there.or_else(|e| if can_come_back(song) { Ok(()) } else { Err(e) })
}

/// The song isn't there for an instant, for it was stopped while it gave its place to the next text.
pub(super) fn can_come_back(song: &Path) -> bool {
    aside::beside(&end_of(song)).iter().any(|aside| aside.is != aside::Is::Coming)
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
