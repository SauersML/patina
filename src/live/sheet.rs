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
// if this program is gone by then, whoever has the file next reads it. And which edits
// each of these texts held is in a note (noted.rs).

use super::{lines::hash, noted};
use crate::watch::stamp;
use parking_lot::Mutex;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Some disks say only every other second that a file has changed. Until then
/// its text is read again.
const TICK: Duration = Duration::from_millis(2100);
/// So long an empty file may be one that an editor has only opened to write in it.
const EMPTY: Duration = Duration::from_secs(5);
/// On some disks, network drives above all, a file is gone for an instant while
/// a new one is put in its place, or somebody else has it for themselves. Only
/// what lasts longer than this is an error.
pub(super) const BLINK: Duration = Duration::from_millis(250);
/// So long a file that has given its place is looked at, if nothing happens there.
/// Whoever had it open has written by then.
const STAYS: Duration = Duration::from_secs(2);
/// Whoever was killed and hasn't come back for so long isn't waited for.
pub(super) const GONE: Duration = Duration::from_secs(60);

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
    /// When what we wrote last had come there, by the disk's clock and by ours.
    ours: Option<(SystemTime, Instant)>,
    /// It is empty, and nobody has been told yet.
    blank: bool,
    /// What it said last, whoever wrote it. None: what it says is news, whatever it is.
    says: Option<String>,
    /// It's no text, and `look` has said so.
    odd: bool,
    /// What stood in its place before, the oldest first.
    were: Vec<Before>,
    /// The number of the last of them.
    number: u64,
    /// The one that `look` has told of last.
    told: PathBuf,
    /// The file has given its place to none.
    gone: bool,
    /// The file has given its place, and the new one couldn't come yet. Until it has, the
    /// last of `were` is all there is of the song on this disk.
    half: bool,
    /// Since when nothing can be written there.
    stuck: Option<Instant>,
    /// Where it's written down what the texts here held, and what is said there by now.
    note: Option<PathBuf>,
    noted: String,
    /// What couldn't be written there yet.
    unnoted: Option<String>,
    /// Nobody else has the song. Then it's saved here also if that can't be written there.
    pub alone: bool,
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
    /// `look` has told of what was found here, and the song's file hasn't got it yet.
    only: bool,
    /// Whoever had the file before us left it there.
    left: bool,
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
    let read = |(what, path): (String, PathBuf)| texts(&what).map(|(number, stood, new)| (number, stood, new, path));
    let mut all: Vec<_> = beside(path, ".was").into_iter().filter_map(read).collect();
    all.sort();
    all
}

/// The number and the two texts in such a name.
fn texts(what: &str) -> Option<(u64, u64, u64)> {
    let (number, texts) = what.split_once('-')?;
    let (stood, new) = texts.split_once('-')?;
    let text = |hash| u64::from_str_radix(hash, 16).ok();
    Some((number.parse().ok()?, text(stood)?, text(new)?))
}

/// What a file is called once it has given its place. (The number is the time, or one more
/// than the last one's.)
fn was(path: &Path, last: u64, stood: u64, new: u64) -> (u64, PathBuf) {
    let number = now().max(last + 1);
    (number, named(path, number, stood, new))
}

/// One's own file is there already, so whoever had it was killed, and may not have come to
/// all that was saved there. It gives its place to a new one, and `look` reads it then like
/// any other. (Both by their hashes: what had been read in it, and what comes.)
fn make_way(path: &Path, stood: u64, new: u64) -> io::Result<()> {
    let number = were(path).last().map_or(0, |(number, ..)| *number);
    match patiently(|| did(path, std::fs::rename(path, was(path, number, stood, new).1))) {
        // (they had begun to do the same, and a network drive has only just done it)
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// What had been read in this file, which `is` something else by now or still the same: the last
/// that came there of those in its note, or a text that the song `remembers`, or what the name of
/// an older one says. 0: nothing says which it was. (`has_all`: does the file have all that the
/// second text brought where the first had something else?)
pub(super) fn had_read(
    path: &Path,
    is: u64,
    remembers: impl Fn(u64) -> bool,
    noted: &[u64],
    has_all: impl Fn(Option<u64>, u64) -> bool,
) -> u64 {
    let path = end_of(path);
    let read = |was: &PathBuf| std::fs::read(was).map_or(0, |text| hash(&text));
    let were: Vec<_> = were(&path).into_iter().map(|(_, stood, new, was)| (stood, new, read(&was))).collect();
    let wait: Vec<u64> = waiting(&path).iter().map(|text| hash(text)).collect();
    // (killed before the new one had come here: it still has the name of the one that is to make
    // way. Or it lies there, but where it comes as a second name it may be here too, and then
    // nobody can tell which of the two this was made from. The new one only counts if all that it
    // brought is still here. If that's wrong something is there twice, and everybody sees it. The
    // other way round it would be gone without a word)
    let has_name = |new: u64| were.iter().any(|(_, it, was)| (*it, *was) == (new, new));
    let came = |before: Option<u64>, new: u64| {
        new == is || !has_name(new) && (!wait.contains(&new) || has_all(before, new))
    };
    let noted = (0..noted.len()).find(|i| came(noted.get(i + 1).copied(), noted[*i])).map(|i| noted[i]);
    // (0: whoever put it there didn't know either)
    match were.iter().rev().find(|(stood, new, _)| *stood != 0 && *new != 0) {
        // (two that say the same: that is read once, and only what comes later is new)
        Some((stood, _, was)) if *was == is && *stood != is => is,
        last => match (noted, last) {
            (Some(noted), _) => noted,
            _ if remembers(is) => is,
            // (there is no note, and nobody knows this one. While it lies there twice it's what the
            // program that was killed wrote, and that was made from the one before)
            (_, Some((stood, new, _))) if *new == is && wait.contains(new) => *stood,
            (_, Some((stood, new, _))) if !came(Some(*stood), *new) => *stood,
            (_, Some((_, new, _))) if *new != is => *new,
            _ => 0,
        },
    }
}

/// What was set aside beside this file and is still there. Whoever was to say so may have
/// been killed before.
pub(super) fn set_aside_before(path: &Path) -> Vec<PathBuf> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let is_it = |file: &PathBuf| {
        let file = file.file_name().unwrap_or_default().to_string_lossy();
        let number = file.strip_prefix(&format!("{name}.before")).and_then(|rest| rest.strip_suffix(".song"));
        number.is_some_and(|n| n.is_empty() || n.strip_prefix('-').is_some_and(|n| n.parse::<u32>().is_ok()))
    };
    let files = path.parent().and_then(|folder| std::fs::read_dir(folder).ok());
    let mut all: Vec<_> = files.into_iter().flatten().flatten().map(|file| file.path()).filter(is_it).collect();
    all.sort();
    all
}

/// What still lies beside somebody's own file, a minute after they were killed: what had
/// given its place, and what never got there. It goes if it says what they had read there,
/// or what the song `remembers`, or if it's half of a text and the song begins with it.
/// Otherwise it gets a name that everybody sees.
pub(super) fn clear_up(
    song: &Path,
    is_here: impl Fn(&str) -> bool,
    remembers: impl Fn(u64) -> bool,
) -> Vec<PathBuf> {
    let show = |(what, left): (String, PathBuf)| {
        let (name, what) = what.rsplit_once(".song.")?;
        let (number, stood, meant) = match texts(what) {
            Some((number, stood, _)) => (number, Some(stood), None),
            None => meant(what).map(|(number, meant)| (number, None, Some(meant)))?,
        };
        if is_here(name) || now() < number.saturating_add(GONE.as_millis() as u64) {
            return None;
        }
        let text = std::fs::read(&left).ok()?;
        let is = hash(&text);
        let is_half = || meant.is_some_and(|meant| meant != is);
        let begins = || std::fs::read(song).is_ok_and(|song| song.starts_with(&text));
        let own = song.with_extension(format!("{name}.song"));
        let says = std::fs::read(&own).ok().map(|own| hash(&own));
        let is_known = stood == Some(is) || remembers(is) || is_half() && begins();
        // (if nobody has heard what the file itself says, the names of these tell what that was
        // made from)
        if is_known && says.is_some_and(|says| !remembers(says)) {
            return None;
        }
        // (only this one shows that the last text in the note may never have come there. So the
        // note goes first: then what somebody saves there later is from a text that nobody knows)
        let is_last = says != Some(is) && all_noted(&own).last() == Some(&is);
        if is_last && noted::write(noted::note_of(&own).as_deref(), "").is_err() {
            return None;
        }
        if is_known {
            let _ = std::fs::remove_file(&left);
            return None;
        }
        put_away(&left, &own).ok()
    };
    let own = song.with_extension("");
    let mut all = [beside(&own, ".was"), beside(&own, ".tmp")].concat();
    all.sort();
    all.into_iter().filter_map(show).collect()
}

/// The texts that the note of this file tells of, in the order in which they came there.
fn all_noted(path: &Path) -> Vec<u64> {
    let text = |line: &str| u64::from_str_radix(line.split(' ').next()?, 16).ok();
    noted::find(path).lines().filter_map(text).collect()
}

/// What a new file with this text is called until it has come: `.x.song.NUMBER-HASH.tmp`.
/// Whoever finds it sees from that whether it's whole.
fn coming(path: &Path, number: u64, text: &[u8]) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{number}-{:016x}.tmp", hash(text)))
}

/// What the files say that have such a name.
fn waiting(path: &Path) -> Vec<Vec<u8>> {
    beside(path, ".tmp").into_iter().filter_map(|(_, file)| std::fs::read(file).ok()).collect()
}

/// The number and the hash in that name, if it is one of ours. (An editor's have other names)
fn meant(what: &str) -> Option<(u64, u64)> {
    let (number, text) = what.split_once('-')?;
    let text = u64::from_str_radix(text, 16).ok().filter(|_| text.len() == 16)?;
    Some((number.parse().ok()?, text))
}

/// A file that wasn't there before, with this text or not at all.
fn begin(path: &Path, text: &[u8]) -> io::Result<()> {
    let mut file = did(path, std::fs::File::options().write(true).create_new(true).open(path))?;
    // (half a song would be taken for one that somebody has cut)
    did(path, io::Write::write_all(&mut file, text)).inspect_err(|_| drop(std::fs::remove_file(path)))
}

/// All that changes something on the disk here goes through this, for a program may end after each
/// of these steps. In the tests one does.
pub(super) fn did<T>(_path: &Path, done: io::Result<T>) -> io::Result<T> {
    #[cfg(test)]
    if done.is_ok() {
        tests::has_done(_path);
    }
    done
}

/// The same for the song's file, and it's whole from the first moment: an editor that finds
/// it empty may save, and then we would write over that. Its `note` is there before it is, and
/// only then a file in which this had been read makes way.
fn make(path: &Path, text: &[u8], note: &str, stood: Option<u64>) -> io::Result<()> {
    let (new, there, before) = (coming(path, now(), text), noted::note_of(path), noted::find(path));
    begin(&new, text)?;
    #[cfg(test)]
    tests::step(path, "a new one lies beside it");
    let noted = noted::write(there.as_deref(), note);
    #[cfg(test)]
    tests::step(path, "its note tells of the new one");
    let is_noted = noted.is_ok();
    let is_free = noted.and_then(|()| stood.map_or(Ok(()), |stood| make_way(path, stood, hash(text))));
    #[cfg(test)]
    tests::step(path, "the old one has made way");
    let done = is_free.and_then(|()| come(&new, path)).or_else(|e| match e.kind() {
        // (this disk can't say that a name is taken)
        io::ErrorKind::Unsupported if is_noted => begin(path, text).map(|()| drop(std::fs::remove_file(&new))),
        _ => Err(e),
    });
    // (as long as it lies here it hasn't come, whatever the note says)
    done.inspect_err(|_| {
        if !is_noted || noted::write(there.as_deref(), &before).is_ok() {
            drop(std::fs::remove_file(&new));
        }
    })
}

fn named(path: &Path, number: u64, stood: u64, new: u64) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{number}-{stood:016x}-{new:016x}.was"))
}

/// Where the file would be: a link may point to one that is gone.
pub(super) fn end_of(path: &Path) -> PathBuf {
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
    let wait = waiting(&path);
    let came = wait.iter().find(|text| hash(text) == new).cloned();
    let Some(text) = came.or_else(|| std::fs::read(was).ok()) else { return };
    // (a copy comes there, and another one waits: somebody may save over the first before we
    // have read it. `inherit` finds the other one then)
    if wait.contains(&text) || begin(&coming(&path, now(), &text), &text).is_ok() {
        let _ = make(&path, &text, &noted::find(&path), None);
    }
}

/// A file that was left there gets a name that everybody sees: `x.before.song`.
fn put_away(from: &Path, path: &Path) -> Result<PathBuf, String> {
    before(path, |to| place(from, to)).map_err(|e| format!("{}: {e}", from.display()))
}

/// The same for a text that still stands in the song's file and is about to be written over.
/// Once is enough.
pub(super) fn keep_beside(path: &Path, text: &str) -> Result<PathBuf, String> {
    let path = end_of(path);
    let says = |file: &PathBuf| std::fs::read_to_string(file).is_ok_and(|said| said == text);
    if let Some(there) = set_aside_before(&path).into_iter().find(says) {
        return Ok(there);
    }
    before(&path, |to| begin(to, text.as_bytes())).map_err(|e| format!("{}: {e}", path.display()))
}

/// Put something beside this file, under the first such name that is free.
fn before(path: &Path, put: impl Fn(&Path) -> io::Result<()>) -> io::Result<PathBuf> {
    let mut n = 1;
    loop {
        let to = path.with_extension(if n == 1 { "before.song".to_string() } else { format!("before-{n}.song") });
        match put(&to) {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// In milliseconds, and never the same twice.
fn now() -> u64 {
    static LAST: Mutex<u64> = Mutex::new(0);
    let mut last = LAST.lock();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
    *last = now.max(*last + 1);
    *last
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
        Ok((Self::with(path, seen, text.clone()), text))
    }

    fn with(path: &Path, seen: Stamp, text: String) -> Self {
        let (path, since, were, told) = (path.to_path_buf(), Instant::now(), Vec::new(), PathBuf::new());
        let (sure, moved, blank, gone, half) = (false, false, false, false, false);
        let (says, odd, number, saved, ours, stuck) = (Some(text), false, 0, None, None, None);
        let (note, noted) = (noted::note_of(&path), String::new());
        Self {
            path,
            seen,
            since,
            sure,
            moved,
            saved,
            ours,
            blank,
            says,
            odd,
            were,
            number,
            told,
            gone,
            half,
            stuck,
            note,
            noted,
            unnoted: None,
            alone: false,
        }
    }

    /// A new one with this text, and this `note` of what it holds. A file that is there already
    /// stays as it is, or makes way if we know what `stood` in it.
    pub fn new(path: &Path, text: &str, note: String, stood: Option<u64>) -> Result<Self, String> {
        let began = Instant::now();
        make(path, text.as_bytes(), &note, stood).map_err(|e| format!("{}: {e}", path.display()))?;
        #[cfg(test)]
        tests::hold(path);
        // (not read again: if it says something else by now, somebody has saved, and that
        // is news)
        let mut sheet = Self::with(path, None, text.to_string());
        sheet.noted = note;
        sheet.has_come(began);
        Ok(sheet)
    }

    /// The file says something new, and this is what it holds. (Before anybody hears of it. If it
    /// can't be written they hear of it all the same, and None tries again. But then nothing can
    /// come into the file either, and that is said.)
    pub fn note(&mut self, note: Option<String>) {
        let Some(note) = note.or_else(|| self.unnoted.take()).filter(|note| self.noted != *note) else { return };
        #[cfg(test)]
        tests::step(&self.path, "somebody has saved");
        match noted::write(self.note.as_deref(), &note) {
            Ok(()) => (self.noted, self.unnoted) = (note, None),
            Err(_) => self.unnoted = Some(note),
        }
        #[cfg(test)]
        tests::step(&self.path, "the note tells of the save");
    }

    /// What it says is news, though it has been read.
    pub fn unread(&mut self) {
        (self.says, self.odd, self.sure) = (None, false, false);
    }

    /// The hash of what it said last. (0: it hasn't been read)
    fn stood(&self) -> u64 {
        self.says.as_ref().map_or(0, |says| hash(says.as_bytes()))
    }

    /// Whoever had the file before may not have come to all that was written there.
    /// `look` finds that first.
    pub fn inherit(&mut self) {
        let Ok(path) = std::fs::canonicalize(&self.path) else { return };
        #[cfg(test)]
        tests::comes_late(&self.path, "before it was looked for");
        let mut all = were(&path);
        let song = std::fs::read(&path).unwrap_or_default();
        // A text that never came because whoever was to put it there was stopped.
        for (what, ours) in beside(&path, ".tmp") {
            let (Some((_, meant)), Ok(text)) = (meant(&what), std::fs::read(&ours)) else { continue };
            let new = hash(&text);
            // (the song has all of it. But if a whole one is only how the song begins, somebody has
            // deleted the end. And it may be a second name of a file that has made way since: what
            // somebody has written there is found under the other one)
            let has_it = if new == meant { song == text } else { song.starts_with(&text) };
            let is_found = |was: &Path| std::fs::read(was).is_ok_and(|there| there == text);
            if has_it || all.iter().any(|(_, stood, _, was)| *stood != new && is_found(was)) {
                let _ = did(&ours, std::fs::remove_file(&ours));
                continue;
            }
            let last = all.iter().rev().find(|(_, _, came, _)| *came == new);
            // (nothing had made way for it yet. Then the note says what it was made from)
            let noted = || {
                let noted = all_noted(&path);
                let at = noted.iter().rposition(|text| *text == new)?;
                noted[..at].last().copied()
            };
            let (number, stood) =
                last.map_or_else(|| (now(), noted().unwrap_or(0)), |(number, stood, ..)| (number + 1, *stood));
            // (if that fails it stays for whoever comes next)
            let was = named(&path, number, stood, new);
            if place(&ours, &was).is_ok() {
                all.push((number, stood, new, was));
            }
        }
        for (number, stood, new, path) in all {
            self.number = self.number.max(number);
            let since = Instant::now();
            let (read, seen, news, only, left) = (stood, None, true, false, true);
            self.were.push(Before { path, stood, read, new, seen, since, news, only, left });
        }
        #[cfg(test)]
        tests::comes_late(&self.path, "after that");
    }

    /// There is no file, though we have found one. But if one lies beside it that had given its
    /// place before we came, that was the last step of a program that was killed: a network drive
    /// may do it later than that. So it comes back, with what we had read there or else what is
    /// newest. (If somebody has moved the file themselves there is none, and it's theirs.)
    fn comes_again(&mut self) -> bool {
        let path = end_of(&self.path);
        let is_ours = |was: &Path| {
            let mut ours = self.were.iter().filter(|before| !before.left);
            ours.any(|before| before.path.file_name() == was.file_name())
        };
        let mut left = were(&path);
        left.retain(|(.., was)| !is_ours(was));
        let is_it = |was: &Path| std::fs::read(was).is_ok_and(|text| hash(&text) == self.stood());
        let Some((.., was)) = left.iter().rfind(|(.., was)| is_it(was)).or(left.last()) else { return false };
        let is_back = place(was, &path).is_ok();
        self.were.retain(|before| !is_back || before.path.file_name() != was.file_name());
        is_back
    }

    /// Some of what stood there nobody has heard of, though it's noted. So `look` says it, also if
    /// it's still the same.
    pub fn unheard(&mut self, is_it: impl Fn(u64) -> bool) {
        self.were.iter_mut().filter(|before| is_it(before.stood)).for_each(|before| before.read = 0);
    }

    /// Nobody needs the file any more, so it gives its place to none. Who has it open can
    /// still write for a moment, and `look` says so. False: it stays.
    pub fn go(&mut self) -> bool {
        let was = self.was(&self.path.clone(), (self.stood(), hash(b"")));
        self.gone = std::fs::rename(&self.path, &was).is_ok();
        if self.gone {
            let _ = noted::write(self.note.as_deref(), "");
            // (if it has been quiet for long it goes at once, but an editor that has only
            // just opened it gets an instant)
            let instant = Instant::now().checked_sub(STAYS - BLINK).unwrap_or(self.since);
            self.gave_way(was, "", self.since.max(instant));
        }
        self.gone
    }

    /// Somebody has moved the file away, and we go. What stood there before lies beside it still, and
    /// whoever opens the song next would get that. So this text, the last one, lies there too.
    pub fn lie_beside(&self, text: &str) {
        let (path, text) = (end_of(&self.path), text.as_bytes());
        if were(&path).last().is_some_and(|(_, _, new, _)| *new == hash(text)) {
            let _ = begin(&coming(&path, now(), text), text);
        }
    }

    /// Is there still something that stood there before? It goes once `look` has read it
    /// for the last time.
    pub fn has_old(&self) -> bool {
        !self.were.is_empty()
    }

    /// The song's file has all that `look` has found where it stood before. Until then the
    /// old one stays: if we end while the disk is full, the next one finds it there.
    pub fn is_written(&mut self) {
        self.were.iter_mut().for_each(|before| before.only = false);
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

    /// Nobody knows what whoever saved this had read. So it stays beside the file.
    pub fn keep(&self, text: &str) -> Result<PathBuf, String> {
        keep_beside(&self.path, text)
    }

    /// Has whoever had the file before us left what `look` has just found?
    pub fn is_left(&self) -> bool {
        self.were.iter().any(|before| before.path == self.told && before.left)
    }

    pub fn is_gone(&self) -> bool {
        self.gone
    }

    /// Has somebody written something that `look` hasn't said yet?
    pub fn is_unclear(&self) -> bool {
        self.moved || self.were.iter().any(|before| before.news)
    }

    /// Somebody has saved here, and a while later nothing new was found: it was gone
    /// before it could be read, or it says what is known. (An editor may take longer to write.)
    pub fn came_to_nothing(&self) -> bool {
        let goes_on = self.blank || self.is_unclear();
        !goes_on && self.saved.is_some_and(|since| since.elapsed() > TICK)
    }

    /// When the file was saved that stands there, as the disk says. (Whoever saves may have
    /// another clock, or set the time themselves. But later than now it can't have been.)
    pub fn when(&self) -> SystemTime {
        let says = self.seen.map_or(UNIX_EPOCH, |(when, _)| when);
        self.ours.map_or(says, |(came, since)| says.min(came + since.elapsed()))
    }

    /// When what we wrote last had come there, by the same clock.
    pub fn came(&self) -> SystemTime {
        self.ours.map_or_else(SystemTime::now, |(came, _)| came)
    }

    /// Whoever has saved here is told now what came of it. False: nobody has.
    pub fn answered(&mut self) -> bool {
        self.saved.take().is_some()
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
        let needed = self.were.last().filter(|_| self.half).map(|before| before.path.clone());
        // (without the file the newest of them is all there is of the song on this disk)
        let is_there = self.were.is_empty() || self.gone || self.path.exists();
        let newest = self.were.iter().rfind(|before| !is_there && before.path.exists());
        let newest = newest.map(|before| before.path.clone());
        let mut i = 0;
        while let Some(before) = self.were.get_mut(i) {
            i += 1;
            let seen = stamp(&before.path.to_string_lossy());
            if seen != before.seen {
                if before.seen.is_some() && seen.is_some() {
                    self.saved.get_or_insert_with(Instant::now);
                }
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
            if needed.as_ref() == Some(&before.path) && (says.is_err() || read == before.read) {
                before.news = false;
                continue;
            }
            if !is_there || says.is_ok() && read == before.read {
                before.news = false;
                if is_there && (still < STAYS || before.only || newest.as_ref() == Some(&before.path)) {
                    continue;
                }
                // (on Windows somebody may still have it for themselves)
                if is_there && did(&before.path, std::fs::remove_file(&before.path)).is_err() {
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
            // (what is found after the file has given its place to none goes to the others)
            before.only = text.is_ok() && !self.gone;
            self.told.clone_from(&before.path);
            return Some((text, Some(before.stood)));
        }
        if self.gone || self.were.iter().any(|before| before.news) {
            return None;
        }
        let seen = stamp(&self.path.to_string_lossy());
        self.moved = seen != self.seen;
        let has_gone = seen.is_none() && (self.moved || self.since.elapsed() < STAYS);
        if has_gone && !self.half && self.comes_again() {
            return None;
        }
        if self.moved {
            (self.seen, self.since, self.sure, self.blank) = (seen, Instant::now(), false, false);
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
            Err(e) if e.kind() == io::ErrorKind::InvalidData && !self.odd => {
                (self.says, self.odd) = (None, true);
                return Some((Err("this is no text".to_string()), None));
            }
            Err(_) => return None,
        };
        self.odd = false;
        // (one that is empty has only just been opened to be written)
        let is_news = self.says.as_ref() != Some(&text);
        self.blank = is_news && text.trim().is_empty() && self.since.elapsed() < EMPTY;
        self.sure &= !self.blank;
        if !is_news || self.blank {
            return None;
        }
        // (it may have been written before the first look)
        if self.says.replace(text.clone()).is_some() {
            self.saved.get_or_insert(self.since);
        }
        Some((Ok(text), None))
    }

    /// Put this text there, and this `note` of what it holds. False: somebody else has just
    /// written, or the file isn't there for an instant, so look first.
    pub fn write(&mut self, text: &str, note: String) -> Result<bool, String> {
        // (or what it says is news that nobody has read yet)
        if self.says.is_none() && !self.odd && !self.sure {
            return Ok(false);
        }
        match self.put(text, (self.stood(), hash(text.as_bytes())), note) {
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
        let (ours, back) = (self.stood(), hash(text.as_bytes()));
        let is_ours = std::fs::read(&self.path).is_ok_and(|now| hash(&now) == ours);
        let told = self.were.iter().position(|before| before.path == self.told);
        let stood = told.map_or(0, |at| self.were[at].stood);
        // (until this is mended nobody writes in the song's file, and it hasn't got ours any
        // more. So ours stays, under a name that says from the start: it never got there)
        let is_back = is_ours && matches!(self.put(text, (stood, ours), self.noted.clone()), Ok(true));
        // (also if somebody was quicker: then their text is there, and ours isn't either)
        if let Some(before) = self.were.last_mut().filter(|before| (before.stood, before.new) == (ours, back)) {
            before.only = true;
        }
        if is_back {
            self.unread();
            self.saved.get_or_insert(self.since);
            if let Some(at) = told {
                self.were[at].only = false;
            }
        }
        is_back
    }

    /// What the file is called once it has given its place: what stood there, and what came.
    fn was(&mut self, path: &Path, (stood, new): (u64, u64)) -> PathBuf {
        let (number, was) = was(path, self.number, stood, new);
        self.number = number;
        was
    }

    /// The file is here now, and one with the text `new` has its place.
    fn gave_way(&mut self, was: PathBuf, new: &str, since: Instant) {
        let (stood, new) = (self.stood(), hash(new.as_bytes()));
        // (first the time, then the text: what comes in between is seen later)
        let seen = stamp(&was.to_string_lossy());
        let news = !std::fs::read(&was).is_ok_and(|text| hash(&text) == stood);
        let (path, read, only, left) = (was, stood, false, false);
        self.were.push(Before { path, stood, read, new, seen, since, news, only, left });
    }

    /// What we `began` to write then stands there now.
    fn has_come(&mut self, began: Instant) {
        let (seen, now) = (stamp(&self.path.to_string_lossy()), Instant::now());
        self.ours = seen.map(|(when, _)| (stands(when, now - began), now));
        (self.seen, self.since, self.sure) = (seen, now, false);
    }

    /// Put this text there, and what gives its place to it says these two in its name.
    fn put(&mut self, text: &str, name: (u64, u64), note: String) -> io::Result<bool> {
        // (a link stays a link: what it points to is replaced. If the new one couldn't come
        // the last time there is nothing to replace, unless somebody has put one there)
        self.half &= !self.path.exists();
        let path = if self.half { end_of(&self.path) } else { std::fs::canonicalize(&self.path)? };
        let was = self.was(&path, name);
        let old = self.were.last().filter(|_| self.half).map_or(&path, |before| &before.path);
        let half = std::cell::Cell::new(self.half);
        let new = coming(&path, self.number, text.as_bytes());
        let fill = || -> io::Result<bool> {
            match std::fs::metadata(old) {
                Ok(old) => std::fs::set_permissions(&new, old.permissions())?,
                // (if the old one is lost as well, this is all there is of the song)
                Err(_) if half.get() => {}
                Err(e) => return Err(e),
            }
            if half.get() {
                come(&new, &path)?;
                half.set(false);
                return Ok(true);
            }
            match change_places(&new, &path, &was, &half) {
                // (this disk can't: a save in the same instant as ours can be lost)
                Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                    if hash(&std::fs::read(&path)?) != self.stood() {
                        return Ok(false);
                    }
                    did(&path, std::fs::rename(&new, &path)).map(|()| true)
                }
                done => done.map(|()| true),
            }
        };
        let began = Instant::now();
        let mut is_noted = false;
        let done = begin(&new, text.as_bytes()).and_then(|()| {
            #[cfg(test)]
            tests::step(&self.path, "it lies beside the file");
            let noted = noted::write(self.note.as_deref(), &note);
            #[cfg(test)]
            tests::step(&self.path, "the note tells of it");
            is_noted = noted.is_ok();
            let done = if self.alone { fill() } else { noted.and_then(|()| fill()) };
            // (as long as it lies here it hasn't come, whatever the note says)
            let is_back = || !is_noted || noted::write(self.note.as_deref(), &self.noted).is_ok();
            if !matches!(done, Ok(true)) && is_back() {
                let _ = std::fs::remove_file(&new);
            }
            #[cfg(test)]
            tests::step(&self.path, "it has its place");
            done
        });
        // (it may have left its place, and then somebody was quicker than the new one)
        if !self.half && (half.get() || was.exists()) {
            self.gave_way(was, text, Instant::now());
        }
        self.half = half.get();
        if matches!(done, Ok(true)) {
            self.says = Some(text.to_string());
            if is_noted {
                (self.noted, self.unnoted) = (note, None);
            } else {
                self.unnoted = Some(note);
            }
            self.has_come(began);
        } else {
            self.sure = false;
        }
        done
    }
}

/// When a file stands in its place at the latest, if the disk says that it was written `when`,
/// and all of it `took` so long. (One that counts whole seconds may be two behind.)
fn stands(when: SystemTime, took: Duration) -> SystemTime {
    let is_coarse = when.duration_since(UNIX_EPOCH).is_ok_and(|since| since.subsec_nanos() == 0);
    when + took + if is_coarse { TICK } else { Duration::ZERO }
}

/// `RENAME_SWAP` on a Mac, `RENAME_EXCHANGE` on Linux: the two change places.
#[cfg(not(windows))]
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
    tests::can(from, how)?;
    // SAFETY: both names end with a zero and live until the call is over.
    if unsafe { call(a.as_ptr(), b.as_ptr(), how) } {
        return did(to, Ok(()));
    }
    let why = io::Error::last_os_error();
    Err(if why.raw_os_error().is_some_and(|n| NEVER.contains(&n)) { io::ErrorKind::Unsupported.into() } else { why })
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
fn rename(_: &Path, _: &Path, _: u32) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Put the new file in this one's place, which is called `was` from then on, and
/// nobody finds the place empty. After an error nothing has happened, and if that is
/// `Unsupported` this disk never can.
#[cfg(not(windows))]
fn swap(new: &Path, path: &Path, was: &Path) -> io::Result<()> {
    // (the new one is whole, so it may be found under that name if we end here)
    did(new, std::fs::rename(new, was))?;
    rename(was, path, SWAP).inspect_err(|_| drop(std::fs::rename(was, new)))
}

#[cfg(windows)]
fn swap(_: &Path, _: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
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
    did(path, if done { Ok(()) } else { Err(io::Error::last_os_error()) })
}

#[cfg(not(windows))]
fn place(file: &Path, path: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let which = |path: &Path| std::fs::metadata(path).ok().map(|file| (file.dev(), file.ino()));
    let ours = which(file);
    let done = match rename(file, path, FREE) {
        Ok(()) => return Ok(()),
        // (then as a second name, and the first one goes. To look whether the name is free
        // and then rename would replace what somebody has put there in between)
        Err(e) if e.kind() == io::ErrorKind::Unsupported => did(path, std::fs::hard_link(file, path)),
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
    match did(file, std::fs::remove_file(file)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// `Unsupported` if the new one couldn't come later without replacing what somebody has
/// put there. (It's tried with a name that is free: Linux says that one is taken before
/// it asks the disk.)
#[cfg(not(windows))]
fn can_place(new: &Path, was: &Path) -> io::Result<()> {
    match rename(new, was, FREE) {
        Ok(()) => did(new, std::fs::rename(was, new)),
        Err(_) if did(was, std::fs::hard_link(new, was)).is_ok() || was.exists() => Ok(()),
        Err(_) => Err(io::ErrorKind::Unsupported.into()),
    }
}

#[cfg(windows)]
fn can_place(_: &Path, _: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(windows)]
fn name(path: &Path) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect()
}

/// Put the new file in this one's place, which is called `was` from then on: in one step
/// if this disk can, and else in two. After an error the old one is there, or what
/// somebody else has put there. If that is `Unsupported` nothing has happened, and this
/// disk can do neither. If there is no file at all then, it's `half` done.
fn change_places(new: &Path, path: &Path, was: &Path, half: &std::cell::Cell<bool>) -> io::Result<()> {
    #[cfg(test)]
    let swap = tests::swap_or_hold;
    match swap(new, path, was) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            give_way(new, path, was)?;
            #[cfg(test)]
            tests::hold(path);
            let done = take_place(new, path, was);
            half.set(matches!(&done, Err(e) if e.kind() != io::ErrorKind::AlreadyExists) && !path.exists());
            done
        }
        done => done,
    }
}

/// The first of two steps: the old file goes, and nothing is there for an instant.
fn give_way(new: &Path, path: &Path, was: &Path) -> io::Result<()> {
    // (the new one is whole, so it may be found under the old one's name)
    can_place(new, was)?;
    // (in one go: between a second name and the end of the first somebody's save would
    // go with it)
    let away: fn(&Path, &Path) -> io::Result<()> =
        if cfg!(windows) { place } else { |a, b| did(a, std::fs::rename(a, b)) };
    #[cfg(test)]
    tests::ends_early(path, was);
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
    come(new, path).inspect_err(|_| drop(place(was, path)))
}

/// The new one comes where nothing is. That may fail for an instant.
fn come(new: &Path, path: &Path) -> io::Result<()> {
    let since = Instant::now();
    loop {
        match place(new, path) {
            Err(e) if matches!(e.kind(), io::ErrorKind::AlreadyExists | io::ErrorKind::Unsupported) => return Err(e),
            Err(_) if since.elapsed() < BLINK => std::thread::sleep(Duration::from_millis(5)),
            done => return done,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::{bring_back, change_places, clear_up, coming, give_way, had_read, hash, make_way, named, now, patiently};
    use super::{noted, place, put_away, stands, take_place, Sheet, BLINK, STAYS, TICK};
    use crate::hand::Splice;
    use crate::live::{house::House, words};
    use std::cell::RefCell;
    use std::fs::File;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    thread_local! {
        /// What somebody does between our two steps. With this there are two on every disk.
        static BETWEEN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    /// The songs that change in two steps on every disk, with a second in between.
    static HELD: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

    fn is_held(path: &Path) -> bool {
        HELD.lock().unwrap().iter().any(|held| held == path)
    }

    pub(super) fn swap_or_hold(new: &Path, path: &Path, was: &Path) -> std::io::Result<()> {
        if is_held(path) || BETWEEN.with_borrow(|between| between.is_some()) {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        super::swap(new, path, was)
    }

    /// A new file that somebody writes in before `Sheet::new` is done.
    static HELD_NEW: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

    /// Whose program is stopped, and at which step.
    static STOPS: std::sync::Mutex<Vec<(PathBuf, &str)>> = std::sync::Mutex::new(Vec::new());

    pub fn stop(path: &Path, at: &'static str) {
        STOPS.lock().unwrap().push((path.to_path_buf(), at));
    }

    pub fn stopped(path: &Path) -> bool {
        STOPS.lock().unwrap().iter().all(|(stops, _)| stops != path)
    }

    /// Whose program is killed just before the old file goes, when that is done all the same, and
    /// what it's called then.
    static LATE: std::sync::Mutex<Vec<(PathBuf, &str, Option<PathBuf>)>> = std::sync::Mutex::new(Vec::new());

    pub fn late(path: &Path, when: &'static str) {
        LATE.lock().unwrap().push((path.to_path_buf(), when, None));
    }

    /// Has the program been killed, and has the old file gone?
    pub fn is_late(path: &Path) -> [bool; 2] {
        let all = LATE.lock().unwrap();
        let it = all.iter().find(|late| late.0 == path);
        [it.is_none_or(|late| late.2.is_some()), it.is_none()]
    }

    pub(super) fn ends_early(path: &Path, was: &Path) {
        let mut all = LATE.lock().unwrap();
        let Some(late) = all.iter_mut().find(|late| late.0 == path && late.2.is_none()) else { return };
        late.2 = Some(was.to_path_buf());
        drop(all);
        panic!("stopped, as it should be, before the old one has gone");
    }

    pub(super) fn comes_late(path: &Path, when: &str) {
        let mut all = LATE.lock().unwrap();
        let it = all.iter().position(|late| late.0 == path && late.1 == when && late.2.is_some());
        let Some(was) = it.and_then(|n| all.remove(n).2) else { return };
        std::fs::rename(path, was).unwrap();
    }

    /// The thread that has the file ends here, and cleans nothing up.
    pub fn step(path: &Path, at: &str) {
        let mut stops = STOPS.lock().unwrap();
        let Some(n) = stops.iter().position(|stop| *stop == (path.to_path_buf(), at)) else { return };
        stops.remove(n);
        drop(stops);
        panic!("stopped, as it should be: {at}");
    }

    /// A program that ends after so many steps on the disk, all of them about one file.
    struct Ends {
        file: PathBuf,
        note: String,
        /// What this disk is not to be able to do: `SWAP`, `FREE`.
        cannot: Vec<u32>,
        done: usize,
        last: usize,
        is_over: bool,
        /// After so many of them somebody does this.
        between: Option<(usize, Box<dyn FnOnce() + Send>)>,
    }

    static ENDS: std::sync::Mutex<Vec<Ends>> = std::sync::Mutex::new(Vec::new());

    /// The files beside this one that are about it have its name in theirs, and its note has the
    /// name that `note_of` gives.
    fn is_about(ends: &Ends, path: &Path) -> bool {
        let name = path.file_name().unwrap().to_string_lossy();
        let its = ends.file.file_name().unwrap().to_string_lossy();
        path.parent() == ends.file.parent() && name.contains(&*its) || name.starts_with(&ends.note)
    }

    /// The ways in which a new file can come in the place of an old one, by what the disk can't do.
    #[cfg(not(windows))]
    pub const WAYS: [&[u32]; 3] = [&[], &[super::SWAP], &[super::SWAP, super::FREE]];
    #[cfg(windows)]
    pub const WAYS: [&[u32]; 1] = [&[]];

    /// Whoever has this file ends after so many steps from now on.
    pub fn ends(file: &Path, cannot: &[u32], last: usize, between: Option<(usize, Box<dyn FnOnce() + Send>)>) {
        let note = super::noted::note_of(file).unwrap().file_stem().unwrap().to_string_lossy().into_owned();
        let (file, cannot) = (file.to_path_buf(), cannot.to_vec());
        let mut all = ENDS.lock().unwrap();
        all.retain(|ends| ends.file != file);
        all.push(Ends { file, note, cannot, done: 0, last, is_over: false, between });
    }

    pub fn has_ended(file: &Path) -> bool {
        ENDS.lock().unwrap().iter().any(|ends| ends.file == file && ends.is_over)
    }

    pub fn has_done(path: &Path) {
        let mut all = ENDS.lock().unwrap();
        let Some(ends) = all.iter_mut().find(|ends| is_about(ends, path)) else { return };
        ends.done += 1;
        let (done, last) = (ends.done, ends.last);
        let between = ends.between.take_if(|(after, _)| *after == done);
        drop(all);
        if let Some((_, between)) = between {
            between();
        }
        if done == last {
            let mut all = ENDS.lock().unwrap();
            all.iter_mut().filter(|ends| is_about(ends, path)).for_each(|ends| ends.is_over = true);
            drop(all);
            panic!("stopped, as it should be, after {done} steps");
        }
    }

    pub(super) fn can(path: &Path, how: u32) -> std::io::Result<()> {
        let all = ENDS.lock().unwrap();
        let cannot = all.iter().any(|ends| is_about(ends, path) && ends.cannot.contains(&how));
        if cannot { Err(std::io::ErrorKind::Unsupported.into()) } else { Ok(()) }
    }

    /// This one changes in two steps on every disk, with a second in between.
    pub fn hold_every_step(path: &Path) {
        HELD.lock().unwrap().push(path.to_path_buf());
    }

    pub(super) fn hold(path: &Path) {
        if let Some(between) = BETWEEN.take() {
            between();
        }
        step(path, "the old one has gone");
        if is_held(path) || HELD_NEW.lock().unwrap().as_deref() == Some(path) {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// A folder with this song, unless two files can't change places on this disk.
    fn folder(name: &str, text: &str) -> Option<(PathBuf, PathBuf)> {
        let dir = std::env::temp_dir().join(format!("patina-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [path, new, was] = ["x.song", "new", "was"].map(|name| dir.join(name));
        [&path, &new].into_iter().for_each(|file| std::fs::write(file, text).unwrap());
        if change_places(&new, &path, &was, &Default::default()).is_err() {
            eprintln!("NOT TESTED: on this disk two files can't change places");
            std::fs::remove_dir_all(&dir).unwrap();
            return None;
        }
        std::fs::remove_file(was).unwrap();
        Some((dir, path))
    }

    fn put(sheet: &mut Sheet, text: &str) {
        while !sheet.write(text, String::new()).unwrap() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn heard(sheet: &mut Sheet) -> (Result<String, String>, Option<u64>) {
        let since = Instant::now();
        loop {
            // (where a disk doesn't say that something has changed, it's read after `STAYS`)
            assert!(since.elapsed() < 2 * STAYS, "nobody heard it");
            if let Some(heard) = sheet.look() {
                return heard;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Nobody writes there any more, and they say nothing new.
    fn until_the_old_ones_go(sheet: &mut Sheet) {
        sheet.is_written();
        let since = Instant::now();
        while sheet.has_old() {
            assert!(since.elapsed() < 3 * STAYS, "they never went");
            assert_eq!(sheet.look(), None);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let files = std::fs::read_dir(dir).unwrap();
        let files = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        // (some disks keep what is deleted under a name of their own)
        let is_the_disks = |name: &String| name.starts_with(".fuse_hidden") || name.starts_with(".nfs");
        let mut all: Vec<_> = files.filter(|name| !is_the_disks(name)).collect();
        all.sort();
        all
    }

    #[test]
    fn what_cannot_be_read_stands_there_again_unless_somebody_wrote_since() {
        let path = std::env::temp_dir().join(format!("patina-back-{}.song", std::process::id()));
        std::fs::write(&path, "one\n").unwrap();
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        assert_eq!(sheet.write("two\n", String::new()), Ok(true));
        assert!(sheet.put_back("one?\n"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one?\n");
        assert_eq!(sheet.look(), Some((Ok("one?\n".to_string()), None)), "and is news");
        std::fs::write(&path, "three\n").unwrap();
        assert!(!sheet.put_back("one?\n"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "three\n");
        assert_eq!(heard(&mut sheet), (Ok("three\n".to_string()), None));
        until_the_old_ones_go(&mut sheet);
        std::fs::remove_file(&path).unwrap();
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

    /// Newt and Crow were killed a while ago and haven't come back. What says nothing new
    /// goes, and what does gets a name that everybody sees, also if it never got its place.
    /// What Lark has is Lark's, who is here, and Wren may come back any moment.
    #[test]
    fn what_was_left_by_those_who_never_came_back_is_cleared_up() {
        let dir = std::env::temp_dir().join(format!("patina-cleared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [had, new] = ["bpm 120\n", "bpm 121\n"].map(|text| hash(text.as_bytes()));
        let name = |own: &str, number: u64| format!(".{own}.{number}-{had:016x}-{new:016x}.was");
        let leave = |own: &str, number, says: &str| std::fs::write(dir.join(name(own, number)), says).unwrap();
        std::fs::write(dir.join("x.song"), "bpm 121\n").unwrap();
        leave("x.newt.song", 1000, "bpm 120\n");
        leave("x.newt.song", 2000, "bpm 90\n");
        leave("x.crow.song", 1000, "bpm 77\n");
        leave("x.lark.song", 1000, "bpm 77\n");
        leave("x.song", 1000, "bpm 77\n");
        let just_now = now();
        leave("x.wren.song", just_now, "bpm 77\n");
        let begun = |own: &str, number, new: &str| coming(&dir.join(own), number, new.as_bytes());
        std::fs::write(begun("x.newt.song", 3000, "bpm 90\n"), "bpm 90\n").unwrap();
        std::fs::write(begun("x.newt.song", 4000, "bpm 91\n"), "bp").unwrap();
        std::fs::write(begun("x.crow.song", 3000, "bpm 66\n"), "bpm 66\n").unwrap();
        // (nobody has heard what Moth's file says, and it takes both to tell what that was
        // made from)
        leave("x.moth.song", 1000, "bpm 120\n");
        let moths = begun("x.moth.song", 3000, "bpm 121\n");
        std::fs::write(&moths, "bpm 121\n").unwrap();
        std::fs::write(dir.join("x.moth.song"), "bpm 55\n").unwrap();
        let larks = begun("x.lark.song", 3000, "bpm 66\n");
        std::fs::write(&larks, "bpm 66\n").unwrap();

        let known = [hash(b"bpm 90\n"), new];
        let (is_here, remembers) = (|name: &str| name == "lark", |text: u64| known.contains(&text));
        let clear = || clear_up(&dir.join("x.song"), is_here, remembers);
        let crows = ["x.crow.before.song", "x.crow.before-2.song"].map(|name| dir.join(name));
        assert_eq!(clear(), crows);
        assert_eq!(crows.map(|path| std::fs::read_to_string(path).unwrap()), ["bpm 77\n", "bpm 66\n"]);
        let [larks, moths] = [larks, moths].map(|path| path.file_name().unwrap().to_string_lossy().into_owned());
        let mut left = [name("x.lark.song", 1000), larks, name("x.moth.song", 1000), moths].to_vec();
        left.extend([name("x.song", 1000), name("x.wren.song", just_now)]);
        left.extend(["x.crow.before-2.song", "x.crow.before.song", "x.moth.song", "x.song"].map(String::from));
        assert_eq!(names(&dir), left);
        assert!(clear().is_empty());
        let moth = dir.join("x.moth.song");
        let stood = had_read(&moth, hash(&std::fs::read(&moth).unwrap()), remembers, &[], |_, _| false);
        make_way(&moth, stood, new).unwrap();
        let last = super::were(&moth).pop().unwrap();
        assert_eq!((last.1, last.2, std::fs::read_to_string(last.3).unwrap()), (had, new, "bpm 55\n".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Killed while the file changed, and then somebody saves there. The new text counts as read
    /// only if nothing it brought is missing, whatever the disk can do.
    #[test]
    fn what_a_file_was_made_from_shows_in_what_lies_beside_it() {
        let dir = std::env::temp_dir().join(format!("patina-made-from-{}", std::process::id()));
        let path = dir.join("x.song");
        let [old, new, newer] = ["bpm 120\n", "bpm 97\n", "bpm 97\n# newer\n"];
        let is = |text: &str| hash(text.as_bytes());
        // (what lies there, what the file says, and what that was made from)
        let way = [(".was", old), (".tmp", new)];
        let twice = [(".was", old), (".tmp", new), (".tmp", newer)];
        let rows: [(&[(&str, &str)], &[&str], &str, &str); 16] = [
            (&way, &[new, old], new, new),
            (&way, &[new, old], "bpm 97\n# more\n", new),
            (&way, &[new, old], "bpm 143\n", old),
            (&way[1..], &[new, old], new, new),
            (&way[1..], &[new, old], "bpm 97\n# more\n", new),
            (&way[1..], &[new, old], "bpm 143\n", old),
            (&way[1..], &[new, old], old, old),
            (&[(".was", new)], &[new, old], "bpm 97\n# more\n", old),
            (&twice, &[newer, new, old], "bpm 97\n# newer\n# more\n", newer),
            (&twice, &[newer, new, old], "bpm 97\n# more\n", new),
            (&twice, &[newer, new, old], "bpm 143\n", old),
            (&[], &[new, old], "bpm 143\n", new),
            (&way[1..], &[new], "bpm 143\n", ""),
            (&way, &[], "bpm 143\n", old),
            (&way, &[], new, old),
            (&way[..1], &[], new, ""),
        ];
        for (n, (beside, noted, says, read)) in rows.into_iter().enumerate() {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, says).unwrap();
            for (end, text) in beside {
                let was = named(&path, 1, is(old), is(new));
                let file = if *end == ".was" { was } else { coming(&path, 1, text.as_bytes()) };
                std::fs::write(file, text).unwrap();
            }
            let text = |it: u64| [old, new, newer].into_iter().find(|text| is(text) == it).unwrap();
            let has_all = |before: Option<u64>, there| {
                words::has_what_came(before.map_or("", text), text(there), says)
            };
            let hashes: Vec<_> = noted.iter().map(|text| is(text)).collect();
            let found = had_read(&path, is(says), |_| false, &hashes, has_all);
            assert_eq!(found, if read.is_empty() { 0 } else { is(read) }, "row {n}: {says:?}");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// Somebody has moved the file away. What lies beside it stays as long as there is no other, and
    /// doesn't come in its place: it's theirs.
    #[test]
    fn what_stood_there_before_stays_until_there_is_a_file() {
        let dir = std::env::temp_dir().join(format!("patina-moved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [path, away] = ["x.song", "away"].map(|name| dir.join(name));
        std::fs::write(&path, "bpm 120\n").unwrap();
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        put(&mut sheet, "bpm 121\n");
        std::fs::rename(&path, &away).unwrap();
        let since = Instant::now();
        while since.elapsed() < STAYS + Duration::from_secs(1) {
            assert_eq!(sheet.look(), None);
            std::thread::sleep(Duration::from_millis(5));
        }
        let left = names(&dir);
        assert!(left.len() == 2 && left[0].ends_with(".was") && left[1] == "away", "{left:?}");
        std::fs::rename(&away, &path).unwrap();
        until_the_old_ones_go(&mut sheet);
        assert_eq!(names(&dir), ["x.song"]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "bpm 121\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Whoever comes back wants to give their file's place to a new one, and it has gone already.
    #[test]
    fn a_new_one_comes_also_where_the_old_one_has_just_gone() {
        let dir = std::env::temp_dir().join(format!("patina-just-gone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.lark.song");
        let sheet = Sheet::new(&path, "bpm 120\n", String::new(), Some(hash(b"bpm 97\n"))).unwrap();
        assert_eq!((std::fs::read_to_string(&path).unwrap().as_str(), sheet.has_old()), ("bpm 120\n", false));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Lark was killed while the file changed, and stays away for more than a minute. What lies
    /// beside it goes, and then the note may not say any more that the new text came there.
    #[test]
    fn a_note_goes_with_what_shows_that_its_last_text_never_came() {
        let dir = std::env::temp_dir().join(format!("patina-note-goes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let own = dir.join("x.lark.song");
        let [old, new] = ["bpm 120\n", "bpm 97\n"];
        let [had, is] = [old, new].map(|text| hash(text.as_bytes()));
        let note = format!("{had:016x}\n{is:016x} crow.aaaaa/1\n");
        for (says, beside, stays) in [
            (None, coming(&own, 1000, new.as_bytes()), false),
            (Some(old), coming(&own, 1000, new.as_bytes()), false),
            (Some(old), named(&own, 1000, had, is), false),
            (Some(new), coming(&own, 1000, new.as_bytes()), true),
        ] {
            let _ = std::fs::remove_file(&own);
            says.into_iter().for_each(|says| std::fs::write(&own, says).unwrap());
            std::fs::write(&beside, new).unwrap();
            noted::write(noted::note_of(&own).as_deref(), &note).unwrap();
            assert!(clear_up(&dir.join("x.song"), |_| false, |text| [had, is].contains(&text)).is_empty());
            assert_eq!((beside.exists(), noted::find(&own) == note), (false, stays), "{says:?}, {beside:?}");
        }
        noted::write(noted::note_of(&own).as_deref(), "").unwrap();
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
        std::fs::write(coming(&path, 1, b"bpm 123\n"), "bp").unwrap();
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

    /// What was found in an old file is only in this program until the song's file has it,
    /// and that takes long if the disk is full. The old one stays until then.
    #[test]
    fn what_was_found_stays_until_it_is_written() {
        let dir = std::env::temp_dir().join(format!("patina-found-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, late) = (dir.join("x.song"), "bpm 120\n# late\n");
        std::fs::write(&path, "bpm 121\n").unwrap();
        let [had, new] = ["bpm 120\n", "bpm 121\n"].map(|text| hash(text.as_bytes()));
        let was = dir.join(format!(".x.song.1-{had:016x}-{new:016x}.was"));
        std::fs::write(&was, late).unwrap();
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        sheet.inherit();
        assert_eq!(heard(&mut sheet), (Ok(late.to_string()), Some(had)));
        let since = Instant::now();
        while since.elapsed() < STAYS + Duration::from_secs(1) {
            assert_eq!(sheet.look(), None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(std::fs::read_to_string(&was).unwrap(), late);
        until_the_old_ones_go(&mut sheet);
        assert_eq!(names(&dir), ["x.song"]);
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

    /// The old file has gone, and then the disk was away: the new one couldn't come, and the
    /// old one couldn't go back. It isn't thrown away, and the new one comes later. What
    /// somebody else has put there meanwhile stays.
    #[test]
    fn a_second_step_that_failed_is_made_later() {
        for (theirs, is_lost) in [(None, false), (Some("bpm 99\n"), false), (None, true)] {
            let Some((dir, path)) = folder("half", "bpm 120\n") else { return };
            let path = std::fs::canonicalize(path).unwrap();
            let (mut sheet, _) = Sheet::open(&path).unwrap();
            put(&mut sheet, "bpm 119\n");
            put(&mut sheet, "bpm 120\n");
            let name = (hash(b"bpm 120\n"), hash(b"bpm 121\n"));
            let (new, was) = (dir.join("new"), sheet.was(&path, name));
            std::fs::write(&new, "bpm 121\n").unwrap();
            if give_way(&new, &path, &was).is_err() {
                eprintln!("NOT TESTED: on this disk a file has only one name");
                return std::fs::remove_dir_all(&dir).unwrap();
            }
            std::fs::remove_file(&new).unwrap();
            sheet.gave_way(was.clone(), "bpm 121\n", Instant::now());
            sheet.half = true;
            if is_lost {
                std::fs::remove_file(&was).unwrap();
            }
            let since = Instant::now();
            while since.elapsed() < STAYS + 2 * BLINK {
                assert_eq!(sheet.look(), None);
                std::thread::sleep(Duration::from_millis(5));
            }
            let there = std::fs::read_to_string(&was).ok();
            assert_eq!((path.exists(), there.as_deref()), (false, Some("bpm 120\n").filter(|_| !is_lost)));
            assert_eq!(names(&dir).len(), 1, "the older ones have gone, but not the last that is there");
            if let Some(theirs) = theirs {
                std::fs::write(&path, theirs).unwrap();
                assert_eq!(heard(&mut sheet), (Ok(theirs.to_string()), None));
            }
            put(&mut sheet, "bpm 122\n");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "bpm 122\n");
            until_the_old_ones_go(&mut sheet);
            assert_eq!(names(&dir), ["x.song"]);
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
        HELD.lock().unwrap().push(path.clone());
        add(1);
        wait("the instant without a file", &|| !path.exists());
        (add(2), add(3));
        let second = House::open(&path, None).unwrap();
        HELD.lock().unwrap().retain(|held| *held != path);
        let is_there = |text: &str| std::fs::read_to_string(&path).is_ok_and(|file| file == text);
        let all = "# 3\n# 2\n# 1\nbpm 120\ntrack bass\nC4:1 D4\n";
        wait("all three in the file", &|| is_there(all));
        // (what came in twice would be there at the next look)
        std::thread::sleep(2 * BLINK);
        assert!(is_there(all), "{:?}", std::fs::read_to_string(&path));
        for house in [&first, &second] {
            assert_eq!((house.news(0).text.as_str(), house.news(0).aside.len()), (all, 0));
        }
        // (whoever has the file goes last, and leaves nothing beside it)
        (drop(second), drop(first));
        assert_eq!(names(&dir), ["x.song"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A new file is whole from the first moment, and an editor saves there before anyone has
    /// looked again: that is news.
    #[test]
    fn what_is_saved_in_a_new_file_at_once_is_heard() {
        let dir = std::env::temp_dir().join(format!("patina-new-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.song");
        *HELD_NEW.lock().unwrap() = Some(path.clone());
        let mut sheet = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !path.exists() {
                    std::thread::yield_now();
                }
                assert_eq!(std::fs::read_to_string(&path).unwrap(), "bpm 120\n");
                std::fs::write(&path, "bpm 121\n").unwrap();
            });
            Sheet::new(&path, "bpm 120\n", String::new(), None).unwrap()
        });
        assert_eq!(heard(&mut sheet), (Ok("bpm 121\n".to_string()), None));
        assert!(sheet.answered());
        assert!(Sheet::new(&path, "bpm 122\n", String::new(), None).is_err());
        assert_eq!((names(&dir), std::fs::read_to_string(&path).unwrap()), (vec!["x.song".to_string()], "bpm 121\n".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Some disks count whole seconds, the way there can be long, and an editor may have a clock
    /// that is an hour ahead. What has just come seems no older for that.
    #[test]
    fn what_has_just_come_is_not_taken_for_older() {
        let at = |millis| UNIX_EPOCH + Duration::from_millis(millis);
        assert_eq!(stands(at(10_900), Duration::from_millis(300)), at(11_200));
        assert_eq!(stands(at(10_000), Duration::from_millis(300)), at(10_300) + TICK);

        let dir = std::env::temp_dir().join(format!("patina-ahead-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.song");
        std::fs::write(&path, "bpm 120\n").unwrap();
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        let began = Instant::now();
        assert_eq!(sheet.write("bpm 121\n", String::new()), Ok(true));
        std::fs::write(&path, "bpm 122\n").unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(3600)).unwrap();
        drop(file);
        assert_eq!(heard(&mut sheet), (Ok("bpm 122\n".to_string()), None));
        assert!(sheet.when() <= sheet.came() + began.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The file has come back, and somebody saves over it before anyone has read it. What
    /// stood there is found all the same.
    #[test]
    fn what_came_back_stays_until_it_is_read() {
        let dir = std::env::temp_dir().join(format!("patina-back-again-{}", std::process::id()));
        for is_whole in [true, false] {
            std::fs::create_dir_all(&dir).unwrap();
            let (path, had, new) = (dir.join("x.song"), "bpm 120\n", "bpm 121\n");
            let hashes = [had, new].map(|text| hash(text.as_bytes()));
            std::fs::write(named(&path, 1, hashes[0], hashes[1]), had).unwrap();
            std::fs::write(coming(&path, 1, new.as_bytes()), if is_whole { new } else { "bp" }).unwrap();
            let back = if is_whole { new } else { had };
            // (the first time as if this disk had been full just then)
            for _ in 0..2 {
                let _ = std::fs::remove_file(&path);
                bring_back(&path);
                assert_eq!(std::fs::read_to_string(&path).unwrap(), back);
                let wait = names(&dir).iter().filter(|name| name.ends_with(".tmp")).count();
                assert_eq!(wait, if is_whole { 1 } else { 2 });
            }
            std::fs::write(&path, "bpm 99\n").unwrap();
            let (mut sheet, _) = Sheet::open(&path).unwrap();
            sheet.inherit();
            assert_eq!(heard(&mut sheet).0, Ok(back.to_string()));
            assert_eq!(std::fs::read_to_string(sheet.set_aside().unwrap()).unwrap(), back);
            until_the_old_ones_go(&mut sheet);
            assert_eq!(names(&dir), ["x.before.song", "x.song"]);
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// Two want one name at the same moment: one gets it, and the other's file stays.
    #[test]
    fn a_name_goes_to_one_of_two() {
        let dir = std::env::temp_dir().join(format!("patina-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [to, one, two] = ["x.song", "one", "two"].map(|name| dir.join(name));
        for round in 0..200 {
            [&one, &two].into_iter().for_each(|file| std::fs::write(file, file.to_str().unwrap()).unwrap());
            let at_once = std::sync::Barrier::new(2);
            let get = |file: &Path| {
                at_once.wait();
                place(file, &to).map_err(|e| e.kind())
            };
            let [first, second] = std::thread::scope(|scope| {
                let first = scope.spawn(|| get(&one));
                let second = get(&two);
                [first.join().unwrap(), second]
            });
            assert!(first.is_ok() != second.is_ok(), "round {round}: {first:?} {second:?}");
            let left = if first.is_ok() { &two } else { &one };
            assert_eq!(first.and(second), Err(std::io::ErrorKind::AlreadyExists));
            let mut texts = [&to, left].map(|file| std::fs::read_to_string(file).unwrap());
            texts.sort();
            assert_eq!(texts, [&one, &two].map(|file| file.to_str().unwrap().to_string()));
            assert_eq!(names(&dir).len(), 2);
            [&to, left].into_iter().for_each(|file| std::fs::remove_file(file).unwrap());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Somebody has saved late where the file stood before, and somebody else at the same
    /// moment what can't be read. That stands there again, and until it's mended the late one
    /// is in no song's file. If we are gone by then, the next one still finds it.
    #[test]
    fn what_gives_way_to_what_cannot_be_read_stays() {
        let Some((dir, path)) = folder("odd", "bpm 120\n") else { return };
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        put(&mut sheet, "bpm 121\n");
        std::fs::write(&path, "bpm what\n").unwrap();
        put(&mut sheet, "bpm 122\n");
        let had = hash(b"bpm 121\n");
        assert_eq!(heard(&mut sheet), (Ok("bpm what\n".to_string()), Some(had)));
        assert!(sheet.put_back("bpm what\n"));
        let since = Instant::now();
        while since.elapsed() < STAYS + Duration::from_secs(1) {
            assert!(!sheet.look().is_some_and(|(_, stood)| stood.is_some()), "an old one says something new");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(sheet);

        let (mut next, text) = Sheet::open(&path).unwrap();
        next.inherit();
        assert_eq!((text.as_str(), heard(&mut next)), ("bpm what\n", (Ok("bpm 122\n".to_string()), Some(had))));
        until_the_old_ones_go(&mut next);
        assert_eq!(names(&dir), ["x.song"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// We are stopped between the two steps, as the song's file gets a new text, or as an
    /// unreadable one comes back. What lies there then is all that the next one has.
    #[test]
    fn who_is_stopped_between_the_two_steps_loses_nothing() {
        for comes_back in [false, true] {
            let Some((dir, path)) = folder("stopped", "bpm 120\n") else { return };
            let path = std::fs::canonicalize(path).unwrap();
            let (mut sheet, _) = Sheet::open(&path).unwrap();
            put(&mut sheet, "bpm 121\n");
            if comes_back {
                std::fs::write(&path, "bpm what\n").unwrap();
                put(&mut sheet, "bpm 122\n");
                assert_eq!(heard(&mut sheet).0, Ok("bpm what\n".to_string()));
            }
            HELD.lock().unwrap().push(path.clone());
            let left: Vec<_> = std::thread::scope(|scope| {
                let done = scope.spawn(|| match comes_back {
                    true => sheet.put_back("bpm what\n"),
                    false => sheet.write("bpm 122\n", String::new()) == Ok(true),
                });
                while path.exists() {
                    assert!(!done.is_finished(), "there was always a file");
                    std::thread::yield_now();
                }
                let read = |name: String| (std::fs::read(dir.join(&name)).unwrap(), name);
                let left = names(&dir).into_iter().map(read).collect();
                assert!(done.join().unwrap());
                left
            });
            HELD.lock().unwrap().retain(|held| *held != path);
            std::fs::remove_dir_all(&dir).unwrap();

            std::fs::create_dir_all(&dir).unwrap();
            left.iter().for_each(|(text, name)| std::fs::write(dir.join(name), text).unwrap());
            assert!(!path.exists(), "that wasn't between the two steps");
            bring_back(&path);
            assert_eq!(Sheet::open(&path).unwrap().1, "bpm 122\n");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// A file of somebody's own gives way just as an editor puts a new one there. What that
    /// one says is there afterwards, under one name or the other.
    #[test]
    fn what_comes_where_a_file_gives_way_stays() {
        let dir = std::env::temp_dir().join(format!("patina-away-{}", std::process::id()));
        for round in 0..300 {
            std::fs::create_dir_all(&dir).unwrap();
            let [path, new] = ["x.lark.song", "new"].map(|name| dir.join(name));
            (std::fs::write(&path, "old").unwrap(), std::fs::write(&new, "new").unwrap());
            let at_once = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    at_once.wait();
                    patiently(|| std::fs::rename(&new, &path)).unwrap();
                });
                at_once.wait();
                make_way(&path, 1, 2).unwrap();
            });
            let left: Vec<_> = names(&dir).iter().map(|name| std::fs::read_to_string(dir.join(name)).unwrap()).collect();
            assert!(left.iter().any(|text| text == "new"), "round {round}: {:?} {left:?}", names(&dir));
            // (some disks take a moment to let go of what has just been read)
            patiently(|| std::fs::remove_dir_all(&dir)).unwrap();
        }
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
        assert!(Sheet::new(&theirs, "ours", String::new(), None).is_err());
        assert!(Sheet::new(&path, "new", String::new(), None).is_ok());
        assert_eq!((read(&theirs).as_str(), read(&path).as_str()), ("theirs", "new"));
        assert_eq!(names(&dir), ["x.before-2.song", "x.before.song", "x.song"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// How editors save, and in how many steps: into the file, which is emptied first or
    /// cut to its length at the end (Notepad), a new one over it, the old one aside first
    /// (vim), or the two change places (programs on a Mac).
    const EDITORS: [(&str, usize); 5] =
        [("into it", 2), ("into it, then cut", 3), ("over it", 1), ("aside", 4), ("change places", 2)];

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
                ("into it, then cut", 0) => {
                    let open = || File::options().write(true).create(true).truncate(false).open(&song);
                    self.file = Some(patiently(open).unwrap());
                }
                ("into it, then cut", 1) => {
                    std::io::Write::write_all(self.file.as_mut().unwrap(), b"theirs\n").unwrap();
                }
                ("into it, then cut", _) => self.file.take().unwrap().set_len(7).unwrap(),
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
        let Some((dir, path)) = folder(&format!("order-{n}"), "old, and longer than theirs\n") else { return };
        std::fs::write(dir.join("theirs"), "theirs\n").unwrap();
        let (mut sheet, _) = Sheet::open(&path).unwrap();
        let editor = Rc::new(RefCell::new(Editor { how, dir: dir.clone(), file: None, done: 0 }));
        editor.borrow_mut().go_on(first);
        if let Some(then) = then {
            let editor = editor.clone();
            BETWEEN.set(Some(Box::new(move || editor.borrow_mut().go_on(then))));
        }
        // (if there is nothing or somebody was faster, ours has to wait for a look)
        let ours = sheet.write("ours\n", String::new());
        BETWEEN.take();
        editor.borrow_mut().go_on(steps);

        let order = format!("{how}: {first} steps, ours {ours:?}, {then:?}");
        let (mut said, since) = (Vec::new(), Instant::now());
        while said.is_empty() || sheet.has_old() {
            assert!(since.elapsed() < 5 * STAYS, "{order}: {said:?}");
            if let Some((text, _)) = sheet.look() {
                said.push(text);
                sheet.is_written();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(said, [Ok("theirs\n".to_string())], "{order}");
        let _ = std::fs::remove_file(dir.join("theirs"));
        assert_eq!(names(&dir), ["x.song"], "{order}");
        // (a network drive may still hold a file that somebody had open)
        let _ = std::fs::remove_dir_all(&dir);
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
        assert_eq!(orders.len(), 57);
        std::thread::scope(|all| {
            for (n, (how, steps, first, then)) in orders.into_iter().enumerate() {
                all.spawn(move || is_heard_once(n, how, steps, first, then));
            }
        });
    }

    /// An editor that writes for longer than anybody waits for an answer doesn't hear that
    /// nothing came of it.
    #[test]
    fn a_save_that_goes_on_has_not_come_to_nothing() {
        let Some((dir, path)) = folder("goes-on", "bpm 120\n") else { return };
        let (mut sheet, mut text) = Sheet::open(&path).unwrap();
        let since = Instant::now();
        while since.elapsed() < TICK + BLINK {
            text.push_str("# more\n");
            std::fs::write(&path, &text).unwrap();
            assert!(sheet.look().is_none() && !sheet.came_to_nothing());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(sheet.look(), Some((Ok(text), None)));
        assert!(sheet.answered());
        std::fs::remove_dir_all(dir).unwrap();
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
