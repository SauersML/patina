// src/tune/desk/places.rs
//
// What a disk can do with two files in one step, so that nobody's save is written over:
// they change places, or one gets a name only if nobody has it. The standard library's
// `rename` replaces whatever is there.

use std::io;
use std::path::Path;

/// `RENAME_SWAP` on a Mac, `RENAME_EXCHANGE` on Linux: the two change places.
pub(crate) const SWAP: u32 = 2;
/// `RENAME_EXCL` on a Mac, `RENAME_NOREPLACE` on Linux: only if nothing has that name.
#[cfg(not(windows))]
pub(crate) const FREE: u32 = if cfg!(target_os = "macos") { 4 } else { 1 };

/// A step on the disk is done. (A test kills the program here.)
#[cfg(not(test))]
pub(crate) fn did(_: &str) {}
#[cfg(test)]
pub(crate) use super::tests::did;

/// Rename in one step, with one of these. If the error is `Unsupported` this disk never can.
#[cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
pub(crate) fn rename(from: &Path, to: &Path, how: u32) -> io::Result<()> {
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
    // SAFETY: both names end with a zero and live until the call is over.
    if unsafe { call(a.as_ptr(), b.as_ptr(), how) } {
        return Ok(());
    }
    let why = io::Error::last_os_error();
    Err(if why.raw_os_error().is_some_and(|n| NEVER.contains(&n)) { io::ErrorKind::Unsupported.into() } else { why })
}

#[cfg(not(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))))]
pub(crate) fn rename(_: &Path, _: &Path, _: u32) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Until this is dropped nobody else can open the file to write in it, and most can't put
/// another one in its place: they are told that it is in use. We can, and all can read it.
/// The error is the same if somebody has it open to write right now.
#[cfg(windows)]
pub(crate) fn hold(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    /// `FILE_SHARE_READ` and `FILE_SHARE_DELETE`.
    const READ_AND_REPLACE: u32 = 1 | 4;
    std::fs::File::options().read(true).share_mode(READ_AND_REPLACE).open(path)
}

/// These two change places. Where a disk can't do that in one step, the one at `path` is
/// called `old` too first, and then the new one takes its first name, which is never free.
/// What somebody writes in the file that stands there comes along, and only a new file that
/// they put there between these two calls is lost. After `Unsupported` nothing has happened:
/// a file has only one name on this disk, or this is Windows, where `hold` loses less.
pub(crate) fn exchange(new: &Path, path: &Path, old: &Path) -> io::Result<()> {
    #[cfg(not(test))]
    use std::fs::hard_link;
    #[cfg(test)]
    use super::tests::{link_or_not as hard_link, swap_or_not as rename};
    match rename(new, path, SWAP) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
        done => return done.inspect(|_| did("the two have changed places")),
    }
    if cfg!(windows) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    hard_link(path, old).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::AlreadyExists => e,
        _ => io::ErrorKind::Unsupported.into(),
    })?;
    did("the song has a second name");
    std::fs::rename(new, path).inspect_err(|_| drop(std::fs::remove_file(old)))?;
    did("the new file has the song's name");
    let left = |e: io::Error| io::Error::new(e.kind(), format!("{e}. What stood there before is in {}", old.display()));
    std::fs::rename(old, new).map_err(left).inspect(|_| did("what stood there has the new file's name"))
}

/// A file gets this name, unless there is one already.
#[cfg(windows)]
pub(crate) fn place(file: &Path, path: &Path) -> io::Result<()> {
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(file: *const u16, to: *const u16, flags: u32) -> i32;
    }
    // SAFETY: both names end with a zero and live until the call is over.
    let done = unsafe { MoveFileExW(name(file).as_ptr(), name(path).as_ptr(), 0) != 0 };
    if done { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(not(windows))]
pub(crate) fn place(file: &Path, path: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let which = |path: &Path| std::fs::metadata(path).ok().map(|file| (file.dev(), file.ino()));
    let ours = which(file);
    let done = match rename(file, path, FREE) {
        Ok(()) => return Ok(()),
        // (then as a second name, and the first one goes. To look whether the name is free
        // and then rename would replace what somebody has put there in between)
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            std::fs::hard_link(file, path).inspect(|_| did("somebody's save has a second name"))
        }
        done => done,
    };
    match done {
        // (a network drive may say no to what it has just done)
        Err(_) if ours.is_some() && ours == which(path) => {}
        Err(_) if path.exists() => return Err(io::ErrorKind::AlreadyExists.into()),
        // (Linux says "not permitted" where a file can have only one name)
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Err(io::ErrorKind::Unsupported.into()),
        done => done?,
    }
    match std::fs::remove_file(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

#[cfg(windows)]
fn name(path: &Path) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect()
}
