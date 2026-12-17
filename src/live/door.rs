// The door of a song. Whoever opens a song first on this machine keeps its
// file and its door, and everyone who opens it later comes through the door.
// When the keeper leaves, or is killed, one of the others is next.
//
// The door is a socket in a folder that only this user can open. Nothing
// listens on a network.
//
// Who keeps the door is a lock on a file, and the system takes a lock back
// from the dead: what a crash leaves behind keeps nobody out.

use super::lines::hash;
use parking_lot::{Condvar, Mutex};
use socket::{Listener, Stream};
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Whoever reads nothing for so long is hung up on. They may come back.
const DEAF: Duration = Duration::from_secs(10);
/// How long somebody without the song leaves a door without a keeper to those
/// who have it. (They could all be stopped.)
const AFTER_YOU: Duration = Duration::from_secs(3);
/// How long closing the door may take.
const LAST: Duration = Duration::from_secs(1);
/// So many bytes the path of a socket may have on every system.
const LONGEST: usize = 103;
const SOON: Duration = Duration::from_millis(10);

fn trace(what: &str) {
    let ms = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap().as_micros();
    eprintln!("~ {} {:?} {what}", ms / 100 % 10_000_000, thread::current().id());
}
const LATER: Duration = Duration::from_millis(500);

pub enum Knock {
    /// The door is mine, and the song's file. Nobody has come in yet.
    Mine,
    /// Somebody: those who come in if the door is mine, and otherwise its
    /// keeper.
    Came(Ear, Mouth),
}

/// What somebody says.
pub struct Ear {
    from: Stream,
    /// It's the keeper's voice: when it ends somebody else is next.
    keeper: Option<Arc<Post>>,
}

/// Where they hear me. Without it their ear ends, and mine.
pub struct Mouth(Stream);

/// My place at a song's door, before it or behind it. When this is dropped
/// somebody else may keep the door, and the file.
pub struct Door(Arc<Post>);

struct Post {
    place: Place,
    on: Box<dyn Fn(Knock) + Send + Sync>,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    closed: bool,
    /// The thread at the door has gone home.
    home: bool,
    /// The door is mine.
    keeper: Option<File>,
    /// I have the song.
    other: Option<File>,
    /// There is a way to the keeper.
    linked: bool,
}

impl Door {
    /// `on` is called from the door's own thread, in order. The song's file
    /// need not be there yet, but its folder must be.
    pub fn at(song: &Path, on: impl Fn(Knock) + Send + Sync + 'static) -> Result<Self, String> {
        let failed = |e: io::Error| format!("{}: no door: {e}", song.display());
        let place = Place::of(song).map_err(failed)?;
        let mine = place.claim(false, true).map_err(failed)?;
        let (state, changed) = Default::default();
        let post = Arc::new(Post { place, on: Box::new(on), state, changed });
        let there = Arc::clone(&post);
        thread::spawn(move || {
            there.stand(mine);
            there.state.lock().home = true;
            there.changed.notify_all();
        });
        Ok(Self(post))
    }

    /// I have the song, not only its file. If the keeper goes I can be next.
    pub fn have_song(&self) {
        let other = self.0.place.have();
        self.0.state.lock().other = other.ok();
    }

    /// Nobody else comes in. The file stays mine for what is still to be
    /// written there.
    pub fn close(&self) {
        let mut state = self.0.state.lock();
        state.closed = true;
        self.0.changed.notify_all();
        if state.keeper.is_some() {
            // so that it stops waiting for others
            let _ = socket::connect(&self.0.place.socket);
        }
        self.0.changed.wait_while_for(&mut state, |state| !state.home, LAST);
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.close();
        let mut state = self.0.state.lock();
        state.other = None;
        if let Some(keeper) = state.keeper.take() {
            self.0.place.leave(keeper);
        }
    }
}

impl Post {
    /// Before the door or behind it, until it's closed.
    fn stand(self: &Arc<Self>, mut mine: Option<(Listener, File)>) {
        let mut without = Instant::now();
        let mut wait = SOON;
        loop {
            if let Some((listener, keeper)) = mine {
                trace("mine");
                return self.keep(listener, keeper);
            }
            let came = Instant::now();
            let way = self.place.knock().and_then(|stream| ends(stream, Some(self)));
            trace(&format!("knocked {:?}", way.as_ref().err().map(|e| e.kind())));
            if let Ok((ear, mouth)) = way {
                self.state.lock().linked = true;
                (self.on)(Knock::Came(ear, mouth));
                self.changed.wait_while(&mut self.state.lock(), |state| state.linked && !state.closed);
                without = Instant::now();
            }
            let mut state = self.state.lock();
            if state.closed {
                return;
            }
            let have = state.other.is_some();
            drop(state);
            let claim = self.place.claim(have, without.elapsed() < AFTER_YOU);
            trace(&format!("claim, have {have}: {:?}", claim.as_ref().map(|c| c.is_some())));
            mine = claim.unwrap_or(None);
            if mine.is_none() {
                // Whoever is turned away at once doesn't knock like mad
                wait = if came.elapsed() > LATER { SOON } else { LATER.min(wait * 2) };
                state = self.state.lock();
                self.changed.wait_while_for(&mut state, |state| !state.closed, wait);
            }
        }
    }

    fn keep(&self, listener: Listener, keeper: File) {
        self.state.lock().keeper = Some(keeper);
        let closed = || self.state.lock().closed;
        if !closed() {
            (self.on)(Knock::Mine);
        }
        while !closed() {
            let came = socket::accept(&listener);
            trace(&format!("accept {:?} closed {}", came.as_ref().err(), closed()));
            match came {
                Ok(_) if closed() => {}
                Ok(stream) => {
                    // (an error: they are gone again)
                    if let Ok((ear, mouth)) = ends(stream, None) {
                        (self.on)(Knock::Came(ear, mouth));
                    }
                }
                // (too many files open, for example)
                Err(_) => thread::sleep(SOON),
            }
        }
        self.place.shut(listener);
    }
}

fn ends(stream: Stream, keeper: Option<&Arc<Post>>) -> io::Result<(Ear, Mouth)> {
    stream.set_write_timeout(Some(DEAF))?;
    Ok((Ear { from: stream.try_clone()?, keeper: keeper.cloned() }, Mouth(stream)))
}

impl Read for Ear {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        socket::wait(&self.from)?;
        self.from.read(into)
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        if let Some(post) = &self.keeper {
            trace("the keeper's voice ends");
            post.state.lock().linked = false;
            post.changed.notify_all();
        }
    }
}

impl Write for Mouth {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Drop for Mouth {
    fn drop(&mut self) {
        trace(&format!("mouth shut {:?}", self.0.shutdown(Shutdown::Both)));
    }
}

/// Where a song's door is.
struct Place {
    socket: PathBuf,
    /// Locked by whoever keeps the door.
    keeper: PathBuf,
    /// Shared by all who have the song. If the keeper goes one of them is
    /// next, and no newcomer: all they have is the file, and not what became
    /// of the song since it was opened.
    others: PathBuf,
    /// Locked for a moment by whoever looks at these files or changes them.
    moment: PathBuf,
}

impl Place {
    fn of(song: &Path) -> io::Result<Self> {
        let whole = song.canonicalize().or_else(|_| {
            let name = song.file_name().ok_or(ErrorKind::InvalidFilename)?;
            let folder = song.parent().filter(|folder| !folder.as_os_str().is_empty());
            Ok::<_, io::Error>(folder.unwrap_or(Path::new(".")).canonicalize()?.join(name))
        })?;
        let folder = folder()?;
        let name = format!("{:016x}", hash(whole.as_os_str().as_encoded_bytes()));
        let long = folder.join(&name).as_os_str().len();
        if long > LONGEST {
            let why = format!("{} is too long a path, by {} bytes", folder.display(), long - LONGEST);
            return Err(io::Error::other(why));
        }
        Ok(Self {
            keeper: folder.join(format!("{name}.keeper")),
            others: folder.join(format!("{name}.others")),
            socket: folder.join(name),
            moment: folder.join("moment"),
        })
    }

    fn a_moment(&self) -> io::Result<File> {
        let moment = open(&self.moment)?;
        moment.lock()?;
        Ok(moment)
    }

    /// The door, if nobody keeps it.
    fn claim(&self, have: bool, polite: bool) -> io::Result<Option<(Listener, File)>> {
        let _moment = self.a_moment()?;
        let keeper = open(&self.keeper)?;
        if !got(keeper.try_lock())? || (polite && !have && !got(open(&self.others)?.try_lock())?) {
            return Ok(None);
        }
        // what a crash left
        remove(&self.socket)?;
        Ok(Some((socket::bind(&self.socket)?, keeper)))
    }

    /// To whoever keeps the door. Never while it's being made or taken away: on
    /// Windows somebody could come in then whom nobody ever hears of.
    fn knock(&self) -> io::Result<Stream> {
        let _moment = self.a_moment()?;
        // (Windows would look for one that isn't there for half a second)
        fs::symlink_metadata(&self.socket)?;
        socket::connect(&self.socket)
    }

    fn shut(&self, listener: Listener) {
        let _moment = self.a_moment();
        let _ = remove(&self.socket);
        drop(listener);
    }

    fn have(&self) -> io::Result<File> {
        let _moment = self.a_moment()?;
        let others = open(&self.others)?;
        others.lock_shared()?;
        Ok(others)
    }

    /// The last one leaves nothing behind.
    fn leave(&self, keeper: File) {
        let moment = self.a_moment();
        let alone = || got(open(&self.others)?.try_lock());
        if moment.is_ok() && alone().unwrap_or(false) {
            let _ = remove(&self.others);
            let _ = remove(&self.keeper);
        }
        drop(keeper);
    }
}

fn open(file: &Path) -> io::Result<File> {
    File::options().create(true).truncate(false).read(true).write(true).open(file)
}

fn got(lock: Result<(), TryLockError>) -> io::Result<bool> {
    match lock {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

fn remove(file: &Path) -> io::Result<()> {
    fs::remove_file(file).or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

/// Only this user can open it. (On Windows that's true of everything in there.)
fn folder() -> io::Result<PathBuf> {
    let own = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|local| Path::new(&local).join("Patina"))
    } else {
        let mac = cfg!(target_os = "macos");
        let inside = if mac { "Library/Application Support/Patina" } else { ".local/state/patina" };
        std::env::home_dir().map(|home| home.join(inside))
    };
    let folder = own.filter(|own| own.is_absolute()).ok_or(ErrorKind::NotFound)?.join("doors");
    fs::create_dir_all(&folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        extern "C" {
            fn geteuid() -> u32;
        }
        let is = fs::symlink_metadata(&folder)?;
        // SAFETY: plain libc call that can't fail
        if !is.is_dir() || is.uid() != unsafe { geteuid() } {
            return Err(io::Error::other(format!("{} belongs to somebody else", folder.display())));
        }
        if is.mode() & 0o777 != 0o700 {
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(folder)
}

#[cfg(unix)]
mod socket {
    use std::io;
    pub use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};
    use std::path::Path;

    pub fn bind(path: &Path) -> io::Result<Listener> {
        Listener::bind(path)
    }

    pub fn accept(listener: &Listener) -> io::Result<Stream> {
        Ok(listener.accept()?.0)
    }

    pub fn connect(path: &Path) -> io::Result<Stream> {
        Stream::connect(path)
    }

    pub fn wait(_: &Stream) -> io::Result<()> {
        Ok(())
    }
}

/// Windows has the same sockets, but Rust doesn't offer them there yet. Once
/// it's connected one is read and written like any other, so it can pass for
/// a `TcpStream`; there is no TCP in it.
#[cfg(windows)]
mod socket {
    use std::io;
    pub use std::net::TcpStream as Stream;
    use std::os::windows::io::{AsRawSocket, FromRawSocket, OwnedSocket};
    use std::path::Path;
    use std::sync::Once;
    use windows_sys::Win32::Networking::WinSock::{self as ws, SOCKADDR, SOCKET};

    pub struct Listener(OwnedSocket);

    #[repr(C)]
    struct Address {
        family: u16,
        path: [u8; 108],
    }

    fn address(path: &Path) -> io::Result<Address> {
        let text = path.to_str().ok_or(io::ErrorKind::InvalidFilename)?.as_bytes();
        let mut address = Address { family: ws::AF_UNIX, path: [0; 108] };
        // (one byte stays zero: the end)
        if text.len() >= address.path.len() {
            return Err(io::ErrorKind::InvalidFilename.into());
        }
        address.path[..text.len()].copy_from_slice(text);
        Ok(address)
    }

    fn checked(result: i32) -> io::Result<()> {
        if result == 0 {
            return Ok(());
        }
        // SAFETY: only reads this thread's last error
        Err(io::Error::from_raw_os_error(unsafe { ws::WSAGetLastError() }))
    }

    fn owned(socket: SOCKET) -> io::Result<OwnedSocket> {
        checked(if socket == ws::INVALID_SOCKET { -1 } else { 0 })?;
        // SAFETY: it's open, and nobody else has it
        Ok(unsafe { OwnedSocket::from_raw_socket(socket as _) })
    }

    fn new() -> io::Result<OwnedSocket> {
        static START: Once = Once::new();
        // SAFETY: WSAStartup only fills in `data`, for which zeros are valid.
        // It may be called often, and nothing here is over before the process
        START.call_once(|| unsafe {
            let mut data = std::mem::zeroed();
            ws::WSAStartup(0x202, &mut data);
        });
        let flags = ws::WSA_FLAG_OVERLAPPED | ws::WSA_FLAG_NO_HANDLE_INHERIT;
        // SAFETY: no pointer but the one that may be null
        owned(unsafe { ws::WSASocketW(ws::AF_UNIX as i32, ws::SOCK_STREAM, 0, std::ptr::null(), 0, flags) })
    }

    pub fn bind(path: &Path) -> io::Result<Listener> {
        let (address, socket) = (address(path)?, new()?);
        let raw = socket.as_raw_socket() as SOCKET;
        // SAFETY: the socket is open, and the address as long as it says
        checked(unsafe { ws::bind(raw, (&raw const address).cast::<SOCKADDR>(), size_of::<Address>() as i32) })?;
        // SAFETY: the socket is open
        checked(unsafe { ws::listen(raw, 128) })?;
        Ok(Listener(socket))
    }

    pub fn accept(listener: &Listener) -> io::Result<Stream> {
        let raw = listener.0.as_raw_socket() as SOCKET;
        // SAFETY: the socket is open, and who it is may stay unsaid
        Ok(owned(unsafe { ws::accept(raw, std::ptr::null_mut(), std::ptr::null_mut()) })?.into())
    }

    /// Until there is something to read, or nothing more comes. Now and then that wakes
    /// nobody who waits for it already, so this asks again.
    pub fn wait(stream: &Stream) -> io::Result<()> {
        let mut ask = ws::WSAPOLLFD { fd: stream.as_raw_socket() as SOCKET, events: ws::POLLRDNORM, revents: 0 };
        loop {
            // SAFETY: it's one, and the socket is open
            match unsafe { ws::WSAPoll(&mut ask, 1, 500) } {
                0 => {}
                n => return checked(n.min(0)),
            }
        }
    }

    pub fn connect(path: &Path) -> io::Result<Stream> {
        let (address, socket) = (address(path)?, new()?);
        let raw = socket.as_raw_socket() as SOCKET;
        // SAFETY: the socket is open, and the address as long as it says
        checked(unsafe { ws::connect(raw, (&raw const address).cast::<SOCKADDR>(), size_of::<Address>() as i32) })?;
        Ok(socket.into())
    }
}
