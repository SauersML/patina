// A song's file that somebody else writes in too, with whatever they like.
//
// What somebody has saved is never written over: when a new text comes, the old file lies aside
// (aside.rs) and is looked at like the song's own, for whoever saved at that very moment, or had it
// open and writes there now, is heard as well. What had been read when, and whether a file may go,
// is in the journal (journal.rs) and not known here.

use super::journal::Stood;
use super::lines::hash;
use super::nanos;
use crate::aside::{self, end_of, Aside, Is, Places};
use crate::watch::stamp;
use std::io::{self, ErrorKind};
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
/// So long a file that lies aside is looked at, if nothing happens there. Whoever had it open
/// has written by then.
const STAYS: Duration = Duration::from_secs(2);

type Stamp = Option<(SystemTime, u64)>;

pub(super) struct Sheet {
    path: PathBuf,
    places: Places,
    seen: Stamp,
    since: Instant,
    sure: bool,
    /// The last look found another file than the one before.
    moved: bool,
    /// Since when somebody has saved here and doesn't know yet what came of it.
    saved: Option<Instant>,
    /// It is empty, and nobody has been told yet.
    blank: bool,
    /// What it said last, whoever wrote it. None: what it says is news, whatever it is.
    says: Option<String>,
    /// It's no text, and `look` has said so.
    odd: bool,
    /// What lies aside.
    old: Vec<Old>,
    /// The marks of all who have put something there, as far as the journal knows.
    marks: Vec<String>,
    /// The file has given its place to none.
    gone: bool,
    /// Since when nothing can be written there.
    stuck: Option<Instant>,
    /// A text that can't be read was put back in its place: what was written there last lies aside
    /// now, and the song isn't in its file until it's written there again.
    lost: bool,
}

struct Old {
    aside: Aside,
    seen: Stamp,
    /// Since when nothing has happened there.
    since: Instant,
    /// It says something else, or may. Once two looks find the same file it's read.
    news: bool,
    still: bool,
    /// What has been read there last.
    read: Option<Stood>,
}

/// What somebody has saved.
pub(super) struct Found {
    pub text: Result<String, String>,
    pub stood: Stood,
    /// Where, if not in the file itself.
    pub aside: Option<Aside>,
}

/// A new text has come: the number that the old file has now, and when the new one was seen there.
pub(super) struct Put {
    pub number: u64,
    pub stood: Stood,
    pub seen: u64,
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

/// (A power cut leaves zeros where a text was to come.)
fn as_text(says: Vec<u8>) -> Result<String, String> {
    String::from_utf8(says).ok().filter(|text| !text.contains('\0')).ok_or_else(|| "this is no text".to_string())
}

/// What lies there under a name that everybody sees, `x.before.song`: somebody's save that couldn't
/// come in.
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

/// A file gets the first such name that is free.
pub(super) fn put_away(from: &Path, path: &Path) -> Result<PathBuf, String> {
    let mut n = 1;
    loop {
        let to = path.with_extension(if n == 1 { "before.song".to_string() } else { format!("before-{n}.song") });
        match aside::place(from, &to) {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(format!("{}: {e}", from.display())),
        }
    }
}

impl Sheet {
    /// The file, if there is one, and all that lies beside it and has one of these marks. Nothing
    /// of that has been read yet.
    pub fn open(path: &Path, marks: Vec<String>) -> Self {
        let mut sheet = Self {
            path: path.to_path_buf(),
            places: Places::new(),
            seen: None,
            since: Instant::now(),
            sure: false,
            moved: false,
            saved: None,
            blank: false,
            says: None,
            odd: false,
            old: Vec::new(),
            marks,
            gone: false,
            stuck: None,
            lost: false,
        };
        // (what never came is in the journal, so nobody needs it)
        aside::clear(&end_of(path), |aside| aside.is == Is::Coming && sheet.is_ours(&aside.mark));
        sheet.list();
        sheet.marks.push(sheet.places.mark().to_string());
        sheet
    }

    pub fn mark(&self) -> &str {
        self.places.mark()
    }

    fn is_ours(&self, mark: &str) -> bool {
        self.marks.iter().any(|ours| ours == mark)
    }

    /// Is there something beside the file that wasn't there before? (A network drive may move the
    /// file there long after the program that wanted that was killed.)
    fn list(&mut self) -> bool {
        let is_new =
            |aside: &Aside| aside.is != Is::Coming && !self.old.iter().any(|old| old.aside.path == aside.path);
        let new = |aside| Old { aside, seen: None, since: Instant::now(), news: true, still: false, read: None };
        let all = aside::beside(&end_of(&self.path)).into_iter().filter(|aside| self.is_ours(&aside.mark));
        let all: Vec<_> = all.filter(is_new).map(new).collect();
        let any = !all.is_empty();
        self.old.extend(all);
        any
    }

    /// Those of ours that everybody sees, and those that somebody else's Patina has put there, on
    /// another computer for example.
    pub fn others(&self) -> [Vec<PathBuf>; 2] {
        let all = aside::beside(&end_of(&self.path)).into_iter().filter(|aside| aside.is != Is::Coming);
        let (ours, theirs): (Vec<_>, Vec<_>) = all.partition(|aside| self.is_ours(&aside.mark));
        let seen = ours.into_iter().filter(|aside| aside.is == Is::Seen);
        [seen.collect(), theirs].map(|all: Vec<Aside>| all.into_iter().map(|aside| aside.path).collect())
    }

    /// What the file says right now, for whoever has only just got it. None: there is none.
    pub fn first(&mut self) -> Option<Found> {
        let read = || {
            let seen = stamp(&self.path.to_string_lossy()).ok_or(ErrorKind::NotFound)?;
            let says = std::fs::read(&self.path)?;
            let is_still = stamp(&self.path.to_string_lossy()) == Some(seen);
            if is_still { Ok((seen, says)) } else { Err(ErrorKind::WouldBlock.into()) }
        };
        let (seen, says) = match patiently(read) {
            Ok(there) => there,
            Err(e) if e.kind() == ErrorKind::NotFound => return None,
            Err(e) => {
                let stood = Stood { is: 0, when: 0 };
                return Some(Found { text: Err(e.to_string()), stood, aside: None });
            }
        };
        (self.seen, self.since) = (Some(seen), Instant::now());
        let stood = Stood { is: hash(&says), when: nanos(seen.0) };
        let text = as_text(says);
        (self.says, self.odd) = (text.as_ref().ok().cloned(), text.is_err());
        Some(Found { text, stood, aside: None })
    }

    /// All that lies aside and can be read by now, the oldest first.
    pub fn all_old(&mut self) -> Vec<Found> {
        self.old.iter_mut().for_each(|old| (old.seen, old.still) = (stamp(&old.aside.path.to_string_lossy()), true));
        std::iter::from_fn(|| self.look_aside()).collect()
    }

    /// The one that lies aside and said this when it was read last.
    pub fn that_said(&self, stood: Stood) -> Option<Aside> {
        self.old.iter().find(|old| old.read == Some(stood)).map(|old| old.aside.clone())
    }

    /// What it says is news, though it has been read.
    pub fn unread(&mut self) {
        (self.says, self.odd, self.sure) = (None, false, false);
    }

    /// Nobody needs the file any more, so it gives its place to none. Who has it open can
    /// still write for a moment, and `look` says so. False: it stays.
    pub fn go(&mut self) -> bool {
        let Ok(there) = self.places.away(&self.path) else { return false };
        self.lies(there);
        self.gone = true;
        true
    }

    /// The file gave its place to none, but somebody still writes there. So it stands
    /// there again.
    pub fn come_back(&mut self) {
        if let Some(last) = self.old.pop().filter(|_| self.gone) {
            let _ = aside::place(&last.aside.path, &self.path);
        }
    }

    /// Was there no file at the last look?
    pub fn is_missing(&self) -> bool {
        self.seen.is_none()
    }

    pub fn is_gone(&self) -> bool {
        self.gone
    }

    /// The file has been read here, and it isn't there now: somebody has taken it away.
    pub fn is_away(&self) -> bool {
        (self.says.is_some() || self.odd) && !self.gone && !end_of(&self.path).exists()
    }

    /// Does something still lie aside? It goes once it has been read for the last time.
    pub fn has_old(&self) -> bool {
        !self.old.is_empty()
    }

    /// Has somebody written something that `look` hasn't said yet?
    pub fn is_unclear(&self) -> bool {
        self.moved || self.has_before()
    }

    pub fn has_before(&self) -> bool {
        self.old.iter().any(|old| old.news)
    }

    /// Is a text that can't be read back in the file's place, and the song not written there since?
    pub fn is_put_back(&self) -> bool {
        self.lost
    }

    /// Has it been emptied, and may that only be the beginning of a save?
    pub fn is_blank(&self) -> bool {
        self.blank
    }

    /// Somebody has saved here, and a while later nothing new was found: it was gone
    /// before it could be read, or it says what is known. (An editor may take longer to write.)
    pub fn came_to_nothing(&self) -> bool {
        let goes_on = self.blank || self.is_unclear();
        !goes_on && self.saved.is_some_and(|since| since.elapsed() > TICK)
    }

    /// Whoever has saved here is told now what came of it. False: nobody has.
    pub fn answered(&mut self) -> bool {
        self.saved.take().is_some()
    }

    /// This can't go into the song. It gets a name that everybody sees.
    pub fn set_aside(&mut self, aside: &Aside) -> Result<PathBuf, String> {
        // (if somebody has it for themselves it's found again)
        let to = put_away(&aside.path, &end_of(&self.path)).inspect_err(|_| {
            self.old.iter_mut().filter(|old| old.aside == *aside).for_each(|old| (old.news, old.read) = (true, None));
        })?;
        self.old.retain(|old| old.aside != *aside);
        Ok(to)
    }

    /// What somebody has written, once two looks in a row find the same file: what was written
    /// first comes first, and what lies aside before what stands there.
    pub fn look(&mut self) -> Option<Found> {
        for old in &mut self.old {
            let seen = stamp(&old.aside.path.to_string_lossy());
            old.still = seen == old.seen;
            if !old.still {
                if old.seen.is_some() && seen.is_some() {
                    self.saved.get_or_insert_with(Instant::now);
                }
                (old.seen, old.since, old.news) = (seen, Instant::now(), true);
            }
        }
        self.look_aside().or_else(|| self.look_here())
    }

    fn look_aside(&mut self) -> Option<Found> {
        let mut ready: Vec<usize> = (0..self.old.len()).filter(|i| self.old[*i].news && self.old[*i].still).collect();
        ready.sort_by_key(|i| self.old[*i].seen);
        for i in ready {
            let old = &mut self.old[i];
            let says = std::fs::read(&old.aside.path);
            if says.as_ref().is_err_and(|e| e.kind() == ErrorKind::NotFound) {
                old.news = false;
                continue;
            }
            let stood = Stood {
                is: says.as_ref().map_or(0, |text| hash(text)),
                when: old.seen.map_or(0, |(when, _)| nanos(when)),
            };
            if old.read == Some(stood) {
                old.news = false;
                continue;
            }
            // (one that is empty has only just been opened to be written, and one that is no
            // text may be half written)
            let (text, late) = match says.map(as_text) {
                Ok(Ok(text)) if !text.trim().is_empty() => (Ok(text), Duration::ZERO),
                Ok(Ok(text)) => (Ok(text), STAYS),
                Ok(Err(why)) => (Err(why), BLINK),
                Err(e) => (Err(e.to_string()), STAYS),
            };
            if old.since.elapsed() < late {
                continue;
            }
            (old.read, old.since, old.news) = (Some(stood), Instant::now(), false);
            return Some(Found { text, stood, aside: Some(old.aside.clone()) });
        }
        None
    }

    fn look_here(&mut self) -> Option<Found> {
        if self.gone || self.has_before() {
            return None;
        }
        let seen = stamp(&self.path.to_string_lossy());
        self.moved = seen != self.seen;
        if seen.is_none() && self.list() {
            // (so it's known that there was none)
            self.seen = None;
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
        // (an editor may be putting a new file in its place just now. What was read counts only if it's the
        // file that this look found: one that has only just come, or another one by now, is read once two
        // looks agree on it)
        let says = std::fs::read(&self.path).ok()?;
        let Some((when, _)) = seen.filter(|_| stamp(&self.path.to_string_lossy()) == seen) else {
            self.sure = false;
            return None;
        };
        let stood = Stood { is: hash(&says), when: nanos(when) };
        let text = match as_text(says) {
            Ok(text) => text,
            Err(why) => {
                let is_told = std::mem::replace(&mut self.odd, true);
                self.says = None;
                return (!is_told).then_some(Found { text: Err(why), stood, aside: None });
            }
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
        Some(Found { text: Ok(text), stood, aside: None })
    }

    /// Put this text there. None: somebody else has just written, or the file isn't there for an
    /// instant, so look first.
    pub fn write(&mut self, text: &str) -> Result<Option<Put>, String> {
        // (or what it says is news that nobody has read yet)
        if self.says.is_none() && !self.odd && !self.sure && self.seen.is_some() {
            return Ok(None);
        }
        let path = end_of(&self.path);
        let (old, done) = self.places.put(&path, text.as_bytes());
        old.into_iter().for_each(|old| self.lies(old));
        self.sure = false;
        match done {
            Ok(when) => {
                (self.stuck, self.lost) = (None, false);
                let stood = Stood { is: hash(text.as_bytes()), when: nanos(when) };
                // (if another one stands there by now that's news)
                (self.seen, self.since, self.says) =
                    (Some((when, text.len() as u64)), Instant::now(), Some(text.to_string()));
                Ok(Some(Put { number: self.places.number(), stood, seen: self.now() }))
            }
            Err(e) if [ErrorKind::AlreadyExists, ErrorKind::NotFound].contains(&e.kind()) => Ok(None),
            Err(_) if self.stuck.get_or_insert_with(Instant::now).elapsed() < BLINK => Ok(None),
            Err(e) => Err(format!("{}: {e}", self.path.display())),
        }
    }

    /// The song's file as it was read last, and the moment now, if it says just this.
    pub fn stands(&mut self, text: &str) -> Option<(Stood, u64)> {
        let (when, _) = self.seen.filter(|_| self.says.as_deref() == Some(text))?;
        Some((Stood { is: hash(text.as_bytes()), when: nanos(when) }, self.now()))
    }

    /// This lies aside from now on, and may say something that nobody has read.
    fn lies(&mut self, path: PathBuf) {
        let (mark, number) = (self.places.mark().to_string(), self.places.number());
        let is = if path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(".was")) {
            Is::Old
        } else {
            Is::Seen
        };
        let read = self.says.as_ref().zip(self.seen);
        let read = read.map(|(says, (when, _))| Stood { is: hash(says.as_bytes()), when: nanos(when) });
        let aside = Aside { mark, number, is, path };
        self.old.push(Old { aside, seen: None, since: Instant::now(), news: true, still: false, read });
    }

    /// What lies aside can't be read as a song. So it has to stand there again, for its writer to
    /// mend. False: somebody has written since.
    pub fn put_back(&mut self, aside: &Aside) -> bool {
        let (old, done) = self.places.put_back(&aside.path, &end_of(&self.path));
        old.into_iter().for_each(|old| self.lies(old));
        self.sure = false;
        let is_back = done.is_ok();
        if is_back {
            self.old.retain(|old| old.aside != *aside);
            self.lost = true;
            self.unread();
            self.saved.get_or_insert(self.since);
        }
        is_back
    }

    /// The time, by the clock of this disk: later than all that has been written there. (One that
    /// counts whole seconds rounds them down.)
    pub fn now(&mut self) -> u64 {
        let now = self.places.now(&end_of(&self.path)).unwrap_or_else(|_| SystemTime::now());
        let is_coarse = now.duration_since(UNIX_EPOCH).is_ok_and(|since| since.subsec_nanos() == 0);
        nanos(now + if is_coarse { TICK } else { Duration::ZERO })
    }

    /// Those go that have been quiet for a while and of which this says that they may. (Looked at
    /// once more, for some disks are late to say that a file has changed.)
    pub fn clear(&mut self, may_go: impl Fn(&Aside, Stood) -> bool) {
        // (what lies aside may be all that is left of the song)
        if !self.gone && !self.path.exists() {
            return;
        }
        let stays = |old: &mut Old| {
            if old.news || old.since.elapsed() < STAYS {
                return true;
            }
            let Ok(says) = std::fs::read(&old.aside.path) else { return old.aside.path.exists() };
            let Some(read) = old.read.filter(|read| read.is == hash(&says)) else {
                (old.news, old.read) = (true, None);
                return true;
            };
            !may_go(&old.aside, read) || !aside::remove(&old.aside.path)
        };
        self.old.retain_mut(stays);
    }
}

#[cfg(test)]
mod tests;
