// A new text takes the place of a file that others write in too. Nobody's save is written
// over, and there is a whole song in the folder at every moment.
//
// The new text is written beside the file, `.x.song.k3f9a7-12.tmp`, and is on the disk before
// anything else happens. Where the disk can, the two then change places in one step. Where it
// can't, on Windows and network drives above all, the old one goes first, to a name that
// everybody sees and that opens as it is: `x.was-k3f9a7-12.song`. Then the new one comes, unless
// somebody has put another one there meanwhile. And then the old one gets a name that nobody
// sees: `.x.song.k3f9a7-12.was`. If the program ends in between, whoever opens the song next
// gives it its name back.
//
// Each of these names exists once: it has the mark of the program that made it, which is new
// at every start, and a number. So nothing is ever moved over another file, however late a
// network drive does it. Whether an old text may go isn't known here, so that is asked.
//
// Whoever had just found the old file, or has it open, can still write in it after it has given its
// place. How long somebody looks there before it goes is up to whoever uses this.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// So long somebody else may be between the two steps, or a name is gone for an instant.
const BLINK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Is {
    /// A new text that may not be whole. Nobody but its maker needs it.
    Coming,
    /// It has given its place, and everybody sees it: it hasn't got its last name yet.
    Seen,
    /// It has given its place.
    Old,
}

/// A file that lies beside the song because a new text came, or was to come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Aside {
    pub mark: String,
    pub number: u64,
    pub is: Is,
    pub path: PathBuf,
}

/// The program that puts new texts there.
pub(crate) struct Places {
    mark: String,
    number: u64,
    /// On this disk two files can't change places.
    two: bool,
}

/// `k3f9a7`: nobody else has it, and no file of somebody's is called like that by chance.
fn new_mark() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut n = std::collections::hash_map::RandomState::new().build_hasher().finish();
    let mut one = |of: &[u8]| {
        let it = of[(n % of.len() as u64) as usize];
        n /= of.len() as u64;
        char::from(it)
    };
    (0..6).map(|i| one(if i % 2 == 0 { b"abcdefghjkmnpqrstuvwxyz" } else { b"0123456789" })).collect()
}

fn is_mark(mark: &str) -> bool {
    let is_it = |(i, c): (usize, char)| if i % 2 == 0 { c.is_ascii_lowercase() } else { c.is_ascii_digit() };
    mark.len() == 6 && mark.chars().enumerate().all(is_it)
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// `x.was-` and `.song`, or without an ending of its own `x.was-` and nothing.
fn seen(path: &Path) -> (String, String) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = path.extension().map(|end| format!(".{}", end.to_string_lossy()));
    (format!("{stem}.was-"), end.unwrap_or_default())
}

fn folder(path: &Path) -> &Path {
    path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// Where the file would be: a link may point to one that is gone.
pub(crate) fn end_of(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    for _ in 0..8 {
        let Ok(to) = fs::read_link(&path) else { break };
        path.set_file_name(to);
    }
    path
}

/// All that lie beside this file, whoever made them, the first of each program first.
pub(crate) fn beside(path: &Path) -> Vec<Aside> {
    let ((start, end), hidden) = (seen(path), format!(".{}.", name(path)));
    let read = |file: fs::DirEntry| {
        let name = file.file_name().into_string().ok()?;
        let what = |start: &str, end: &str| name.strip_prefix(start)?.strip_suffix(end);
        let old = || Some((Is::Old, what(&hidden, ".was")?));
        let coming = || Some((Is::Coming, what(&hidden, ".tmp")?));
        let (is, what) = what(&start, &end).map(|what| (Is::Seen, what)).or_else(old).or_else(coming)?;
        let (mark, number) = what.split_once('-').filter(|(mark, _)| is_mark(mark))?;
        Some(Aside { mark: mark.to_string(), number: number.parse().ok()?, is, path: file.path() })
    };
    let mut all: Vec<_> = fs::read_dir(folder(path)).into_iter().flatten().flatten().filter_map(read).collect();
    all.sort_by(|a, b| (&a.mark, a.number, a.is).cmp(&(&b.mark, b.number, b.is)));
    all
}

/// All that changes something on the disk goes through this, for a program may end after each
/// of these steps. In the tests one does.
pub(crate) fn did<T>(_path: &Path, done: io::Result<T>) -> io::Result<T> {
    #[cfg(test)]
    if done.is_ok() {
        trial::has_done(_path);
    }
    done
}

/// A file that wasn't there before, with this text on the disk or not at all. Gives back when it
/// was written, as the disk says.
pub(crate) fn begin(path: &Path, text: &[u8]) -> io::Result<SystemTime> {
    /// "This can't be flushed": EINVAL, and on a Mac ENOTSUP and EOPNOTSUPP, which are one on Linux.
    const CANNOT: [i32; 4] = [22, 45, 95, 102];
    let mut file = did(path, File::options().write(true).create_new(true).open(path))?;
    let done = did(path, file.write_all(text)).and_then(|()| match file.sync_all() {
        Err(e) if cfg!(unix) && e.raw_os_error().is_some_and(|n| CANNOT.contains(&n)) => Ok(()),
        done => did(path, done),
    });
    // (half a song would be taken for one that somebody has cut)
    done.and_then(|()| file.metadata()?.modified()).inspect_err(|_| drop(fs::remove_file(path)))
}

/// The names in this file's folder are on the disk too. (On Windows a program can't ask for that.)
pub(crate) fn flush_names(path: &Path) {
    if cfg!(unix) {
        let _ = File::open(folder(path)).and_then(|folder| folder.sync_all());
    }
}

/// The new one comes where nothing is. That may fail for an instant.
fn come(new: &Path, path: &Path) -> io::Result<()> {
    let since = Instant::now();
    loop {
        match place(new, path) {
            // (this disk can't say that a name is taken, so only a look can)
            Err(e) if e.kind() == ErrorKind::Unsupported && path.exists() => {
                return Err(ErrorKind::AlreadyExists.into())
            }
            Err(e) if e.kind() == ErrorKind::Unsupported => return did(path, fs::rename(new, path)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(e),
            Err(_) if since.elapsed() < BLINK => std::thread::sleep(Duration::from_millis(5)),
            done => return done,
        }
    }
}

/// To a name that nobody else has. In one go: between a second name and the end of the first
/// somebody's save would go with it.
fn goes(from: &Path, to: &Path) -> io::Result<()> {
    if cfg!(windows) {
        return place(from, to);
    }
    match did(from, fs::rename(from, to)) {
        // (a network drive may say no to what it has just done)
        Err(_) if to.exists() && !from.exists() => Ok(()),
        done => done,
    }
}

impl Places {
    pub fn new() -> Self {
        Self { mark: new_mark(), number: 0, two: cfg!(windows) }
    }

    /// Whoever finds a file with this mark knows that it's from here.
    pub fn mark(&self) -> &str {
        &self.mark
    }

    /// The number of the last text that was to come.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// This text takes the file's place, or comes where there is none. Gives back where the old
    /// file is now, if it has moved, and when the new one was written, if it has come.
    /// (`AlreadyExists`: somebody has put another one there meanwhile. That stays, and the old one
    /// lies aside all the same.)
    pub fn put(&mut self, path: &Path, text: &[u8]) -> (Option<PathBuf>, io::Result<SystemTime>) {
        self.number += 1;
        let new = self.hidden(path, "tmp");
        let there = fs::metadata(path);
        let written = begin(&new, text).and_then(|when| match &there {
            // (a new file could come there all the same: that's up to the folder)
            Ok(old) if old.permissions().readonly() => {
                Err(io::Error::new(ErrorKind::PermissionDenied, "it's read-only, so it stays as it is"))
            }
            Ok(old) => fs::set_permissions(&new, old.permissions()).map(|()| when),
            Err(_) => Ok(when),
        });
        let (old, done) = match &written {
            Ok(_) if there.is_ok() => self.change(&new, path),
            Ok(_) => (None, come(&new, path)),
            Err(_) => (None, Ok(())),
        };
        if done.is_ok() && written.is_ok() {
            flush_names(path);
        } else {
            let _ = fs::remove_file(&new);
        }
        (old, done.and(written))
    }

    /// The same for a file that lies aside: it takes this one's place again.
    pub fn put_back(&mut self, old: &Path, path: &Path) -> (Option<PathBuf>, io::Result<()>) {
        self.number += 1;
        if path.exists() {
            self.change(old, path)
        } else {
            (None, come(old, path))
        }
    }

    /// The file gives its place to none. This is where it is now.
    pub fn away(&mut self, path: &Path) -> io::Result<PathBuf> {
        self.number += 1;
        let old = self.hidden(path, "was");
        goes(path, &old).map(|()| old)
    }

    /// The time, by the clock of this disk.
    pub fn now(&self, path: &Path) -> io::Result<SystemTime> {
        let clock = path.with_file_name(format!(".{}.{}-0.tmp", name(path), self.mark));
        let now = File::create(&clock).and_then(|file| file.metadata()?.modified());
        let _ = fs::remove_file(&clock);
        now
    }

    fn hidden(&self, path: &Path, end: &str) -> PathBuf {
        path.with_file_name(format!(".{}.{}-{}.{end}", name(path), self.mark, self.number))
    }

    fn change(&mut self, new: &Path, path: &Path) -> (Option<PathBuf>, io::Result<()>) {
        let old = self.hidden(path, "was");
        if !self.two {
            // (the new one gets the last name of the old one first. If we end here it's known by
            // what it says, and what somebody has saved is never called like one that can go)
            if let Err(e) = goes(new, &old) {
                return (None, Err(e));
            }
            match rename(&old, path, SWAP) {
                Ok(()) => return (Some(old), Ok(())),
                Err(e) => {
                    let is_back = goes(&old, new);
                    self.two = e.kind() == ErrorKind::Unsupported;
                    if !self.two || is_back.is_err() {
                        return (None, Err(e));
                    }
                }
            }
        }
        let (start, end) = seen(path);
        let there = path.with_file_name(format!("{start}{}-{}{end}", self.mark, self.number));
        if let Err(e) = goes(path, &there) {
            return (None, Err(e));
        }
        let done = come(new, path);
        // (if nothing can come there the old one goes back, unless somebody is quicker)
        if done.as_ref().is_err_and(|e| e.kind() != ErrorKind::AlreadyExists) && come(&there, path).is_ok() {
            return (None, done);
        }
        // (if nothing has come it keeps the name that everybody sees, and by which it's found)
        let is_there = if path.exists() && goes(&there, &old).is_ok() { old } else { there };
        (Some(is_there), done)
    }
}

/// There is no file at this path, but one lies beside it that had given its place, and no new one
/// has come. Then it gets its name back, and this is what is said about it. If there are several,
/// `last` says which it was, or else it's the newest.
pub(crate) fn back(path: &Path, last: impl Fn(&[Aside]) -> Option<usize>) -> Option<String> {
    let (path, since) = (&end_of(path), Instant::now());
    let mut all = loop {
        if path.exists() {
            return None;
        }
        let mut all = beside(path);
        all.retain(|aside| aside.is == Is::Seen);
        // (somebody may be just between the two steps)
        if since.elapsed() >= BLINK || all.is_empty() {
            break all;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let when =
        |aside: &Aside| aside.path.metadata().and_then(|file| file.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let newest = || (0..all.len()).max_by_key(|n| when(&all[*n]));
    let it = last(&all).or_else(newest)?;
    let it = all.remove(it);
    come(&it.path, path).ok()?;
    let mut says = format!(
        "{} wasn't there: Patina was stopped while it wrote it. It's back, from {}",
        name(path),
        name(&it.path)
    );
    let others: Vec<String> = all.iter().map(|aside| name(&aside.path)).collect();
    match others.len() {
        0 => {}
        1 => says += &format!(". {} still lies there too", others[0]),
        _ => says += &format!(". {} still lie there too", others.join(", ")),
    }
    Some(says)
}

/// What this file says. If it has only given its place it gets its name back first, and that is said.
pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    match fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            back(path, |_| None).iter().for_each(|says| eprintln!("{says}"));
            fs::read(path)
        }
        done => done,
    }
}

/// Those go of which this says that they may. Gives back what stays.
pub(crate) fn clear(path: &Path, may_go: impl Fn(&Aside) -> bool) -> Vec<Aside> {
    let mut all = beside(path);
    // (on Windows somebody may still have it for themselves, and then it stays)
    all.retain(|aside| !may_go(aside) || !remove(&aside.path));
    all
}

pub(crate) fn remove(path: &Path) -> bool {
    did(path, fs::remove_file(path)).is_ok()
}

/// `RENAME_SWAP` on a Mac, `RENAME_EXCHANGE` on Linux: the two change places.
const SWAP: u32 = 2;
/// `RENAME_EXCL` on a Mac, `RENAME_NOREPLACE` on Linux: only if nothing has that name.
#[cfg(not(windows))]
const FREE: u32 = if cfg!(target_os = "macos") { 4 } else { 1 };

/// Rename in one step, with one of these. If the error is `Unsupported` this disk never can.
#[cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
fn rename(from: &Path, to: &Path, how: u32) -> io::Result<()> {
    use std::ffi::{c_char, CString};
    use std::os::unix::ffi::OsStrExt;
    #[cfg(target_os = "macos")]
    unsafe fn call(a: *const c_char, b: *const c_char, how: u32) -> bool {
        extern "C" {
            fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> i32;
        }
        renamex_np(a, b, how) == 0
    }
    #[cfg(target_os = "linux")]
    unsafe fn call(a: *const c_char, b: *const c_char, how: u32) -> bool {
        use std::ffi::{c_int, c_long};
        /// `renameat2`, and "from where this program is".
        const CALL: c_long = if cfg!(target_arch = "x86_64") { 316 } else { 276 };
        const HERE: c_int = -100;
        extern "C" {
            fn syscall(number: c_long, ...) -> c_long;
        }
        syscall(CALL, HERE, a, HERE, b, how) == 0
    }
    /// "Not on this disk", and on Linux also "not with such a flag".
    const NEVER: [i32; 3] = if cfg!(target_os = "macos") { [45, 102, 78] } else { [22, 95, 38] };
    let name = |path: &Path| CString::new(path.as_os_str().as_bytes());
    let (a, b) = (name(from)?, name(to)?);
    #[cfg(test)]
    trial::can(from, how)?;
    // SAFETY: both names end with a zero and live until the call is over.
    if unsafe { call(a.as_ptr(), b.as_ptr(), how) } {
        return did(to, Ok(()));
    }
    let why = io::Error::last_os_error();
    Err(if why.raw_os_error().is_some_and(|n| NEVER.contains(&n)) { ErrorKind::Unsupported.into() } else { why })
}

#[cfg(not(any(
    target_os = "macos",
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
fn rename(_: &Path, _: &Path, _: u32) -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

/// A file gets this name, unless there is one already.
#[cfg(windows)]
pub(crate) fn place(file: &Path, path: &Path) -> io::Result<()> {
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(file: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let name = |path: &Path| -> Vec<u16> {
        std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect()
    };
    // SAFETY: both names end with a zero and live until the call is over.
    let done = unsafe { MoveFileExW(name(file).as_ptr(), name(path).as_ptr(), 0) != 0 };
    did(path, if done { Ok(()) } else { Err(io::Error::last_os_error()) })
}

#[cfg(not(windows))]
pub(crate) fn place(file: &Path, path: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let which = |path: &Path| fs::metadata(path).ok().map(|file| (file.dev(), file.ino()));
    let ours = which(file);
    let done = match rename(file, path, FREE) {
        Ok(()) => return Ok(()),
        // (then as a second name, and the first one goes. To look whether the name is free
        // and then rename would replace what somebody has put there in between)
        Err(e) if e.kind() == ErrorKind::Unsupported => did(path, fs::hard_link(file, path)),
        done => done,
    };
    match done {
        // (a network drive may say no to what it has just done)
        Err(_) if ours.is_some() && ours == which(path) => {}
        Err(_) if path.exists() => return Err(ErrorKind::AlreadyExists.into()),
        // (Linux says "not permitted" where a file can have only one name)
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(ErrorKind::Unsupported.into()),
        done => done?,
    }
    match did(file, fs::remove_file(file)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// What happens to a disk while something is written there: a program ends after a step, or
/// somebody saves just then.
#[cfg(test)]
pub(crate) mod trial {
    use super::{name, seen};
    #[cfg(not(windows))]
    use super::{FREE, SWAP};
    use crate::live::hash;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    type Then = Box<dyn FnMut(usize) + Send>;

    struct Disk {
        file: PathBuf,
        cannot: &'static [u32],
        done: usize,
        then: Option<Then>,
    }

    impl Disk {
        /// What lies beside this file and is about it has its name in the other's, and its journal
        /// has a hash for a name (journal.rs).
        fn is_about(&self, path: &Path) -> bool {
            let is = name(path);
            let is_beside = is.contains(&name(&self.file)) || is.starts_with(&seen(&self.file).0);
            let journal = || format!("{:016x}.", hash(self.file.as_os_str().as_encoded_bytes()));
            path.parent() == self.file.parent() && is_beside || is.starts_with(&journal())
        }
    }

    static DISKS: Mutex<Vec<Disk>> = Mutex::new(Vec::new());
    static ENDED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    /// The ways in which a new file can come in the place of an old one, by what the disk can't do.
    #[cfg(not(windows))]
    pub const WAYS: [&[u32]; 3] = [&[], &[SWAP], &[SWAP, FREE]];
    #[cfg(windows)]
    pub const WAYS: [&[u32]; 1] = [&[]];

    /// From now on this comes after every step on the disk that is about this file, with its number.
    pub fn after_every_step(file: &Path, cannot: &'static [u32], then: impl FnMut(usize) + Send + 'static) {
        let mut all = DISKS.lock().unwrap();
        all.retain(|disk| disk.file != file);
        all.push(Disk { file: file.to_path_buf(), cannot, done: 0, then: Some(Box::new(then)) });
    }

    /// Whoever has this file is stopped after so many steps from now on.
    pub fn ends(file: &Path, cannot: &'static [u32], last: usize) {
        ENDED.lock().unwrap().retain(|ended| ended != file);
        let it = file.to_path_buf();
        after_every_step(file, cannot, move |done| {
            if done == last {
                ENDED.lock().unwrap().push(it.clone());
                panic!("stopped, as it should be, after {done} steps");
            }
        });
    }

    /// So many steps there have been since the counting began.
    pub fn steps(file: &Path) -> usize {
        DISKS.lock().unwrap().iter().find(|disk| disk.file == file).map_or(0, |disk| disk.done)
    }

    pub fn has_ended(file: &Path) -> bool {
        ENDED.lock().unwrap().iter().any(|ended| ended == file)
    }

    /// Delete this folder, and forget these files. (On some disks a file that has just gone is still
    /// there for an instant.)
    pub fn clear(folder: &Path) {
        DISKS.lock().unwrap().retain(|disk| disk.file.parent() != Some(folder));
        ENDED.lock().unwrap().retain(|file| file.parent() != Some(folder));
        let since = Instant::now();
        while let Err(why) = std::fs::remove_dir_all(folder) {
            assert!(since.elapsed() < Duration::from_secs(5), "{why}: {}", folder.display());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn has_done(path: &Path) {
        let find = |all: &mut Vec<Disk>| all.iter().position(|disk| disk.is_about(path));
        let mut all = DISKS.lock().unwrap();
        let Some(at) = find(&mut all) else { return };
        all[at].done += 1;
        let (done, then) = (all[at].done, all[at].then.take());
        drop(all);
        // (if it ends the program it's gone, and whoever comes next isn't ended)
        let Some(mut then) = then else { return };
        then(done);
        let mut all = DISKS.lock().unwrap();
        if let Some(disk) = find(&mut all).map(|at| &mut all[at]).filter(|disk| disk.then.is_none()) {
            disk.then = Some(then);
        }
    }

    pub fn can(path: &Path, how: u32) -> std::io::Result<()> {
        let all = DISKS.lock().unwrap();
        let cannot = all.iter().any(|disk| disk.is_about(path) && disk.cannot.contains(&how));
        if cannot {
            Err(std::io::ErrorKind::Unsupported.into())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::trial::{after_every_step, WAYS};
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::sync::Arc;

    fn empty(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("patina-aside-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut all: Vec<_> = fs::read_dir(folder).unwrap().map(|file| name(&file.unwrap().path())).collect();
        all.sort();
        all
    }

    fn says(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    /// An editor puts a new file there, or writes in the one that is there, after any step.
    #[test]
    fn who_saves_between_two_steps_finds_it_again() {
        for (way, cannot) in WAYS.into_iter().enumerate() {
            for puts in [true, false] {
                for last in 1.. {
                    let steps = Arc::new(AtomicUsize::new(0));
                    let count = steps.clone();
                    let folder = empty(&format!("saves-{way}-{puts}-{last}"));
                    let song = folder.join("x.song");
                    fs::write(&song, "old\n").unwrap();
                    let (theirs, there) = (folder.join("theirs"), song.clone());
                    after_every_step(&song, cannot, move |done| {
                        if done == last && puts {
                            fs::write(&theirs, "theirs\n").unwrap();
                            fs::rename(&theirs, &there).unwrap();
                        } else if done == last {
                            fs::write(&there, "theirs\n").unwrap();
                        }
                        count.store(done, Relaxed);
                    });
                    let mut places = Places::new();
                    let (old, done) = places.put(&song, b"new\n");
                    let all = names(&folder);
                    let at = format!("way {way}, puts {puts}, after {last}: {all:?}, {done:?}");
                    let texts: Vec<String> = all.iter().map(|name| says(&folder.join(name))).collect();
                    let is_over = steps.load(Relaxed) < last;
                    assert!(is_over || texts.iter().any(|text| text == "theirs\n"), "{at}");
                    assert!(song.exists(), "{at}");
                    assert!(done.is_ok() || says(&song) == "theirs\n", "{at}");
                    assert!(old.is_some() || done.is_err(), "{at}");
                    // (who writes in a file writes over what it said)
                    assert!(!puts || texts.iter().any(|text| text == "old\n") || says(&song) == "new\n", "{at}");
                    fs::remove_dir_all(&folder).unwrap();
                    if is_over {
                        assert!(last > 4, "{at}");
                        break;
                    }
                }
            }
        }
    }

    /// Whoever opens the song next finds it, and in the end nothing else lies there.
    #[test]
    fn who_is_stopped_after_any_step_leaves_a_whole_song() {
        for (way, cannot) in WAYS.into_iter().enumerate() {
            let (mut missing, mut two) = (0, false);
            for last in 1.. {
                let folder = empty(&format!("stops-{way}-{last}"));
                let song = folder.join("x.song");
                fs::write(&song, "old\n").unwrap();
                after_every_step(&song, cannot, move |done| assert!(done != last, "stopped, as it should be"));
                let stopped = catch_unwind(AssertUnwindSafe(|| Places::new().put(&song, b"new\n"))).is_err();
                // (whoever comes next isn't stopped)
                after_every_step(&song, cannot, |_| {});
                let at = format!("way {way}, after {last}: {:?}", names(&folder));
                missing += usize::from(!song.exists());
                let back = back(&song, |_| None);
                assert_eq!(back.is_some(), at.contains("x.was-") && !at.contains("\"x.song\""), "{at}: {back:?}");
                assert!(["old\n", "new\n"].contains(&says(&song).as_str()), "{at}");
                let mut next = Places::new();
                let (_, done) = next.put(&song, b"newer\n");
                two |= next.two;
                assert!(done.is_ok() && says(&song) == "newer\n", "{at}: {done:?}");
                assert!(clear(&song, |_| true).is_empty(), "{at}");
                assert_eq!(names(&folder), ["x.song"], "{at}");
                fs::remove_dir_all(&folder).unwrap();
                if !stopped {
                    assert!(last > 4, "{at}");
                    break;
                }
            }
            // (in one step nobody ever finds it missing. Not every disk can do that)
            assert!(two || !cannot.contains(&SWAP), "way {way}");
            assert_eq!(missing > 0, two, "way {way}: {missing}");
        }
    }

    /// Whoever only wants to play the song finds it too.
    #[test]
    fn who_reads_a_song_that_has_only_given_its_place_finds_it() {
        let folder = empty("reads");
        let song = folder.join("x.song");
        assert_eq!(read(&song).unwrap_err().kind(), ErrorKind::NotFound);
        fs::write(folder.join("x.was-k3f9a7-2.song"), "old\n").unwrap();
        assert_eq!(read(&song).unwrap(), b"old\n");
        assert_eq!(names(&folder), ["x.song"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    /// The old one that comes back is the one that was last there, or the newest, and the others
    /// are named. Somebody's own file with a name like that is never touched.
    #[test]
    fn of_several_that_lie_there_the_last_one_comes_back() {
        let folder = empty("several");
        let song = folder.join("x.song");
        let [one, two, own] =
            ["x.was-k3f9a7-2.song", "x.was-b2c4d5-31.song", "x.was-final-2.song"].map(|name| folder.join(name));
        for (path, text) in [(&two, "two\n"), (&one, "one\n"), (&own, "own\n")] {
            fs::write(path, text).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        let said = back(&song, |all| all.iter().position(|aside| aside.number == 31)).unwrap();
        assert!(said.contains("from x.was-b2c4d5-31.song. x.was-k3f9a7-2.song still lies there too"), "{said}");
        assert_eq!(says(&song), "two\n");
        fs::remove_file(&song).unwrap();
        fs::write(&two, "two\n").unwrap();
        fs::File::options().write(true).open(&two).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
        assert!(back(&song, |_| None).unwrap().contains("from x.was-k3f9a7-2.song"));
        assert_eq!(says(&song), "one\n");
        assert_eq!(back(&song, |_| None), None);
        assert_eq!(clear(&song, |_| false).len(), 1);
        assert_eq!(says(&own), "own\n");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_mark_is_known_and_an_ordinary_name_is_none() {
        let all: Vec<String> = (0..200).map(|_| new_mark()).collect();
        assert!(all.iter().all(|mark| is_mark(mark)), "{all:?}");
        assert!(all.iter().any(|mark| *mark != all[0]));
        assert!(!["final", "old", "k3f9a", "K3f9a7", "take12", "2026-12"].iter().any(|name| is_mark(name)));
    }
}
