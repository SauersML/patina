// A song's file that somebody else writes in too, with whatever they like.
//
// Whoever saves at the very moment something new is written here must not lose
// it. So the new file and the old one change places in one step, and then the
// old one is looked at for a while: if it doesn't say what was last read here,
// somebody was faster, and that is news like any other. Or somebody has only
// opened it, and writes there now.
//
// Some disks, network drives above all, can't do that. There the old one goes first,
// and the new one comes only if nobody has put another there meanwhile. Whoever opens
// the song in that instant finds nothing. If this program is stopped just then, the
// next one that opens the song brings it back.
//
// The old one keeps a name for that long, and it says what had been read there. So
// if this program is gone by then, whoever has the file next reads it.

use super::lines::hash;
use crate::watch::stamp;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Some disks say only every other second that a file has changed. Until then
/// its text is read again.
const TICK: Duration = Duration::from_millis(2100);
/// On some disks, network drives above all, a file is gone for an instant while
/// a new one is put in its place, or somebody else has it for themselves. Only
/// what lasts longer than this is an error.
pub(super) const BLINK: Duration = Duration::from_millis(250);
/// So long a file that has given its place is looked at, if nothing happens there.
/// Whoever had it open has written by then.
const STAYS: Duration = Duration::from_secs(2);

type Stamp = Option<(SystemTime, u64)>;

pub(super) struct Sheet {
    path: PathBuf,
    seen: Stamp,
    since: Instant,
    sure: bool,
    /// The last look found another file than the one before.
    moved: bool,
    /// It is empty, and nobody has been told yet.
    blank: bool,
    /// What it said last, whoever wrote it.
    says: String,
    /// What stood in its place before, the oldest first.
    were: Vec<Before>,
    /// The number of the last of them.
    number: u64,
    /// The one that `look` has told of last.
    told: PathBuf,
    /// The file has given its place to none.
    gone: bool,
    /// Since when nothing can be written there.
    stuck: Option<Instant>,
}

/// A file that has given its place to a new one. Who had it open by then writes
/// here, and thinks it's the song's.
struct Before {
    path: PathBuf,
    /// The text that had been read there when it gave its place, and the last one
    /// that has been.
    stood: u64,
    read: u64,
    /// The text that was to come instead. If it says that, we may have ended before the
    /// two had changed places.
    new: u64,
    seen: Stamp,
    /// Since when nothing has happened there.
    since: Instant,
    /// It says something else, or may.
    news: bool,
}

/// The files beside this one that are called `.x.song.`, something, and `end`.
fn beside(path: &Path, end: &str) -> Vec<(String, PathBuf)> {
    let start = format!(".{}.", path.file_name().unwrap_or_default().to_string_lossy());
    let files = path.parent().and_then(|folder| std::fs::read_dir(folder).ok());
    let files = files.into_iter().flatten().flatten();
    let named = files.filter_map(|file| {
        let name = file.file_name();
        let what = name.to_str()?.strip_prefix(&start)?.strip_suffix(end)?.to_string();
        Some((what, file.path()))
    });
    named.collect()
}

/// Those that have given their place to this one and are still there, the oldest
/// first: the number, what had been read there, what came instead, and where it is. They
/// are called `.x.song.NUMBER-HASH-HASH.was`, and the number is the time in milliseconds.
pub(super) fn were(path: &Path) -> Vec<(u64, u64, u64, PathBuf)> {
    let read = |(what, path): (String, PathBuf)| {
        let (number, texts) = what.split_once('-')?;
        let (stood, new) = texts.split_once('-')?;
        let text = |hash| u64::from_str_radix(hash, 16).ok();
        Some((number.parse().ok()?, text(stood)?, text(new)?, path))
    };
    let mut all: Vec<_> = beside(path, ".was").into_iter().filter_map(read).collect();
    all.sort();
    all
}

/// Where the file would be: a link may point to one that is gone.
fn end_of(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    for _ in 0..8 {
        let Ok(to) = std::fs::read_link(&path) else { break };
        path.set_file_name(to);
    }
    path
}

/// There is no file, but one that has given its place to another: either whoever has it
/// is between the two steps in which it changes, or they were stopped there.
pub(super) fn can_come_back(path: &Path) -> bool {
    !were(&end_of(path)).is_empty()
}

/// Somebody was stopped there, and the file is ours now. What was to come stands there
/// again, or what stood there before if that isn't whole. (Whoever still has the file
/// does that themselves, and would take ours for what somebody has saved.)
pub(super) fn bring_back(path: &Path) {
    let path = end_of(path);
    let Some((_, _, new, was)) = were(&path).pop() else { return };
    let is_whole = |file: &PathBuf| std::fs::read(file).is_ok_and(|text| hash(&text) == new);
    let came = beside(&path, ".tmp").into_iter().map(|(_, file)| file).find(is_whole);
    let _ = place(&came.unwrap_or(was), &path);
}

/// A file that was left there gets a name that everybody sees: `x.before.song`.
pub(super) fn put_away(from: &Path, path: &Path) -> Result<PathBuf, String> {
    let mut n = 1;
    loop {
        let to = path.with_extension(if n == 1 { "before.song".to_string() } else { format!("before-{n}.song") });
        match place(from, &to) {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(format!("{}: {e}", from.display())),
        }
    }
}

/// Ask for a file, and again if that fails for an instant only (`BLINK`).
pub(super) fn patiently<T>(ask: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let since = Instant::now();
    loop {
        match ask() {
            Err(_) if since.elapsed() < BLINK => std::thread::sleep(Duration::from_millis(5)),
            done => return done,
        }
    }
}

impl Sheet {
    /// The file and its text.
    pub fn open(path: &Path) -> Result<(Self, String), String> {
        let seen = stamp(&path.to_string_lossy());
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (path, says) = (path.to_path_buf(), text.clone());
        let (since, were, told) = (Instant::now(), Vec::new(), PathBuf::new());
        let (sure, moved, blank, gone) = (false, false, false, false);
        Ok((Self { path, seen, since, sure, moved, blank, says, were, number: 0, told, gone, stuck: None }, text))
    }

    /// A new one with this text. A file that is there already stays as it is.
    pub fn new(path: &Path, text: &str) -> Result<Self, String> {
        let fill = || -> io::Result<()> {
            let mut file = std::fs::File::options().write(true).create_new(true).open(path)?;
            // (half a song would be taken for one that somebody has cut)
            io::Write::write_all(&mut file, text.as_bytes()).inspect_err(|_| drop(std::fs::remove_file(path)))
        };
        fill().map_err(|e| format!("{}: {e}", path.display()))?;
        Self::open(path).map(|(sheet, _)| sheet)
    }

    /// What it says is news, though it has been read.
    pub fn unread(&mut self) {
        self.says.clear();
        self.sure = false;
    }

    /// Whoever had the file before may not have come to all that was written there.
    /// `look` finds that first.
    pub fn inherit(&mut self) {
        let Ok(path) = std::fs::canonicalize(&self.path) else { return };
        for (number, stood, new, path) in were(&path) {
            self.number = self.number.max(number);
            let since = Instant::now();
            self.were.push(Before { path, stood, read: stood, new, seen: None, since, news: true });
        }
        // (a text that never got there, perhaps half of it; an editor's have other names)
        let ours = beside(&path, ".tmp").into_iter().filter(|(what, _)| what.parse::<u32>().is_ok());
        ours.for_each(|(_, path)| drop(std::fs::remove_file(path)));
    }

    /// Nobody needs the file any more, so it gives its place to none. Who has it open can
    /// still write for a moment, and `look` says so. False: it stays.
    pub fn go(&mut self) -> bool {
        let was = self.was(&self.path.clone(), "");
        self.gone = std::fs::rename(&self.path, &was).is_ok();
        if self.gone {
            // (if it has been quiet for long it goes at once, but an editor that has only
            // just opened it gets an instant)
            let instant = Instant::now().checked_sub(STAYS - BLINK).unwrap_or(self.since);
            self.gave_way(was, "", self.since.max(instant));
        }
        self.gone
    }

    /// Is there still something that stood there before? It goes once `look` has read it
    /// for the last time.
    pub fn has_old(&self) -> bool {
        !self.were.is_empty()
    }

    /// The file gave its place to none, but somebody still writes there. So it stands
    /// there again.
    pub fn come_back(&mut self) {
        if let Some(last) = self.were.pop().filter(|_| self.gone) {
            let _ = place(&last.path, &self.path);
        }
    }

    /// What `look` has just found where the file stood before can't go into the song. It
    /// gets a name that everybody sees.
    pub fn set_aside(&mut self) -> Result<PathBuf, String> {
        let at = self.were.iter().position(|before| before.path == self.told).ok_or("it's gone")?;
        let path = std::fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        let before = &mut self.were[at];
        // (if somebody has it for themselves it's found again)
        let to = put_away(&before.path, &path).inspect_err(|_| before.read = before.stood)?;
        self.were.remove(at);
        Ok(to)
    }

    /// Is what `look` has just found what the song was to say, and not what somebody wrote?
    /// Who had the file before us may have ended just before it got there.
    pub fn is_own(&self) -> bool {
        self.were.iter().any(|before| before.path == self.told && before.read == before.new)
    }

    pub fn is_gone(&self) -> bool {
        self.gone
    }

    /// Has somebody written something that `look` hasn't said yet?
    pub fn is_unclear(&self) -> bool {
        self.moved || self.were.iter().any(|before| before.news)
    }

    /// Is there something that stood there before, and `look` hasn't said it yet?
    pub fn has_before(&self) -> bool {
        self.were.iter().any(|before| before.news)
    }

    /// Has it been emptied, and may that only be the beginning of a save?
    pub fn is_blank(&self) -> bool {
        self.blank
    }

    /// What somebody has written, once two looks in a row find the same file. If the
    /// file has given its place since they opened it, also what had been read there.
    pub fn look(&mut self) -> Option<(Result<String, String>, Option<u64>)> {
        let mut i = 0;
        while let Some(before) = self.were.get_mut(i) {
            i += 1;
            let seen = stamp(&before.path.to_string_lossy());
            if seen != before.seen {
                (before.seen, before.since, before.news) = (seen, Instant::now(), true);
                continue;
            }
            let still = before.since.elapsed();
            if !before.news && still < STAYS {
                continue;
            }
            let says = std::fs::read(&before.path);
            let is_there = !says.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
            let read = says.as_ref().map_or(before.stood, |text| hash(text));
            if !is_there || says.is_ok() && read == before.read {
                before.news = false;
                if is_there && still < STAYS {
                    continue;
                }
                // (on Windows somebody may still have it for themselves)
                if is_there && std::fs::remove_file(&before.path).is_err() {
                    before.since = Instant::now();
                } else {
                    i -= 1;
                    self.were.remove(i);
                }
                continue;
            }
            // (one that is empty has only just been opened to be written, and one that is no
            // text may be half written)
            let (text, late) = match says.map(String::from_utf8) {
                Ok(Ok(text)) if !text.trim().is_empty() => (Ok(text), Duration::ZERO),
                Ok(Ok(_)) => (Err("this is empty".to_string()), STAYS),
                Ok(Err(_)) => (Err("this is no text".to_string()), BLINK),
                Err(e) => (Err(e.to_string()), STAYS),
            };
            if still < late {
                before.news = still < BLINK;
                continue;
            }
            (before.read, before.since, before.news) = (read, Instant::now(), false);
            self.told.clone_from(&before.path);
            return Some((text, Some(before.stood)));
        }
        if self.gone || self.were.iter().any(|before| before.news) {
            return None;
        }
        let seen = stamp(&self.path.to_string_lossy());
        self.moved = seen != self.seen;
        if self.moved {
            (self.seen, self.since, self.sure, self.blank) = (seen, Instant::now(), false, false);
            return None;
        }
        if self.sure {
            return None;
        }
        self.sure = self.since.elapsed() > TICK;
        // (an editor may be putting a new file in its place just now)
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::InvalidData && !self.says.is_empty() => {
                self.says.clear();
                return Some((Err("this is no text".to_string()), None));
            }
            Err(_) => return None,
        };
        // (one that is empty has only just been opened to be written)
        self.blank = text != self.says && text.trim().is_empty() && !self.sure;
        if text == self.says || self.blank {
            return None;
        }
        self.says.clone_from(&text);
        Some((Ok(text), None))
    }

    /// Put this text there. False: somebody else has just written, or the file
    /// isn't there for an instant, so look first.
    pub fn write(&mut self, text: &str) -> Result<bool, String> {
        match self.put(text) {
            Ok(done) => {
                self.stuck = None;
                Ok(done)
            }
            Err(_) if self.stuck.get_or_insert_with(Instant::now).elapsed() < BLINK => Ok(false),
            Err(e) => Err(format!("{}: {e}", self.path.display())),
        }
    }

    /// What was found to have stood there before can't be read. So it has to stand
    /// there again, for its writer to mend. False: somebody has written since.
    pub fn put_back(&mut self, text: &str) -> bool {
        let is_ours = std::fs::read(&self.path).is_ok_and(|now| now == self.says.as_bytes());
        let is_back = is_ours && matches!(self.put(text), Ok(true));
        if is_back {
            self.unread();
        }
        is_back
    }

    /// What the file is called once it has given its place to one with this text.
    fn was(&mut self, path: &Path, new: &str) -> PathBuf {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
        self.number = now.max(self.number + 1);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let [stood, new] = [&self.says, new].map(|text| hash(text.as_bytes()));
        path.with_file_name(format!(".{name}.{}-{stood:016x}-{new:016x}.was", self.number))
    }

    /// The file is here now, and one with the text `new` has its place.
    fn gave_way(&mut self, was: PathBuf, new: &str, since: Instant) {
        let [stood, new] = [&self.says, new].map(|text| hash(text.as_bytes()));
        // (first the time, then the text: what comes in between is seen later)
        let seen = stamp(&was.to_string_lossy());
        let news = !std::fs::read(&was).is_ok_and(|text| hash(&text) == stood);
        self.were.push(Before { path: was, stood, read: stood, new, seen, since, news });
    }

    fn put(&mut self, text: &str) -> io::Result<bool> {
        // (a link stays a link: what it points to is replaced)
        let path = std::fs::canonicalize(&self.path)?;
        let was = self.was(&path, text);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let new = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
        let fill = || -> io::Result<bool> {
            // (one that was left there may be the song's file under a second name)
            let _ = std::fs::remove_file(&new);
            std::fs::write(&new, text)?;
            std::fs::set_permissions(&new, std::fs::metadata(&path)?.permissions())?;
            match change_places(&new, &path, &was) {
                // (this disk can't: a save in the same instant as ours can be lost)
                Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                    if std::fs::read(&path)? != self.says.as_bytes() {
                        return Ok(false);
                    }
                    std::fs::rename(&new, &path).map(|()| true)
                }
                done => done.map(|()| true),
            }
        };
        let done = fill();
        // (it may have left its place, and then somebody was quicker than the new one)
        if was.exists() {
            self.gave_way(was, text, Instant::now());
        }
        if matches!(done, Ok(true)) {
            self.says = text.to_string();
            (self.seen, self.since, self.sure) = (stamp(&self.path.to_string_lossy()), Instant::now(), false);
        } else {
            let _ = std::fs::remove_file(&new);
            self.sure = false;
        }
        done
    }
}

/// Put the new file in this one's place, which is called `was` from then on, and
/// nobody finds the place empty. After an error nothing has happened, and if that is
/// `Unsupported` this disk never can.
#[cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
fn swap(new: &Path, path: &Path, was: &Path) -> io::Result<()> {
    use std::ffi::{c_char, CString};
    use std::os::unix::ffi::OsStrExt;
    /// `RENAME_SWAP` on a Mac, `RENAME_EXCHANGE` on Linux.
    const SWAP: u32 = 2;
    #[cfg(target_os = "macos")]
    unsafe fn change(a: *const c_char, b: *const c_char) -> bool {
        extern "C" {
            fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> i32;
        }
        renamex_np(a, b, SWAP) == 0
    }
    #[cfg(target_os = "linux")]
    unsafe fn change(a: *const c_char, b: *const c_char) -> bool {
        use std::ffi::{c_int, c_long};
        /// `renameat2`, and "from where this program is".
        const CALL: c_long = if cfg!(target_arch = "x86_64") { 316 } else { 276 };
        const HERE: c_int = -100;
        extern "C" {
            fn syscall(number: c_long, ...) -> c_long;
        }
        syscall(CALL, HERE, a, HERE, b, SWAP) == 0
    }
    /// "Not on this disk", and on Linux also "not with such a flag".
    const NEVER: [i32; 3] = if cfg!(target_os = "macos") { [45, 102, 78] } else { [22, 95, 38] };
    let name = |path: &Path| CString::new(path.as_os_str().as_bytes());
    let (a, b) = (name(was)?, name(path)?);
    // (the new one is whole, so it may be found under that name if we end here)
    std::fs::rename(new, was)?;
    // SAFETY: both names end with a zero and live until the call is over.
    if unsafe { change(a.as_ptr(), b.as_ptr()) } {
        return Ok(());
    }
    let why = io::Error::last_os_error();
    let _ = std::fs::rename(was, new);
    Err(if why.raw_os_error().is_some_and(|n| NEVER.contains(&n)) { io::ErrorKind::Unsupported.into() } else { why })
}

/// A file gets this name, unless there is one already.
#[cfg(windows)]
fn place(file: &Path, path: &Path) -> io::Result<()> {
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(file: *const u16, to: *const u16, flags: u32) -> i32;
    }
    // SAFETY: both names end with a zero and live until the call is over.
    let done = unsafe { MoveFileExW(name(file).as_ptr(), name(path).as_ptr(), 0) != 0 };
    if done { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(not(windows))]
fn place(file: &Path, path: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let which = |path: &Path| std::fs::metadata(path).ok().map(|file| (file.dev(), file.ino()));
    match std::fs::hard_link(file, path) {
        Ok(()) => std::fs::remove_file(file),
        // (a network drive may say no to what it has just done)
        Err(_) if which(file).is_some_and(|file| Some(file) == which(path)) => std::fs::remove_file(file),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        // (this disk has no such links)
        Err(_) if path.exists() => Err(io::ErrorKind::AlreadyExists.into()),
        Err(_) => std::fs::rename(file, path),
    }
}

#[cfg(windows)]
fn name(path: &Path) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect()
}

#[cfg(not(any(
    target_os = "macos",
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
fn swap(_: &Path, _: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Put the new file in this one's place, which is called `was` from then on: in one step
/// if this disk can, and else in two. After an error the old one is there, or what
/// somebody else has put there. If that is `Unsupported` nothing has happened, and this
/// disk can do neither.
fn change_places(new: &Path, path: &Path, was: &Path) -> io::Result<()> {
    #[cfg(test)]
    let swap = tests::swap_or_hold;
    match swap(new, path, was) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            give_way(new, path, was)?;
            #[cfg(test)]
            tests::hold(path);
            take_place(new, path, was)
        }
        done => done,
    }
}

/// The first of two steps: the old file goes, and nothing is there for an instant.
fn give_way(new: &Path, path: &Path, was: &Path) -> io::Result<()> {
    // (only a disk where a file can have a second name puts one where nothing is and
    // never replaces another. The new one is whole, so it may be found under this one)
    if !cfg!(windows) && std::fs::hard_link(new, was).is_err() && !was.exists() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    // (in one go: between a second name and the end of the first somebody's save would
    // go with it)
    let away: fn(&Path, &Path) -> io::Result<()> = if cfg!(windows) { place } else { |a, b| std::fs::rename(a, b) };
    match away(path, was) {
        // (a network drive may have done it all the same)
        Err(e) if path.exists() => {
            if std::fs::read(was).is_ok_and(|text| std::fs::read(new).is_ok_and(|new| new == text)) {
                let _ = std::fs::remove_file(was);
            }
            Err(e)
        }
        _ => Ok(()),
    }
}

/// The second: the new one comes, unless somebody has put another one there. That one
/// stays, and the old one is read where it is.
fn take_place(new: &Path, path: &Path, was: &Path) -> io::Result<()> {
    let since = Instant::now();
    loop {
        match place(new, path) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists && since.elapsed() < BLINK => {
                std::thread::sleep(Duration::from_millis(5));
            }
            done => return done.inspect_err(|_| drop(place(was, path))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{change_places, give_way, hash, patiently, place, put_away, take_place, Sheet, BLINK, STAYS};
    use crate::hand::Splice;
    use crate::live::house::House;
    use std::cell::RefCell;
    use std::fs::File;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    thread_local! {
        /// What somebody does between our two steps. With this there are two on every disk.
        static BETWEEN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    /// The song that changes in two steps on every disk, with a second in between.
    static HELD: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

    pub(super) fn swap_or_hold(new: &Path, path: &Path, was: &Path) -> std::io::Result<()> {
        let is_two = BETWEEN.with_borrow(|between| between.is_some());
        if is_two || HELD.lock().unwrap().as_deref() == Some(path) {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        super::swap(new, path, was)
    }

    pub(super) fn hold(path: &Path) {
        if let Some(between) = BETWEEN.take() {
            between();
        }
        if HELD.lock().unwrap().as_deref() == Some(path) {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// A folder with this song, unless two files can't change places on this disk.
    fn folder(name: &str, text: &str) -> Option<(PathBuf, PathBuf)> {
        let dir = std::env::temp_dir().join(format!("patina-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [path, new, was] = ["x.song", "new", "was"].map(|name| dir.join(name));
        [&path, &new].into_iter().for_each(|file| std::fs::write(file, text).unwrap());
        if change_places(&new, &path, &was).is_err() {
            eprintln!("NOT TESTED: on this disk two files can't change places");
            std::fs::remove_dir_all(&dir).unwrap();
            return None;
        }
        std::fs::remove_file(was).unwrap();
        Some((dir, path))
    }

    fn put(sheet: &mut Sheet, text: &str) {
        while !sheet.write(text).unwrap() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn heard(sheet: &mut Sheet) -> (Result<String, String>, Option<u64>) {
        let since = Instant::now();
        loop {
            assert!(since.elapsed() < Duration::from_secs(2), "nobody heard it");
            if let Some(heard) = sheet.look() {
                return heard;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Nobody writes there any more, and they say nothing new.
    fn until_the_old_ones_go(sheet: &mut Sheet) {
        let since = Instant::now();
        while sheet.has_old() {
            assert!(since.elapsed() < 3 * STAYS, "they never went");
            assert_eq!(sheet.look(), None);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let files = std::fs::read_dir(dir).unwrap();
        let mut all: Vec<_> = files.map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    #[test]
    fn what_cannot_be_read_stands_there_again_unless_somebody_wrote_since() {
        let path = std::env::temp_dir().join(format!("patina-back-{}.song", std::process::id()));
        std::fs::write(&path, "one\n").unwrap();
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        assert_eq!(sheet.write("two\n"), Ok(true));
        assert!(sheet.put_back("one?\n"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one?\n");
        assert_eq!(sheet.look(), Some((Ok("one?\n".to_string()), None)), "and is news");
        std::fs::write(&path, "three\n").unwrap();
        assert!(!sheet.put_back("one?\n"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "three\n");
        std::fs::remove_file(&path).unwrap();
        until_the_old_ones_go(&mut sheet);
    }

    /// An editor has opened the file, something new comes there, and only then
    /// it writes.
    #[test]
    fn who_has_the_file_open_when_something_new_comes_is_heard() {
        let Some((dir, path)) = folder("open", "bpm 120\n") else { return };
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        let mut editor = std::fs::File::options().write(true).open(&path).unwrap();
        put(&mut sheet, "bpm 121\n");
        assert!(sheet.look().is_none());
        std::io::Write::write_all(&mut editor, b"bpm 122\n").unwrap();
        drop(editor);
        assert_eq!(heard(&mut sheet), (Ok("bpm 122\n".to_string()), Some(hash(b"bpm 120\n"))));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "bpm 121\n");
        until_the_old_ones_go(&mut sheet);
        assert_eq!(names(&dir), ["x.song"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The program is gone before the editor writes. Whoever has the file next hears it,
    /// and once. If the song doesn't remember what had been read there, it gets a name.
    #[test]
    fn what_is_written_where_the_file_stood_is_read_by_the_next() {
        let Some((dir, path)) = folder("next", "bpm 120\n") else { return };
        let (mut gone, _) = Sheet::open(&path).unwrap();
        let mut editor = std::fs::File::options().write(true).open(&path).unwrap();
        put(&mut gone, "bpm 121\n");
        put(&mut gone, "bpm 123\n");
        drop(gone);
        std::io::Write::write_all(&mut editor, b"bpm 122\n").unwrap();
        drop(editor);
        std::fs::write(dir.join(".x.song.1.tmp"), "bp").unwrap();
        std::fs::write(dir.join(".x.song.save.tmp"), "an editor's").unwrap();

        let (mut next, text) = Sheet::open(&path).unwrap();
        next.inherit();
        assert_eq!(text, "bpm 123\n");
        assert_eq!(heard(&mut next), (Ok("bpm 122\n".to_string()), Some(hash(b"bpm 120\n"))));
        let since = Instant::now();
        while since.elapsed() < Duration::from_millis(100) {
            assert_eq!(next.look(), None);
            std::thread::sleep(Duration::from_millis(5));
        }
        let to = next.set_aside().unwrap();
        assert_eq!(std::fs::read_to_string(to).unwrap(), "bpm 122\n");
        // (the other old one said nothing new)
        until_the_old_ones_go(&mut next);
        assert_eq!(names(&dir), [".x.song.save.tmp", "x.before.song", "x.song"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// In two steps, on every disk. Whoever saves between them has saved: also an editor
    /// that finds nothing there, shows an empty new file and saves that.
    #[test]
    fn what_is_saved_between_the_two_steps_stays() {
        for theirs in [None, Some("bpm 122\n"), Some("")] {
            let Some((dir, path)) = folder("two-steps", "bpm 120\n") else { return };
            let [new, was] = ["new", "was"].map(|name| dir.join(name));
            let read = |file: &Path| std::fs::read_to_string(file).unwrap();
            std::fs::write(&new, "bpm 121\n").unwrap();
            if give_way(&new, &path, &was).is_err() {
                assert_eq!((read(&path).as_str(), was.exists()), ("bpm 120\n", false), "nothing has happened");
                eprintln!("NOT TESTED: on this disk a file has only one name");
            } else {
                assert!(!path.exists() && read(&was) == "bpm 120\n");
                theirs.into_iter().for_each(|text| std::fs::write(&path, text).unwrap());
                let done = take_place(&new, &path, &was).map_err(|e| e.kind());
                let there = theirs.map_or(Ok(()), |_| Err(std::io::ErrorKind::AlreadyExists));
                assert_eq!((done, read(&path).as_str()), (there, theirs.unwrap_or("bpm 121\n")));
                assert_eq!((read(&was).as_str(), new.exists()), ("bpm 120\n", theirs.is_some()));
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// Somebody opens the song while its file is gone, on a disk that is slow. Whoever has
    /// it is still there and puts the new one there, and what they hadn't written yet
    /// comes in once.
    #[test]
    fn who_opens_the_song_between_the_two_steps_leaves_the_file_alone() {
        let Some((dir, path)) = folder("held", "bpm 120\ntrack bass\nC4:1 D4\n") else { return };
        let path = std::fs::canonicalize(path).unwrap();
        let wait = |what: &str, is_so: &dyn Fn() -> bool| {
            let since = Instant::now();
            while !is_so() {
                assert!(since.elapsed() < Duration::from_secs(10), "{what}: it never came");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let first = House::open(&path, Some("ada")).unwrap();
        let add = |n: usize| {
            let splice = Splice { at: 0, old: String::new(), new: format!("# {n}\n") };
            first.edit(first.news(0).version, &[splice]).unwrap().unwrap();
        };
        *HELD.lock().unwrap() = Some(path.clone());
        add(1);
        wait("the instant without a file", &|| !path.exists());
        (add(2), add(3));
        let second = House::open(&path, None).unwrap();
        *HELD.lock().unwrap() = None;
        let is_there = |text: &str| std::fs::read_to_string(&path).is_ok_and(|file| file == text);
        let all = "# 3\n# 2\n# 1\nbpm 120\ntrack bass\nC4:1 D4\n";
        wait("all three in the file", &|| is_there(all));
        // (what came in twice would be there at the next look)
        std::thread::sleep(2 * BLINK);
        assert!(is_there(all), "{:?}", std::fs::read_to_string(&path));
        for house in [&first, &second] {
            assert_eq!((house.news(0).text.as_str(), house.news(0).aside.len()), (all, 0));
        }
        (drop(first), drop(second));
        assert_eq!(names(&dir), ["x.song"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nobody_elses_file_is_replaced() {
        let dir = std::env::temp_dir().join(format!("patina-place-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [path, ours, theirs] = ["x.song", "ours", "x.before.song"].map(|name| dir.join(name));
        let write = |file: &Path, text: &str| std::fs::write(file, text).unwrap();
        let read = |file: &Path| std::fs::read_to_string(file).unwrap();
        (write(&ours, "ours"), write(&theirs, "theirs"));
        assert_eq!(place(&ours, &theirs).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!((read(&ours).as_str(), read(&theirs).as_str()), ("ours", "theirs"));
        let to = put_away(&ours, &path).unwrap();
        assert_eq!((to.as_path(), read(&to).as_str()), (dir.join("x.before-2.song").as_path(), "ours"));
        assert_eq!(names(&dir), ["x.before-2.song", "x.before.song"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// How editors save, and in how many steps: into the file, a new one over it, the old
    /// one aside first (vim), or the two change places (programs on a Mac).
    const EDITORS: [(&str, usize); 4] = [("into it", 2), ("over it", 1), ("aside", 4), ("change places", 2)];

    struct Editor {
        how: &'static str,
        dir: PathBuf,
        file: Option<File>,
        done: usize,
    }

    impl Editor {
        fn go_on(&mut self, up_to: usize) {
            while self.done < up_to {
                self.step();
                self.done += 1;
            }
        }

        fn step(&mut self) {
            let [song, theirs, copy, old] = ["x.song", "theirs", "x.song~", "old"].map(|name| self.dir.join(name));
            match (self.how, self.done) {
                ("into it", 0) | ("aside", 1) => self.file = Some(patiently(|| File::create(&song)).unwrap()),
                ("into it", _) | ("aside", 2) => {
                    std::io::Write::write_all(&mut self.file.take().unwrap(), b"theirs\n").unwrap();
                }
                // (in between there may be nothing to put aside or to change places with)
                ("aside", 0) => drop(std::fs::rename(&song, &copy)),
                ("aside", _) => drop(std::fs::remove_file(&copy)),
                ("change places", 0) if super::swap(&theirs, &song, &old).is_ok() => {}
                ("over it" | "change places", 0) => patiently(|| std::fs::rename(&theirs, &song)).unwrap(),
                _ => drop(std::fs::remove_file(&old)),
            }
        }
    }

    /// The editor takes its `first` steps, then comes our change, and then the rest. If ours
    /// is in two steps, the editor gets as far as `then` between them.
    fn is_heard_once(n: usize, how: &'static str, steps: usize, first: usize, then: Option<usize>) {
        let Some((dir, path)) = folder(&format!("order-{n}"), "old\n") else { return };
        std::fs::write(dir.join("theirs"), "theirs\n").unwrap();
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        let editor = Rc::new(RefCell::new(Editor { how, dir: dir.clone(), file: None, done: 0 }));
        editor.borrow_mut().go_on(first);
        if let Some(then) = then {
            let editor = editor.clone();
            BETWEEN.set(Some(Box::new(move || editor.borrow_mut().go_on(then))));
        }
        // (if there is nothing or somebody was faster, ours has to wait for a look)
        let ours = sheet.write("ours\n");
        BETWEEN.take();
        editor.borrow_mut().go_on(steps);

        let order = format!("{how}: {first} steps, ours {ours:?}, {then:?}");
        let (mut said, since) = (Vec::new(), Instant::now());
        while said.is_empty() || sheet.has_old() {
            assert!(since.elapsed() < 5 * STAYS, "{order}: {said:?}");
            said.extend(sheet.look().map(|(text, _)| text));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(said, [Ok("theirs\n".to_string())], "{order}");
        let _ = std::fs::remove_file(dir.join("theirs"));
        assert_eq!(names(&dir), ["x.song"], "{order}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// One save and one change of ours, in every order that their steps can take, where two
    /// files can change places and where they can't. What was saved is heard, and once.
    #[test]
    fn a_save_and_a_change_in_every_order() {
        let mut orders = Vec::new();
        for (how, steps) in EDITORS {
            for first in 0..=steps {
                orders.push((how, steps, first, None));
                orders.extend((first..=steps).map(|then| (how, steps, first, Some(then))));
            }
        }
        assert_eq!(orders.len(), 43);
        std::thread::scope(|all| {
            for (n, (how, steps, first, then)) in orders.into_iter().enumerate() {
                all.spawn(move || is_heard_once(n, how, steps, first, then));
            }
        });
    }

    /// Somebody saves the whole file again and again, in both ways editors have,
    /// while just as many changes come from the window.
    #[test]
    fn a_save_at_the_very_moment_something_new_is_written_is_not_lost() {
        const MANY: usize = 300;
        let Some((dir, path)) = folder("moment", "") else { return };
        let new = dir.join("new");
        std::fs::write(&path, "bpm 120\ntrack bass\nC4:1 D4\n# the end\n").unwrap();
        let house = House::open(&path, None).unwrap();
        let wait = |what: &str, is_so: &dyn Fn() -> bool| {
            let since = Instant::now();
            while !is_so() {
                assert!(since.elapsed() < Duration::from_secs(10), "{what}: it never came");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        // (on Windows the file is somebody else's for an instant)
        let read = || patiently(|| std::fs::read_to_string(&path)).unwrap();
        std::thread::scope(|all| {
            all.spawn(|| {
                for n in 0..MANY {
                    let splice = Splice { at: 0, old: String::new(), new: format!("# hand {n}\n") };
                    house.edit(house.news(0).version, &[splice]).unwrap().unwrap();
                    std::thread::sleep(Duration::from_micros(n as u64 * 7919 % 17_000));
                }
            });
            all.spawn(|| {
                for n in 0..MANY {
                    let text = read();
                    assert!(text.ends_with("# the end\n"), "half a file: {text}");
                    let text = text.replace("# the end\n", &format!("# editor {n}\n# the end\n"));
                    if n % 2 == 0 {
                        patiently(|| std::fs::write(&path, &text)).unwrap();
                    } else {
                        std::fs::write(&new, text).unwrap();
                        patiently(|| std::fs::rename(&new, &path)).unwrap();
                    }
                    // (the next save has to know this one: an editor that is faster
                    // than a look has it in its own text, but here it reads anew)
                    wait("the editor's line", &|| house.news(0).text.contains(&format!("# editor {n}\n")));
                    std::thread::sleep(Duration::from_micros(n as u64 * 104_729 % 9_000));
                }
            });
        });
        let news = house.news(0);
        let count = |what: &str| news.text.lines().filter(|line| line.starts_with(what)).count();
        assert_eq!((count("# hand"), count("# editor")), (MANY, MANY), "{}", news.text);
        assert!(news.aside.is_empty());
        wait("all of it in the file", &|| read() == news.text);
        drop(house);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
