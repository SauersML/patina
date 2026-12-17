// How a House reaches a song's file. In the program this is the disk and the
// clock, and nothing else. A test can have files and a clock of its own here, and
// do something of its own before each step.

#[cfg(not(test))]
pub(super) use program::*;
#[cfg(test)]
pub(super) use script::*;

#[cfg(not(test))]
mod program {
    pub(crate) use crate::watch::stamp;
    pub use std::fs::{
        canonicalize, hard_link, metadata, read, read_dir, read_to_string, remove_file, rename, set_permissions, write,
    };
    use std::io;
    use std::path::Path;
    pub use std::thread::sleep;
    pub use std::time::Instant;

    pub fn exists(path: impl AsRef<Path>) -> bool {
        path.as_ref().exists()
    }

    pub fn create_new(path: &Path) -> io::Result<std::fs::File> {
        std::fs::File::options().write(true).create_new(true).open(path)
    }

    /// Only a test's own files change places here. (The system does it otherwise.)
    #[inline(always)]
    pub fn change_places(_: &Path, _: &Path, _: &Path) -> Option<io::Result<()>> {
        None
    }

    /// And only they get their name here.
    #[cfg(windows)]
    #[inline(always)]
    pub fn place(_: &Path, _: &Path) -> Option<io::Result<()>> {
        None
    }
}

/// On a thread without a script all of it is as in the program.
#[cfg(test)]
mod script {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, SystemTime};

    pub enum Step<'a> {
        /// This comes next.
        Before(&'a str),
        /// This was read.
        Read(&'a [u8]),
    }

    /// What is in a file, and the number of the last write there. Whoever has it
    /// open has this, wherever it is by then.
    pub type Inside = Rc<RefCell<(Vec<u8>, u64)>>;

    #[derive(Default)]
    pub struct Files {
        pub all: BTreeMap<PathBuf, Inside>,
        writes: u64,
    }

    impl Files {
        pub fn text(&self, path: &Path) -> Option<String> {
            self.all.get(path).map(|file| String::from_utf8(file.borrow().0.clone()).unwrap())
        }

        pub fn fill(&mut self, file: &Inside, text: &[u8]) {
            self.writes += 1;
            *file.borrow_mut() = (text.to_vec(), self.writes);
        }

        /// A new file, also if there is one already.
        pub fn put(&mut self, path: &Path, text: &[u8]) {
            let file = Inside::default();
            self.fill(&file, text);
            self.all.insert(path.to_path_buf(), file);
        }

        /// As it is there, or a new one with nothing in it.
        pub fn open(&mut self, path: &Path) -> Inside {
            if !self.all.contains_key(path) {
                self.put(path, b"");
            }
            self.all[path].clone()
        }

        /// The same files, and what happens to one of the two is nothing to the other.
        pub fn copy(&self) -> Files {
            let copied = |(path, file): (&PathBuf, &Inside)| (path.clone(), Rc::new(RefCell::new(file.borrow().clone())));
            Files { all: self.all.iter().map(copied).collect(), writes: self.writes }
        }
    }

    type Script = Box<dyn FnMut(Step)>;

    thread_local! {
        static SCRIPT: RefCell<Option<Script>> = const { RefCell::new(None) };
        static FILES: RefCell<Option<Files>> = const { RefCell::new(None) };
        static CLOCK: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
        static SWAPS: Cell<bool> = const { Cell::new(true) };
    }

    /// From now on this thread has only these files, its clock stands still while
    /// nobody sleeps, and the script hears of each step.
    pub fn follow(files: Files, swaps: bool, script: impl FnMut(Step) + 'static) {
        SCRIPT.set(Some(Box::new(script)));
        FILES.set(Some(files));
        CLOCK.set(Some(std::time::Instant::now()));
        SWAPS.set(swaps);
    }

    pub fn forget() {
        SCRIPT.set(None);
        FILES.set(None);
        CLOCK.set(None);
    }

    /// What has happened since took no time.
    pub fn back_to(then: Instant) {
        CLOCK.set(Some(then.0));
    }

    /// Do something with the files that is no step.
    pub fn files<T>(does: impl FnOnce(&mut Files) -> T) -> T {
        FILES.with_borrow_mut(|files| does(files.as_mut().expect("this thread has no files of its own")))
    }

    fn say(step: Step) {
        if let Some(mut script) = SCRIPT.take() {
            script(step);
            SCRIPT.set(Some(script));
        }
    }

    fn has_own() -> bool {
        CLOCK.get().is_some()
    }

    fn name(path: &Path) -> String {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match name.starts_with('.') {
            true if name.ends_with(".was") => "the old file".to_string(),
            true if name.ends_with(".tmp") => "its .tmp".to_string(),
            _ => name,
        }
    }

    fn before(what: &str, path: &Path) {
        say(Step::Before(&format!("{what} {}", name(path))));
    }

    fn missing() -> io::Error {
        io::ErrorKind::NotFound.into()
    }

    pub fn exists(path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        if has_own() { files(|files| files.all.contains_key(path)) } else { path.exists() }
    }

    pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
        let path = path.as_ref();
        if !has_own() {
            return std::fs::canonicalize(path);
        }
        if exists(path) { Ok(path.to_path_buf()) } else { Err(missing()) }
    }

    pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        let path = path.as_ref();
        if !has_own() {
            return std::fs::read(path);
        }
        before("reads", path);
        let text = files(|files| files.all.get(path).map(|file| file.borrow().0.clone())).ok_or_else(missing)?;
        say(Step::Read(&text));
        Ok(text)
    }

    pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
        if has_own() { read(path).map(|text| String::from_utf8(text).unwrap()) } else { std::fs::read_to_string(path) }
    }

    pub fn write(path: impl AsRef<Path>, text: impl AsRef<[u8]>) -> io::Result<()> {
        let path = path.as_ref();
        if !has_own() {
            return std::fs::write(path, text);
        }
        before("writes", path);
        files(|files| match files.all.get(path).cloned() {
            Some(file) => files.fill(&file, text.as_ref()),
            None => files.put(path, text.as_ref()),
        });
        Ok(())
    }

    /// Whoever makes a file writes in it later.
    pub enum New {
        Real(std::fs::File),
        Own(Inside),
    }

    impl io::Write for New {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let file = match self {
                New::Real(file) => return io::Write::write(file, bytes),
                New::Own(file) => file,
            };
            say(Step::Before("writes in the file it has made"));
            let all = [&file.borrow().0[..], bytes].concat();
            files(|files| files.fill(file, &all));
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    pub fn create_new(path: &Path) -> io::Result<New> {
        if !has_own() {
            return std::fs::File::options().write(true).create_new(true).open(path).map(New::Real);
        }
        before("makes", path);
        if exists(path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        files(|files| files.put(path, b""));
        Ok(New::Own(files(|files| files.all[path].clone())))
    }

    pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if !has_own() {
            return std::fs::remove_file(path);
        }
        before("deletes", path);
        files(|files| files.all.remove(path)).map(drop).ok_or_else(missing)
    }

    /// The same file under one more name.
    pub fn hard_link(file: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        let (file, to) = (file.as_ref(), to.as_ref());
        if !has_own() {
            return std::fs::hard_link(file, to);
        }
        before(&format!("gives {} one more name,", name(file)), to);
        if exists(to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        files(|files| {
            let file = files.all.get(file).cloned().ok_or_else(missing)?;
            files.all.insert(to.to_path_buf(), file);
            Ok(())
        })
    }

    /// The file gets this name, if there is none yet.
    #[cfg(windows)]
    pub fn place(file: &Path, path: &Path) -> Option<io::Result<()>> {
        has_own().then(|| hard_link(file, path).and_then(|()| remove_file(file)))
    }

    pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        let (from, to) = (from.as_ref(), to.as_ref());
        if !has_own() {
            return std::fs::rename(from, to);
        }
        before(&format!("renames {} to", name(from)), to);
        files(|files| {
            let file = files.all.remove(from).ok_or_else(missing)?;
            files.all.insert(to.to_path_buf(), file);
            Ok(())
        })
    }

    pub fn stamp(path: &str) -> Option<(SystemTime, u64)> {
        if !has_own() {
            return crate::watch::stamp(path);
        }
        before("looks at", path.as_ref());
        let about = files(|files| files.all.get(Path::new(path)).map(|file| (file.borrow().1, file.borrow().0.len())));
        about.map(|(write, long)| (SystemTime::UNIX_EPOCH + Duration::from_secs(write), long as u64))
    }

    /// `new` comes to `path`, and what stood there is called `was`.
    pub fn change_places(new: &Path, path: &Path, was: &Path) -> Option<io::Result<()>> {
        if !has_own() {
            return None;
        }
        if !SWAPS.get() {
            return Some(Err(io::ErrorKind::Unsupported.into()));
        }
        say(Step::Before("lets the two change places"));
        Some(files(|files| {
            let [Some(new), Some(old)] = [new, path].map(|path| files.all.remove(path)) else { return Err(missing()) };
            files.all.insert(path.to_path_buf(), new);
            files.all.insert(was.to_path_buf(), old);
            Ok(())
        }))
    }

    pub struct Entry(PathBuf);

    impl Entry {
        pub fn path(&self) -> PathBuf {
            self.0.clone()
        }

        pub fn file_name(&self) -> OsString {
            self.0.file_name().unwrap().to_owned()
        }
    }

    pub fn read_dir(folder: impl AsRef<Path>) -> io::Result<Vec<io::Result<Entry>>> {
        let folder = folder.as_ref();
        if !has_own() {
            return Ok(std::fs::read_dir(folder)?.map(|file| file.map(|file| Entry(file.path()))).collect());
        }
        before("lists", folder);
        let paths: Vec<PathBuf> = files(|files| files.all.keys().cloned().collect());
        Ok(paths.into_iter().filter(|path| path.parent() == Some(folder)).map(|path| Ok(Entry(path))).collect())
    }

    /// Nobody asks the test's own files who may write there.
    pub struct About(Option<std::fs::Metadata>);

    impl About {
        pub fn permissions(&self) -> Option<std::fs::Permissions> {
            self.0.as_ref().map(std::fs::Metadata::permissions)
        }
    }

    pub fn metadata(path: impl AsRef<Path>) -> io::Result<About> {
        match has_own() {
            true if exists(&path) => Ok(About(None)),
            true => Err(missing()),
            false => std::fs::metadata(path).map(|about| About(Some(about))),
        }
    }

    pub fn set_permissions(path: impl AsRef<Path>, may: Option<std::fs::Permissions>) -> io::Result<()> {
        may.map_or(Ok(()), |may| std::fs::set_permissions(path, may))
    }

    pub fn sleep(time: Duration) {
        match CLOCK.get() {
            Some(now) => {
                CLOCK.set(Some(now + time));
                say(Step::Before("waits"));
            }
            None => std::thread::sleep(time),
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub struct Instant(std::time::Instant);

    impl Instant {
        pub fn now() -> Self {
            Self(CLOCK.get().unwrap_or_else(std::time::Instant::now))
        }

        pub fn elapsed(&self) -> Duration {
            Self::now().0.saturating_duration_since(self.0)
        }

        pub fn checked_sub(self, time: Duration) -> Option<Self> {
            self.0.checked_sub(time).map(Self)
        }
    }
}
