// A song's file that somebody else writes in too, with whatever they like.
//
// Whoever saves at the very moment something new is written here must not lose
// it. So the new file and the old one change places in one step, and then the
// old one is looked at for a while: if it doesn't say what was last read here,
// somebody was faster, and that is news like any other. Or somebody has only
// opened it, and writes there now.

use crate::watch::stamp;

pub(super) fn trace(path: &Path, what: &str, text: &str) {
    let ms = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_micros() / 100 % 100_000_000;
    let marks: Vec<&str> = text.lines().filter_map(|line| line.strip_prefix("# w00")).collect();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    eprintln!("~ {ms} {name} {} {what} [{}]", std::process::id(), marks.join(" "));
}
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Some disks say only every other second that a file has changed. Until then
/// its text is read again.
const TICK: Duration = Duration::from_millis(2100);
/// On some disks, network drives above all, a file is gone for an instant while
/// a new one is put in its place, or somebody else has it for themselves. Only
/// what lasts longer than this is an error.
pub(super) const BLINK: Duration = Duration::from_millis(250);

type Stamp = Option<(SystemTime, u64)>;

pub(super) struct Sheet {
    path: PathBuf,
    seen: Stamp,
    since: Instant,
    sure: bool,
    /// The last look found another file than the one before.
    moved: bool,
    /// What it said last, whoever wrote it.
    says: String,
    /// What stood in its place before, the oldest first.
    were: Vec<Before>,
    /// So many have been put there.
    puts: usize,
    /// Since when nothing can be written there.
    stuck: Option<Instant>,
}

/// A file that has given its place to a new one. Who had it open by then writes
/// here, and thinks it's the song's.
struct Before {
    path: PathBuf,
    /// What had been read there.
    said: String,
    since: Instant,
    seen: Stamp,
    /// It says something else.
    news: bool,
}

impl Before {
    fn text(&self) -> Option<String> {
        std::fs::read_to_string(&self.path).ok().filter(|text| *text != self.said)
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
        let (since, were) = (Instant::now(), Vec::new());
        Ok((Self { path, seen, since, sure: false, moved: false, says, were, puts: 0, stuck: None }, text))
    }

    /// A new one with this text. A file that is there already stays as it is.
    pub fn new(path: &Path, text: &str) -> Result<Self, String> {
        let fill = || -> io::Result<()> {
            let mut file = std::fs::File::options().write(true).create_new(true).open(path)?;
            io::Write::write_all(&mut file, text.as_bytes())
        };
        fill().map_err(|e| format!("{}: {e}", path.display()))?;
        Self::open(path).map(|(sheet, _)| sheet)
    }

    /// What it says is news, though it has been read.
    pub fn unread(&mut self) {
        self.says.clear();
        self.sure = false;
    }

    /// Take it away, if nobody has written there since.
    pub fn remove(&self) {
        if std::fs::read(&self.path).is_ok_and(|text| text == self.says.as_bytes()) {
            trace(&self.path, "file taken away", &self.says);
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// Has somebody written something that `look` hasn't said yet?
    pub fn is_unclear(&self) -> bool {
        self.moved || self.were.iter().any(|before| before.news)
    }

    /// What somebody has written, once two looks in a row find the same file. And
    /// whether that was before what the file says now.
    pub fn look(&mut self) -> Option<(Result<String, String>, bool)> {
        let mut heard = None;
        self.were.retain_mut(|before| {
            if heard.is_some() {
                return true;
            }
            let seen = stamp(&before.path.to_string_lossy());
            let is_still = std::mem::replace(&mut before.seen, seen) == seen;
            let text = before.text();
            before.news = text.is_some();
            // (one that is empty has only just been opened to be written)
            heard = text.filter(|text| is_still && !text.trim().is_empty());
            let stays = heard.is_none() && !(is_still && before.since.elapsed() > BLINK);
            if !stays {
                let _ = std::fs::remove_file(&before.path);
            }
            stays
        });
        if heard.is_some() || self.were.iter().any(|before| before.news) {
            trace(&self.path, if heard.is_some() { "look before" } else { "wait before" }, heard.as_deref().unwrap_or_default());
            return heard.map(|text| (Ok(text), true));
        }
        let seen = stamp(&self.path.to_string_lossy());
        self.moved = seen != self.seen;
        if self.moved {
            (self.seen, self.since, self.sure) = (seen, Instant::now(), false);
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
                return Some((Err("this is no text".to_string()), false));
            }
            Err(_) => return None,
        };
        // (one that is empty has only just been opened to be written)
        if text == self.says || text.trim().is_empty() && !self.sure {
            return None;
        }
        self.says.clone_from(&text);
        trace(&self.path, "look", &text);
        Some((Ok(text), false))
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

    fn put(&mut self, text: &str) -> io::Result<bool> {
        // (a link stays a link: what it points to is replaced)
        let path = std::fs::canonicalize(&self.path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let new = path.with_file_name(format!(".{name}.{}-{}.tmp", std::process::id(), self.puts));
        let fill = || -> io::Result<(Option<PathBuf>, bool)> {
            std::fs::write(&new, text)?;
            std::fs::set_permissions(&new, std::fs::metadata(&path)?.permissions())?;
            match swap(&new, &path) {
                // (this disk can't: a save in the same instant as ours can be lost)
                Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                    if std::fs::read(&path)? != self.says.as_bytes() {
                        return Ok((None, false));
                    }
                    std::fs::rename(&new, &path).map(|()| (None, true))
                }
                done => done.map(|(old, there)| (Some(old), there)),
            }
        };
        let done = fill();
        if let Ok((Some(old), _)) = &done {
            self.puts += 1;
            let (path, seen) = (old.clone(), stamp(&old.to_string_lossy()));
            let mut before = Before { path, said: self.says.clone(), since: Instant::now(), seen, news: false };
            before.news = before.text().is_some();
            trace(&self.path, "put", text);
            trace(&self.path, &format!("put away {:?}, news {}", std::fs::metadata(&before.path).map(|m| m.len()), before.news), &before.text().unwrap_or_default());
            self.were.push(before);
        }
        if matches!(done, Ok((_, true))) {
            self.says = text.to_string();
            (self.seen, self.since, self.sure) = (stamp(&self.path.to_string_lossy()), Instant::now(), false);
        } else {
            trace(&self.path, &format!("NOT put: {done:?}"), text);
            let _ = std::fs::remove_file(&new);
            self.sure = false;
        }
        done.map(|(_, there)| there)
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        for before in &self.were {
            let _ = std::fs::remove_file(&before.path);
        }
    }
}

/// Put a new file in the place of another, and say where that one is now. Mostly
/// they change places in one step. On Windows it takes two, and if somebody puts a
/// file of theirs there in between, that one stays (false). After an error nothing
/// has happened, and if it is `Unsupported` this disk never can.
#[cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
fn swap(new: &Path, path: &Path) -> io::Result<(PathBuf, bool)> {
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
    let (a, b) = (name(new)?, name(path)?);
    // SAFETY: both names end with a zero and live until the call is over.
    if unsafe { change(a.as_ptr(), b.as_ptr()) } {
        return Ok((new.to_path_buf(), true));
    }
    let why = io::Error::last_os_error();
    Err(if why.raw_os_error().is_some_and(|n| NEVER.contains(&n)) { io::ErrorKind::Unsupported.into() } else { why })
}

#[cfg(windows)]
fn swap(new: &Path, path: &Path) -> io::Result<(PathBuf, bool)> {
    /// Unlike `rename` this replaces nothing. (`ReplaceFileW` takes two steps as well,
    /// but the second one replaces what somebody has put there after the first.)
    fn go(from: &Path, to: &Path) -> io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        }
        let name = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
        // SAFETY: both names end with a zero and live until the call is over.
        if unsafe { MoveFileExW(name(from).as_ptr(), name(to).as_ptr(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    let old = new.with_extension("old");
    go(path, &old)?;
    let come = patiently(|| match go(new, path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        done => done.map(|()| true),
    });
    come.map(|there| (old.clone(), there)).or_else(|why| go(&old, path).and(Err(why)))
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
fn swap(_: &Path, _: &Path) -> io::Result<(PathBuf, bool)> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::{patiently, swap, Sheet};
    use crate::hand::Splice;
    use crate::live::house::House;
    use std::time::{Duration, Instant};

    /// An editor has opened the file, something new comes there, and only then
    /// it writes.
    #[test]
    fn who_has_the_file_open_when_something_new_comes_is_heard() {
        let dir = std::env::temp_dir().join(format!("patina-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [path, new] = ["x.song", "new"].map(|name| dir.join(name));
        [&path, &new].map(|file| std::fs::write(file, "bpm 120\n").unwrap());
        if swap(&new, &path).is_err() {
            eprintln!("NOT TESTED: on this disk two files can't change places");
            return std::fs::remove_dir_all(&dir).unwrap();
        }
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        let mut editor = std::fs::File::options().write(true).open(&path).unwrap();
        while !sheet.write("bpm 121\n").unwrap() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(sheet.look().is_none());
        std::io::Write::write_all(&mut editor, b"bpm 122\n").unwrap();
        drop(editor);
        let since = Instant::now();
        let heard = loop {
            assert!(since.elapsed() < Duration::from_secs(2), "nobody heard it");
            if let Some(heard) = sheet.look() {
                break heard;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(heard, (Ok("bpm 122\n".to_string()), true));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "bpm 121\n");
        drop(sheet);
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|file| file.unwrap().file_name()).collect();
        assert_eq!(left.len(), 2, "{left:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Somebody saves the whole file again and again, in both ways editors have,
    /// while just as many changes come from the window.
    #[test]
    fn a_save_at_the_very_moment_something_new_is_written_is_not_lost() {
        const MANY: usize = 300;
        let dir = std::env::temp_dir().join(format!("patina-moment-{}", std::process::id()));
        let [path, new] = ["x.song", "new"].map(|name| dir.join(name));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&new, "").unwrap();
        std::fs::write(&path, "").unwrap();
        if swap(&new, &path).is_err() {
            eprintln!("NOT TESTED: on this disk two files can't change places");
            return std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::write(&path, "bpm 120\ntrack bass\nC4:1 D4\n# the end\n").unwrap();
        let house = House::open(&path, None).unwrap();
        let wait = |what: &str, is_so: &dyn Fn() -> bool| {
            let since = Instant::now();
            while !is_so() {
                assert!(since.elapsed() < Duration::from_secs(10), "{what}: it never came");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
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
                    let text = patiently(|| std::fs::read_to_string(&path)).unwrap();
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
        wait("all of it in the file", &|| std::fs::read_to_string(&path).unwrap() == news.text);
        drop(house);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
