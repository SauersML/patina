//! The door of a song. Whoever opens a song first on this machine keeps the
//! door, and everyone who opens it later comes through it. If the keeper
//! leaves, or is killed, one of the others takes over by itself.
//!
//! The door is a socket in a folder that only this user can open. Nothing
//! listens on a network.
//!
//! Who keeps the door is a lock on a file, and the system takes a lock back
//! from whoever dies: what a crash leaves behind keeps nobody out.

use super::lines::hash;
use super::LONGEST_LINE;
use parking_lot::{Condvar, Mutex};
use socket::{Listener, Stream};
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long the last words may take on their way out.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// Whoever hears nothing for so long is hung up on. They may come back.
const DEAF: Duration = Duration::from_secs(10);
/// How long a newcomer leaves a door without a keeper to those who have the
/// song already. (They could all be stopped.)
const AFTER_YOU: Duration = Duration::from_secs(3);
const SOON: Duration = Duration::from_millis(10);
const LATER: Duration = Duration::from_millis(500);

/// What happens at the door, in order.
pub enum Event {
    /// The door is mine: I keep the song's file, and the others come to me.
    /// The first event for whoever is first, and a later one for whoever
    /// takes over.
    Mine,
    /// Somebody is at the other end.
    Came(Wire),
    /// Whole lines from the wire with this id, one or many.
    Heard(usize, String),
    /// Nothing more comes from them. Once for every wire, whoever hung up.
    Gone(usize),
}

/// A way to somebody. Dropped, it hangs up once everything said is out.
pub struct Wire {
    /// No other wire in this process has it, or will.
    pub id: usize,
    out: Arc<Out>,
}

impl Wire {
    /// Never waits.
    pub fn say(&self, lines: Vec<String>) {
        // (nor can much gather here: a song says no line twice to anyone, and
        // is full at MOST_BYTES)
        let mut said = self.out.said.lock();
        if !said.over {
            said.lines.extend(lines);
            self.out.more.notify_one();
        }
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.out.finish();
    }
}

/// What is said and not out yet.
#[derive(Default)]
struct Out {
    said: Mutex<Said>,
    more: Condvar,
}

#[derive(Default)]
struct Said {
    lines: Vec<String>,
    over: bool,
}

impl Out {
    fn finish(&self) {
        self.said.lock().over = true;
        self.more.notify_one();
    }

    /// Everything that's said goes out, until it's over.
    fn carry(&self, mut to: impl Write) {
        loop {
            let mut said = self.said.lock();
            self.more.wait_while(&mut said, |said| said.lines.is_empty() && !said.over);
            let lines = std::mem::take(&mut said.lines);
            drop(said);
            if lines.is_empty() {
                return;
            }
            let text = lines.join("\n") + "\n";
            if to.write_all(text.as_bytes()).and_then(|()| to.flush()).is_err() {
                let mut said = self.said.lock();
                *said = Said { lines: Vec::new(), over: true };
                return;
            }
        }
    }
}

/// My place at a song's door, before it or behind it. Dropped, it hangs up on
/// everybody once everything said is out (a second at most), and lets
/// somebody else keep the door.
pub struct Door(Arc<Room>);

struct Room {
    place: Place,
    tell: Box<dyn Fn(Event) + Send + Sync>,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    leaving: bool,
    /// The thread at the door has gone home.
    home: bool,
    /// It waits for others to come.
    keeps: bool,
    /// The wires that may still have something to say.
    wires: BTreeMap<usize, Arc<Out>>,
}

impl Door {
    /// `tell` is called from the door's own threads. The song's file need not
    /// be there yet, but its folder must be.
    pub fn at(song: &Path, tell: impl Fn(Event) + Send + Sync + 'static) -> Result<Self, String> {
        let failed = |e: io::Error| format!("{}: no door: {e}", song.display());
        let place = Place::of(song).map_err(failed)?;
        let keeper = place.claim(false, true).map_err(failed)?;
        let (state, changed) = Default::default();
        let room = Arc::new(Room { place, tell: Box::new(tell), state, changed });
        let there = room.clone();
        thread::spawn(move || {
            there.stand(keeper);
            there.state.lock().home = true;
            there.changed.notify_all();
        });
        Ok(Self(room))
    }

    /// Somebody who came another way, such as through stdin and stdout.
    pub fn wire(&self, from: impl Read + Send + 'static, to: impl Write + Send + 'static) -> Wire {
        let wire = self.0.wire(to).expect("I'm still here");
        let (room, id) = (self.0.clone(), wire.id);
        thread::spawn(move || room.hear(id, from, |_| {}));
        wire
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let room = &self.0;
        let mut state = room.state.lock();
        state.leaving = true;
        state.wires.values().for_each(|out| out.finish());
        room.changed.notify_all();
        if state.keeps {
            // so that it stops waiting for others to come
            let _ = socket::connect(&room.place.socket);
        }
        room.changed.wait_while_for(&mut state, |s| !s.home || !s.wires.is_empty(), LAST_WORDS);
    }
}

impl Room {
    /// Behind the door or before it, until I leave.
    fn stand(self: &Arc<Self>, mut keeper: Option<Keeper>) {
        let mut have = None;
        let mut wait = SOON;
        let newcomer = Instant::now();
        loop {
            if let Some(keeper) = keeper {
                return self.keep(keeper);
            }
            let came = Instant::now();
            if let Some((wire, from)) = socket::connect(&self.place.socket).ok().and_then(|s| self.talk(s)) {
                let id = wire.id;
                (self.tell)(Event::Came(wire));
                self.hear(id, from, |lines| {
                    if have.is_none() && lines.split('\n').any(|line| line.starts_with("song ")) {
                        have = self.place.have().ok();
                    }
                });
            }
            // Whoever is turned away at once doesn't knock like mad
            wait = if came.elapsed() > LATER { SOON } else { LATER.min(wait * 2) };
            let polite = newcomer.elapsed() < AFTER_YOU;
            keeper = self.place.claim(have.is_some(), polite).unwrap_or(None);
            if keeper.is_none() {
                let mut state = self.state.lock();
                self.changed.wait_while_for(&mut state, |s| !s.leaving, wait);
                if state.leaving {
                    return;
                }
            }
        }
    }

    /// The door is mine until I leave.
    fn keep(self: &Arc<Self>, keeper: Keeper) {
        let stay = {
            let mut state = self.state.lock();
            state.keeps = !state.leaving;
            state.keeps
        };
        if stay {
            (self.tell)(Event::Mine);
        }
        while stay {
            let stream = socket::accept(&keeper.listener);
            if self.state.lock().leaving {
                break;
            }
            // (too many files open, for example)
            let Ok(stream) = stream else {
                thread::sleep(SOON);
                continue;
            };
            if let Some((wire, from)) = self.talk(stream) {
                let (room, id) = (self.clone(), wire.id);
                (self.tell)(Event::Came(wire));
                thread::spawn(move || room.hear(id, from, |_| {}));
            }
        }
        self.place.leave(keeper);
    }

    /// Both directions of a stream. None if it's gone already, or I'm leaving.
    fn talk(self: &Arc<Self>, stream: Stream) -> Option<(Wire, Stream)> {
        stream.set_write_timeout(Some(DEAF)).ok()?;
        let from = stream.try_clone().ok()?;
        Some((self.wire(HangsUp(stream))?, from))
    }

    fn wire(self: &Arc<Self>, to: impl Write + Send + 'static) -> Option<Wire> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let out = Arc::new(Out::default());
        let mut state = self.state.lock();
        if state.leaving {
            return None;
        }
        state.wires.insert(id, out.clone());
        let (room, said) = (self.clone(), out.clone());
        thread::spawn(move || {
            said.carry(to);
            room.state.lock().wires.remove(&id);
            room.changed.notify_all();
        });
        Some(Wire { id, out })
    }

    /// Tells what comes, whole lines only, until nothing more does.
    fn hear(&self, id: usize, mut from: impl Read, mut note: impl FnMut(&str)) {
        let mut begun = Vec::new();
        let mut piece = vec![0; 1 << 16];
        while begun.len() <= LONGEST_LINE {
            let n = match from.read(&mut piece) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let rest = match piece[..n].iter().rposition(|b| *b == b'\n') {
                None => 0,
                Some(end) => {
                    begun.extend_from_slice(&piece[..end]);
                    let Ok(lines) = String::from_utf8(std::mem::take(&mut begun)) else { break };
                    note(&lines);
                    (self.tell)(Event::Heard(id, lines));
                    end + 1
                }
            };
            begun.extend_from_slice(&piece[rest..n]);
        }
        (self.tell)(Event::Gone(id));
    }
}

/// Where a song's door is.
struct Place {
    socket: PathBuf,
    /// Locked by whoever keeps the door.
    keeper: PathBuf,
    /// Shared by all who have the song and don't keep the door. If its keeper
    /// goes, one of them is next, and no newcomer: all they have is the file,
    /// and not what became of the song since it was opened.
    others: PathBuf,
    /// Locked for a moment by whoever looks at these files or changes them.
    moment: PathBuf,
}

struct Keeper {
    listener: Listener,
    lock: File,
}

impl Place {
    fn of(song: &Path) -> io::Result<Self> {
        let whole = song.canonicalize().or_else(|_| {
            let name = song.file_name().ok_or(ErrorKind::InvalidFilename)?;
            let folder = song.parent().filter(|folder| !folder.as_os_str().is_empty());
            Ok::<_, io::Error>(folder.unwrap_or(Path::new(".")).canonicalize()?.join(name))
        })?;
        let folder = folder()?;
        // (a socket's path has room for about a hundred bytes)
        let name = format!("{:016x}", hash(whole.as_os_str().as_encoded_bytes()));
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
    fn claim(&self, have: bool, polite: bool) -> io::Result<Option<Keeper>> {
        let _moment = self.a_moment()?;
        let lock = open(&self.keeper)?;
        if !got(lock.try_lock())? || (polite && !have && !got(open(&self.others)?.try_lock())?) {
            return Ok(None);
        }
        // what a crash left
        remove(&self.socket)?;
        Ok(Some(Keeper { listener: socket::bind(&self.socket)?, lock }))
    }

    /// I have the song now.
    fn have(&self) -> io::Result<File> {
        let _moment = self.a_moment()?;
        let others = open(&self.others)?;
        others.lock_shared()?;
        Ok(others)
    }

    /// Somebody else may keep the door. The last one leaves nothing behind.
    fn leave(&self, keeper: Keeper) {
        let moment = self.a_moment();
        let _ = remove(&self.socket);
        drop(keeper.listener);
        let alone = || got(open(&self.others)?.try_lock());
        if moment.is_ok() && alone().unwrap_or(false) {
            let _ = remove(&self.others);
            let _ = remove(&self.keeper);
        }
        drop(keeper.lock);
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

/// Dropped, it ends both directions, also for whoever is still reading.
struct HangsUp(Stream);

impl Write for HangsUp {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Drop for HangsUp {
    fn drop(&mut self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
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

    pub fn connect(path: &Path) -> io::Result<Stream> {
        let (address, socket) = (address(path)?, new()?);
        let raw = socket.as_raw_socket() as SOCKET;
        // SAFETY: the socket is open, and the address as long as it says
        checked(unsafe { ws::connect(raw, (&raw const address).cast::<SOCKADDR>(), size_of::<Address>() as i32) })?;
        Ok(socket.into())
    }
}
