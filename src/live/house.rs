// The House: one of those who have a song open, whoever it is.
//
// A window, an agent with a file of its own and a cable to another machine are
// the same thing here: a song (live.rs) with a name, and ways to the others. A
// thread of its own hears what they say. Whoever asks a House for something
// waits for one short step of that thread at most, and it never comes near the
// sound.
//
// The song's file belongs to one more House, called `file`, in the program that
// opened the song first. So whoever writes in the file with an editor is one
// of the others too, and the window is as much a guest as somebody far away.

use super::sheet::Sheet;
use super::{called, new_name, Aside, Change, Refused, Song, LONGEST_LINE};
use crate::hand::{Hand, Splice};
use parking_lot::Mutex;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often a file is looked at. A text counts once two looks agree.
const LOOK_EVERY: Duration = Duration::from_millis(40);
/// Nobody waits longer than about this for the thread, however much it hears.
const STEP: Duration = Duration::from_millis(8);
/// How long somebody who leaves waits until the others have heard everything.
const LAST: Duration = Duration::from_secs(1);
/// And how long somebody who comes waits for the song.
const COMES: Duration = Duration::from_secs(5);
/// What the one that has the file is called.
const FILE: &str = "file";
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
    /// The one that has the file, if it's in this program. It goes after us.
    keeper: Option<House>,
}

/// What somebody wants to know when there is something new.
pub struct News {
    pub version: usize,
    pub text: String,
    /// Since the version that was asked about. The places are in `text`.
    pub changes: Vec<Change>,
    /// All that is set aside.
    pub aside: Vec<Aside>,
    /// Everyone else who has the song open.
    pub here: Vec<String>,
    /// What somebody wrote in the file can't be read, with line and reason. Nobody
    /// has heard of it, and nothing new is written there until it can.
    pub broken: Option<String>,
}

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
    broken: Option<String>,
}

/// What reaches the thread.
enum Word {
    Heard(usize, String),
    Gone(usize),
    Over,
}

impl House {
    /// Open the song at this path together with everyone who has it open.
    /// Without a name one is an animal.
    pub fn open(song: &Path, name: Option<&str>) -> Result<House, String> {
        let keeper = Self::keep(song)?;
        let house = Self::start(Song::join(&name_for(name)), None, Some(keeper.clone()));
        let ((their_ear, mouth), (ear, their_mouth)) = (tube(), tube());
        let window = Arc::downgrade(&house.0.inner);
        keeper.on_news(move || window.upgrade().into_iter().for_each(|inner| inner.ring()));
        keeper.meet(their_ear, their_mouth);
        house.meet(ear, mouth);
        house.wait_for_the_song()?;
        Ok(house)
    }

    /// The one that has the file.
    fn keep(path: &Path) -> Result<House, String> {
        let (sheet, text) = Sheet::open(path)?;
        let song = Song::open(&new_name(FILE), &text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self::start(song, Some((sheet, path.to_path_buf())), None))
    }

    fn start(song: Song, file: Option<(Sheet, PathBuf)>, keeper: Option<House>) -> House {
        let (post, words) = sync_channel(256);
        let version = AtomicUsize::new(song.version());
        let room = Mutex::new(Room { song, ways: Vec::new(), broken: None });
        let inner = Arc::new(Inner { version, room, post, bells: Mutex::new(Vec::new()) });
        let (sheet, folder) = match file {
            Some((sheet, path)) => (Some(sheet), path.parent().map(Path::to_path_buf)),
            None => (None, None),
        };
        let host = Host { inner: Arc::clone(&inner), words, sheet, folder, hand: None, owed: None, portion: 10 };
        let thread = std::thread::spawn(move || host.run());
        House(Arc::new(Roof { inner, thread: Some(thread), keeper }))
    }

    fn wait_for_the_song(&self) -> Result<(), String> {
        let since = Instant::now();
        while self.version() == 0 {
            if since.elapsed() > COMES {
                return Err("nobody has told me the song".to_string());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// There is somebody else: what they say comes from `ear`, and what they
    /// should hear goes to `mouth`, line by line. It ends when either does.
    /// When we are done with them, `mouth` is dropped, and that has to end `ear`
    /// on the other side.
    pub fn meet(&self, ear: impl Read + Send + 'static, mouth: impl Write + Send + 'static) {
        self.0.inner.meet(ear, mouth);
    }

    /// What I am called in the changes.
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
        let room = self.0.inner.room.lock();
        let song = &room.song;
        News {
            version: song.version(),
            text: song.text().to_string(),
            changes: song.changes(since),
            aside: song.aside(),
            here: song.here().into_iter().filter(|who| called(who) != FILE).collect(),
            broken: room.broken.clone().or_else(|| self.0.keeper.as_ref()?.0.inner.room.lock().broken.clone()),
        }
    }

    /// My edit: what the text said in `version`, and what it says instead. If it
    /// doesn't fit any more it is set aside (`News::aside`).
    pub fn edit(&self, version: usize, splices: &[Splice]) -> Result<Option<usize>, Refused> {
        self.0.inner.act(|song| song.edit(version, splices))
    }

    /// Take back my own last change that still stands.
    pub fn undo(&self) -> Result<usize, Refused> {
        self.0.inner.act(Song::undo)
    }

    /// Take back this one, whoever made it.
    pub fn take_back(&self, edit: usize) -> Result<usize, Refused> {
        self.0.inner.act(|song| song.take_back(edit))
    }

    /// Make one that was set aside once more, on top of what is there now.
    pub fn again(&self, edit: usize) -> Result<Option<usize>, Refused> {
        self.0.inner.act(|song| song.again(edit))
    }
}

impl Drop for Roof {
    fn drop(&mut self) {
        let _ = self.inner.post.send(Word::Over);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Inner {
    /// Something of my own, and the others hear it at once.
    fn act<T>(&self, what: impl FnOnce(&mut Song) -> T) -> T {
        let mut room = self.room.lock();
        let done = what(&mut room.song);
        room.send();
        self.version.store(room.song.version(), Ordering::Release);
        done
    }

    fn meet(&self, ear: impl Read + Send + 'static, mouth: impl Write + Send + 'static) {
        let (to_them, lines) = channel();
        let link = {
            let mut room = self.room.lock();
            let link = room.song.connect();
            room.ways.push((link, to_them));
            room.send();
            link
        };
        let post = self.post.clone();
        std::thread::spawn(move || speak(lines, mouth));
        std::thread::spawn(move || listen(ear, link, post));
    }

    fn ring(&self) {
        self.bells.lock().iter().for_each(|bell| bell());
    }
}

impl Room {
    /// Everyone hears what they should hear next. Who has said goodbye, or
    /// something that isn't so, hears nothing more.
    fn send(&mut self) {
        let Self { song, ways, .. } = self;
        for (link, way) in ways.iter() {
            let lines = song.lines(*link);
            if !lines.is_empty() {
                let _ = way.send(lines.join("\n") + "\n");
            }
        }
        ways.retain(|(link, _)| song.is_linked(*link));
    }
}

/// The House's own thread, and what only that needs.
struct Host {
    inner: Arc<Inner>,
    words: Receiver<Word>,
    sheet: Option<Sheet>,
    folder: Option<PathBuf>,
    /// The file as it was read last, so that its recordings needn't be opened
    /// again.
    hand: Option<Hand>,
    /// What still has to go into the file.
    owed: Option<String>,
    /// So many lines are heard in one step.
    portion: usize,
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
                let mut room = self.inner.room.lock();
                room.song.leave(link);
                room.send();
                drop(room);
                self.inner.ring();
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
        // (refused: the link is gone then, and `send` lets go of them)
        let _ = room.song.hear(link, &lines);
        room.send();
        self.inner.version.store(room.song.version(), Ordering::Release);
        drop(room);
        match since.elapsed() {
            took if took > STEP => self.portion = (self.portion / 2).max(1),
            took if took < STEP / 4 => self.portion = (self.portion * 2).min(1000),
            _ => {}
        }
        self.inner.ring();
        next
    }

    /// Has somebody written in the file, and does something new have to go there?
    fn look(&mut self) {
        let Some(sheet) = &mut self.sheet else { return };
        if let Some(text) = sheet.look() {
            let text = text.and_then(|text| self.can_be_read(&text).map(|()| text));
            let mut room = self.inner.room.lock();
            room.broken = match text {
                Ok(text) => room.song.outside(&text).err().map(|refused| refused.to_string()),
                Err(why) => Some(why),
            };
            room.send();
            self.inner.version.store(room.song.version(), Ordering::Release);
            drop(room);
            self.inner.ring();
        }
        let Some(sheet) = self.sheet.as_mut().filter(|sheet| !sheet.is_unclear()) else { return };
        let mut room = self.inner.room.lock();
        if room.broken.is_some() {
            return;
        }
        if let Some(text) = room.song.save() {
            self.owed = Some(text.to_string());
        }
        drop(room);
        // (what can't be written now is tried again at the next look)
        if self.owed.as_ref().is_some_and(|text| sheet.write(text) == Ok(true)) {
            self.owed = None;
        }
    }

    /// Whether the song reader takes this text. What it didn't take before, a
    /// recording that isn't on this machine for example, is not this writer's
    /// doing.
    fn can_be_read(&mut self, text: &str) -> Result<(), String> {
        let read = |hand: &Option<Hand>, text: &str| match hand {
            Some(hand) => hand.again(text),
            None => Hand::read(text, self.folder.as_deref()),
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
        let since = Instant::now();
        let mut looks = 0;
        let unclear = |sheet: &Sheet| sheet.is_unclear() && since.elapsed() < LAST;
        while self.sheet.as_ref().is_some_and(|sheet| looks < 3 || unclear(sheet)) {
            self.look();
            std::thread::sleep(LOOK_EVERY / 2);
            looks += 1;
        }
        let mut room = self.inner.room.lock();
        room.song.goodbye();
        room.send();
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
}

/// `line 12: that is no note` without the first part: lines move.
fn without_line(why: &str) -> &str {
    why.split_once(": ").filter(|(line, _)| line.starts_with("line ")).map_or(why, |(_, why)| why)
}

fn name_for(name: Option<&str>) -> String {
    match name {
        Some(name) => new_name(name),
        None => {
            // (the letters behind the dot are drawn anew each time)
            let drawn: usize = new_name("").bytes().map(usize::from).sum();
            new_name(ANIMALS[drawn % ANIMALS.len()])
        }
    }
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
