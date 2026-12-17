// How a House reaches a song's file. In the program this is the disk and the
// clock, and nothing else. A test can stop before each step, do something of its
// own there, and has a clock of its own.

#[cfg(not(test))]
pub(super) use program::*;
#[cfg(test)]
pub(super) use script::*;

#[cfg(not(test))]
mod program {
    pub(crate) use crate::watch::stamp;
    pub use std::fs::{
        canonicalize, metadata, read, read_dir, read_to_string, remove_file, rename, set_permissions, write, File,
    };
    pub use std::thread::sleep;
    pub use std::time::Instant;

    /// Can two files change places here? Only a test says no.
    #[inline(always)]
    pub fn can_swap() -> std::io::Result<()> {
        Ok(())
    }

    /// They are about to.
    #[inline(always)]
    pub fn swaps() {}
}

/// On a thread without a script all of it is as in the program.
#[cfg(test)]
mod script {
    use std::cell::{Cell, RefCell};
    use std::io;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    pub use std::fs::{canonicalize, metadata, read_dir, set_permissions, File};

    pub enum Step<'a> {
        /// This comes next.
        Before(&'a str),
        /// This was read.
        Read(&'a [u8]),
    }

    type Script = Box<dyn FnMut(Step)>;

    thread_local! {
        static SCRIPT: RefCell<Option<Script>> = const { RefCell::new(None) };
        static CLOCK: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
        static SWAPS: Cell<bool> = const { Cell::new(true) };
    }

    /// From now on this hears of each step of this thread, and the thread's clock
    /// stands still while nobody sleeps.
    pub fn follow(swaps: bool, script: impl FnMut(Step) + 'static) {
        SCRIPT.set(Some(Box::new(script)));
        CLOCK.set(Some(std::time::Instant::now()));
        SWAPS.set(swaps);
    }

    pub fn forget() {
        SCRIPT.set(None);
        CLOCK.set(None);
        SWAPS.set(true);
    }

    /// What has happened since took no time.
    pub fn back_to(then: Instant) {
        CLOCK.set(Some(then.0));
    }

    fn say(step: Step) {
        if let Some(mut script) = SCRIPT.take() {
            script(step);
            SCRIPT.set(Some(script));
        }
    }

    fn name(path: &Path) -> String {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let hidden = |end: &str| name.starts_with('.') && name.ends_with(end);
        match () {
            () if hidden(".was") => "the old file".to_string(),
            () if hidden(".tmp") => "its .tmp".to_string(),
            () => name,
        }
    }

    fn before(what: &str, path: &Path) {
        if CLOCK.get().is_some() {
            say(Step::Before(&format!("{what} {}", name(path))));
        }
    }

    pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        before("reads", path.as_ref());
        std::fs::read(path).inspect(|text| say(Step::Read(text)))
    }

    pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
        before("reads", path.as_ref());
        std::fs::read_to_string(path).inspect(|text| say(Step::Read(text.as_bytes())))
    }

    pub fn write(path: impl AsRef<Path>, text: impl AsRef<[u8]>) -> io::Result<()> {
        before("writes", path.as_ref());
        std::fs::write(path, text)
    }

    pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        before("deletes", path.as_ref());
        std::fs::remove_file(path)
    }

    pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        before(&format!("renames {} to", name(from.as_ref())), to.as_ref());
        std::fs::rename(from, to)
    }

    pub fn stamp(path: &str) -> Option<(SystemTime, u64)> {
        before("looks at", path.as_ref());
        crate::watch::stamp(path)
    }

    pub fn can_swap() -> io::Result<()> {
        if SWAPS.get() { Ok(()) } else { Err(io::ErrorKind::Unsupported.into()) }
    }

    pub fn swaps() {
        say(Step::Before("lets the two change places"));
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

    #[derive(Clone, Copy, Debug)]
    pub struct Instant(std::time::Instant);

    impl Instant {
        pub fn now() -> Self {
            Self(CLOCK.get().unwrap_or_else(std::time::Instant::now))
        }

        pub fn elapsed(&self) -> Duration {
            Self::now().0.saturating_duration_since(self.0)
        }
    }
}
