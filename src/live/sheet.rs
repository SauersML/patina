// A song's file that somebody else writes in too, with whatever they like.
//
// Whoever saves at the very moment something new is written here must not lose
// it. So the new file and the old one change places in one step, and then the
// old one is looked at: if it doesn't say what was last read here, somebody was
// faster, and that is news like any other.

use crate::watch::stamp;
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
    /// Since when somebody has saved here and doesn't know yet what came of it.
    saved: Option<Instant>,
    /// What it said last, whoever wrote it.
    says: String,
    /// What stood in its place when it was last written, if that was news, and
    /// since when.
    was: Option<(PathBuf, Stamp, Instant)>,
    /// Since when nothing can be written there.
    stuck: Option<Instant>,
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
        let (since, was) = (Instant::now(), None);
        Ok((Self { path, seen, since, sure: false, moved: false, saved: None, says, was, stuck: None }, text))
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

    /// Take it away, if nobody has written there since.
    pub fn remove(&self) {
        if std::fs::read(&self.path).is_ok_and(|text| text == self.says.as_bytes()) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// Has somebody written something that `look` hasn't said yet?
    pub fn is_unclear(&self) -> bool {
        self.moved || self.was.is_some()
    }

    /// Somebody has saved here, and a while later nothing new was found: it was gone
    /// before it could be read, or it says what is known.
    pub fn came_to_nothing(&self) -> bool {
        self.saved.is_some_and(|since| since.elapsed() > TICK)
    }

    /// Whoever has saved here is told now what came of it. False: nobody has.
    pub fn answered(&mut self) -> bool {
        self.saved.take().is_some()
    }

    /// Is there something that stood there before, and `look` hasn't said it yet?
    pub fn has_before(&self) -> bool {
        self.was.is_some()
    }

    /// What somebody has written, once two looks in a row find the same file. And
    /// whether that was before what the file says now.
    pub fn look(&mut self) -> Option<(Result<String, String>, bool)> {
        if let Some((path, seen, since)) = &mut self.was {
            let now = stamp(&path.to_string_lossy());
            if now != *seen {
                *seen = now;
                return None;
            }
            let text = std::fs::read_to_string(&*path).ok().filter(|text| !text.trim().is_empty());
            // (one that is empty has only just been opened to be written)
            if text.is_none() && since.elapsed() < BLINK {
                return None;
            }
            let _ = std::fs::remove_file(&*path);
            self.was = None;
            return text.map(|text| (Ok(text), true));
        }
        let seen = stamp(&self.path.to_string_lossy());
        self.moved = seen != self.seen;
        if self.moved {
            (self.seen, self.since, self.sure) = (seen, Instant::now(), false);
            if seen.is_some() {
                self.saved.get_or_insert(self.since);
            }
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

    /// What was found to have stood there before can't be read. So it has to stand
    /// there again, for its writer to mend, unless somebody has written since.
    pub fn put_back(&mut self, text: &str) {
        let is_ours = std::fs::read(&self.path).is_ok_and(|now| now == self.says.as_bytes());
        if is_ours && matches!(self.put(text), Ok(true)) {
            self.unread();
            self.saved.get_or_insert(self.since);
        }
    }

    fn put(&mut self, text: &str) -> io::Result<bool> {
        // (a link stays a link: what it points to is replaced)
        let path = std::fs::canonicalize(&self.path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let new = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
        let fill = || -> io::Result<bool> {
            std::fs::write(&new, text)?;
            std::fs::set_permissions(&new, std::fs::metadata(&path)?.permissions())?;
            if swap(&new, &path) {
                return Ok(true);
            }
            if std::fs::read(&path)? != self.says.as_bytes() {
                return Ok(false);
            }
            std::fs::rename(&new, &path).map(|()| true)
        };
        let done = fill();
        if matches!(done, Ok(true)) {
            // (nothing is there if this disk can't swap)
            let before = std::fs::read(&new);
            if before.is_ok_and(|before| before != self.says.as_bytes()) {
                self.was = Some((new, None, Instant::now()));
            } else {
                let _ = std::fs::remove_file(&new);
            }
            self.says = text.to_string();
            (self.seen, self.since, self.sure) = (stamp(&self.path.to_string_lossy()), Instant::now(), false);
        } else {
            let _ = std::fs::remove_file(&new);
            self.sure = false;
        }
        done
    }
}

/// Let two files change places in one step. False: this disk can't, and nothing
/// has happened. (There a save in the same instant as ours can be lost.)
#[cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
fn swap(a: &Path, b: &Path) -> bool {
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
    let name = |path: &Path| CString::new(path.as_os_str().as_bytes());
    let (Ok(a), Ok(b)) = (name(a), name(b)) else { return false };
    // SAFETY: both names end with a zero and live until the call is over.
    unsafe { change(a.as_ptr(), b.as_ptr()) }
}

#[cfg(windows)]
fn swap(a: &Path, b: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn ReplaceFileW(
            file: *const u16,
            by: *const u16,
            old: *const u16,
            flags: u32,
            no: *mut std::ffi::c_void,
            use_: *mut std::ffi::c_void,
        ) -> i32;
    }
    let name = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let old = a.with_extension("old");
    let none = std::ptr::null_mut();
    // SAFETY: the three names end with a zero and live until the call is over.
    let done = unsafe { ReplaceFileW(name(b).as_ptr(), name(a).as_ptr(), name(&old).as_ptr(), 0, none, none) != 0 };
    if done {
        return patiently(|| std::fs::rename(&old, a)).is_ok();
    }
    // (it can stop halfway, and then the file has only its other name)
    if !b.exists() {
        let _ = patiently(|| std::fs::rename(&old, b));
    }
    false
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
fn swap(_: &Path, _: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{patiently, swap, Sheet};
    use crate::hand::Splice;
    use crate::live::house::House;
    use std::time::{Duration, Instant};

    #[test]
    fn what_cannot_be_read_stands_there_again_unless_somebody_wrote_since() {
        let path = std::env::temp_dir().join(format!("patina-back-{}.song", std::process::id()));
        std::fs::write(&path, "one\n").unwrap();
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        assert_eq!(sheet.write("two\n"), Ok(true));
        sheet.put_back("one?\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one?\n");
        assert_eq!(sheet.look(), Some((Ok("one?\n".to_string()), false)), "and is news");
        std::fs::write(&path, "three\n").unwrap();
        sheet.put_back("one?\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "three\n");
        std::fs::remove_file(&path).unwrap();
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
        if !swap(&new, &path) {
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
