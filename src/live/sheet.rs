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
    /// What stood in its place when it was last written, if that was news.
    was: Option<(PathBuf, Stamp)>,
}

impl Sheet {
    /// The file and its text.
    pub fn open(path: &Path) -> Result<(Self, String), String> {
        let seen = stamp(&path.to_string_lossy());
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (path, says) = (path.to_path_buf(), text.clone());
        let sheet = Self { path, seen, since: Instant::now(), sure: false, moved: false, says, was: None };
        Ok((sheet, text))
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
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// Has somebody written something that `look` hasn't said yet?
    pub fn is_unclear(&self) -> bool {
        self.moved || self.was.is_some()
    }

    /// What somebody has written, once two looks in a row find the same file.
    pub fn look(&mut self) -> Option<Result<String, String>> {
        if let Some((path, seen)) = &mut self.was {
            let now = stamp(&path.to_string_lossy());
            if now != *seen {
                *seen = now;
                return None;
            }
            let text = std::fs::read_to_string(&*path);
            let _ = std::fs::remove_file(&*path);
            self.was = None;
            return text.ok().filter(|text| !text.trim().is_empty()).map(Ok);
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
                return Some(Err("this is no text".to_string()));
            }
            Err(_) => return None,
        };
        // (one that is empty has only just been opened to be written)
        if text == self.says || text.trim().is_empty() && !self.sure {
            return None;
        }
        self.says.clone_from(&text);
        Some(Ok(text))
    }

    /// Put this text there. False: somebody else has just written, so look
    /// first.
    pub fn write(&mut self, text: &str) -> Result<bool, String> {
        self.put(text).map_err(|e| format!("{}: {e}", self.path.display()))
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
                self.was = Some((new, None));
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

/// Let two files change places in one step. False: not here, and nothing has
/// happened.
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
    done && std::fs::rename(&old, a).is_ok()
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
fn swap(_: &Path, _: &Path) -> bool {
    false
}
