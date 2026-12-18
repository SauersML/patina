// What happened to a song's file, line after line, for whoever has the file next.
//
// The file alone says what the song is, and not what somebody had read when they saved it, who
// wrote what, or who hasn't heard of it yet. So everything that a program needs to go on where
// another one was stopped is a line here, and it's on the disk before anything follows from it:
//
//   song "bpm 120\ntrack bass\nC4:1 D4\n"
//   by k3f9a7
//   edit 1 lark.9q2a1/1 | start@19 "C4" => "E4"
//   came 2 1 9f3c2a11d0e45b67 1766031532000000000 1766031534000000000
//   read k3f9a7-1 4be1c07733a2d901 1766031540000000000 of 2: edit 2 otter.k3x91/1 | ...
//   told lark 3
//   bye
//
// The song begins with a text, and what was changed in it follows in the order in which it came,
// as lines.rs says it. `by`: a program starts, and this is the mark of the files that it moves
// aside (aside.rs). `came`: the text after so many changes, the one with this number there, was
// seen in the file; its hash, the file's own time, and when it was seen. `read`: somebody has saved
// this, it was made from the text after so many changes, and that came of it. One line, so the save
// is here with its change or not at all. `told`: this one's program has shown everything up to
// there. `bye`: everybody has left, and the file says the last text.
//
// A line begins with a line break and its own hash, so half of one spoils none that comes later,
// and one that doesn't fit counts for nothing. It lies where programs keep their own data, and not
// beside the song: it says what was deleted too. It goes on from one day to the next, and begins anew
// only when it has become so long that nobody would want to wait for it.

use super::lines::{hash, is_edit, Words};
use super::past::Knew;
use super::{Refused, Song, Took, LATER};
use crate::aside::{did, end_of, flush_names, Aside};
use crate::hand::Splice;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How it is said that nothing can be written here.
pub(super) const UNWRITTEN: &str = "can't be written down";
/// So long somebody may still have a journal who was killed or is just leaving.
const LEAVES: Duration = Duration::from_millis(500);

/// So many changes are read in less than two seconds. With more a journal begins anew once everybody
/// has left.
pub(super) const MANY: usize = 10_000;
/// Whoever hasn't come for so long, in nanoseconds, isn't waited for.
const AWAY: u64 = 90 * 24 * 3600 * 1_000_000_000;

/// A text that stood in a file: its hash, and when it was written as the disk says, in
/// nanoseconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Stood {
    pub is: u64,
    pub when: u64,
}

/// Somebody has saved this.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Read {
    /// Where the file is that says it: aside, with this mark and number, or in its place.
    pub aside: Option<(String, u64)>,
    pub stood: Stood,
    /// What it was made from, or what the song said if that was another one.
    pub knew: Knew,
    pub other: bool,
    /// Not all of it was taken, and that was said. Saved once more it's meant.
    pub once: bool,
    /// The change that came of it, as lines.rs says it.
    pub made: Option<String>,
    /// All that it says, if that isn't what it was made from with this change.
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Line {
    /// The text the song begins with, or a change in it.
    Said(String),
    By(String),
    Read(Read),
    /// The text after so many changes, the one with this `number` there, and when it was seen.
    Came {
        version: usize,
        number: u64,
        stood: Stood,
        seen: u64,
    },
    Told {
        who: String,
        version: usize,
    },
    Bye,
}

impl Line {
    fn say(&self) -> String {
        match self {
            Line::Said(line) => line.clone(),
            Line::By(mark) => format!("by {mark}"),
            Line::Read(read) => {
                let place =
                    read.aside.as_ref().map_or("here".to_string(), |(mark, number)| format!("{mark}-{number}"));
                let mut says = format!("read {place} {:016x} {} of {}", read.stood.is, read.stood.when, read.knew.0);
                read.knew.1.iter().for_each(|edit| says += &format!("+{edit}"));
                says += if read.other { " anew" } else { "" };
                says += if read.once { " once" } else { "" };
                read.text.iter().for_each(|text| says += &format!(" says {text:?}"));
                read.made.iter().for_each(|made| says += &format!(": {made}"));
                says
            }
            Line::Came { version, number, stood, seen } => {
                format!("came {version} {number} {:016x} {} {seen}", stood.is, stood.when)
            }
            Line::Told { who, version } => format!("told {who} {version}"),
            Line::Bye => "bye".to_string(),
        }
    }

    fn read(line: &str) -> Option<Self> {
        if is_edit(line) || line.starts_with("song ") {
            return Some(Line::Said(line.to_string()));
        }
        let mut words = Words(line);
        let line = match words.word()? {
            "by" => Line::By(words.word()?.to_string()),
            "came" => Line::Came {
                version: words.word()?.parse().ok()?,
                number: words.word()?.parse().ok()?,
                stood: stood(&mut words)?,
                seen: words.word()?.parse().ok()?,
            },
            "told" => Line::Told { who: words.word()?.to_string(), version: words.word()?.parse().ok()? },
            "bye" => Line::Bye,
            "read" => return read(words).map(Line::Read),
            _ => return None,
        };
        words.word().is_none().then_some(line)
    }
}

fn stood(words: &mut Words) -> Option<Stood> {
    Some(Stood { is: u64::from_str_radix(words.word()?, 16).ok()?, when: words.word()?.parse().ok()? })
}

/// What comes after `read`.
fn read(mut words: Words) -> Option<Read> {
    let aside = match words.word()? {
        "here" => None,
        place => {
            place.split_once('-').and_then(|(mark, number)| Some(Some((mark.to_string(), number.parse().ok()?))))?
        }
    };
    let stood = stood(&mut words)?;
    (words.word()? == "of").then_some(())?;
    let digits = words.0.trim_start_matches(' ');
    let (knew, rest) = digits.split_at(digits.find([' ', ':']).unwrap_or(digits.len()));
    let mut knew = knew.split('+').map(|n| n.parse::<usize>().ok());
    let knew = (knew.next()??, knew.collect::<Option<Vec<_>>>()?);
    let word = |rest: &mut &str, word| rest.strip_prefix(word).map(|more| *rest = more).is_some();
    let mut rest = rest;
    let (other, once) = (word(&mut rest, " anew"), word(&mut rest, " once"));
    let mut words = Words(rest);
    let text = match words.0.strip_prefix(" says ") {
        Some(rest) => {
            words = Words(rest);
            Some(words.quoted()?)
        }
        None => None,
    };
    let made = match words.0 {
        "" => None,
        rest => Some(rest.strip_prefix(": ").filter(|made| is_edit(made))?.to_string()),
    };
    Some(Read { aside, stood, knew, other, once, made, text })
}

/// So many changes the song's file has to have before the one may go in which this was saved.
fn needs(took: &Took) -> usize {
    took.made.map_or(took.knew.0, |made| made + 1)
}

/// What a journal says beside the song.
#[derive(Default)]
pub(super) struct Known {
    /// How many changes of the song it had when it was read.
    pub version: usize,
    /// The marks of all who have had this file.
    pub marks: Vec<String>,
    /// The files whose text is in it, and how many changes have to be in the song's file before
    /// that one may go.
    pub files: HashMap<Stood, usize>,
    /// What was seen in the file last: after how many changes, and when.
    pub last: Option<(usize, Stood, u64)>,
    /// Everybody had left.
    pub is_over: bool,
}

impl Known {
    /// Which of all new texts is the one with this number, by a program with this mark?
    pub fn put(&self, mark: &str, number: u64) -> Option<u64> {
        let which = self.marks.iter().position(|known| known == mark)? as u64;
        Some((which << 32) + number)
    }

    /// This line is in the journal now, and that follows from it for the song too.
    fn hear(&mut self, line: Line, song: &mut Song) -> Result<(), Refused> {
        self.is_over = line == Line::Bye;
        match line {
            Line::Said(line) if song.edits.is_empty() => {
                let text = line.strip_prefix("song ").and_then(|text| Words(text).quoted()).ok_or(Refused::NoSong)?;
                song.begin(&text)?;
            }
            Line::Said(line) => drop(song.recall(&line)?),
            Line::By(mark) => {
                self.marks.push(mark);
                song.put = (self.marks.len() as u64 - 1) << 32;
            }
            Line::Read(read) => {
                let made = read.made.map(|line| song.recall(&line)).transpose()?;
                let aside = read.aside.and_then(|(mark, number)| self.put(&mark, number));
                let took = Took { knew: read.knew, made, other: read.other, once: read.once };
                self.files.insert(read.stood, needs(&took));
                song.takes_in(read.text.as_deref(), read.stood.is, &took, read.stood.when, aside);
            }
            Line::Came { version, number, stood, seen } => {
                song.put = self.marks.last().and_then(|mark| self.put(mark, number)).ok_or(Refused::Unclear)?;
                self.files.insert(stood, 0);
                self.last = Some((version, stood, seen));
                song.has_come(version, None, seen);
            }
            Line::Told { who, version } => drop(song.told.insert(who, version)),
            Line::Bye => {}
        }
        Ok(())
    }
}

impl Song {
    /// The song as the program knew it that wrote this, for `me`. None: nothing is there, or it's
    /// from another version of Patina and says something else to us.
    pub(super) fn recalled(me: &str, lines: Vec<Line>) -> Option<(Self, Known)> {
        let (mut song, mut known) = (Self::join(me), Known::default());
        lines.into_iter().try_for_each(|line| known.hear(line, &mut song)).ok()?;
        if song.edits.is_empty() {
            return None;
        }
        song.settle();
        let is_it = |(version, stood, _): &(usize, Stood, u64)| {
            hash(song.text_in(*version).as_bytes()) == stood.is
        };
        known.last.as_ref().is_none_or(is_it).then_some(())?;
        known.version = song.edits.len();
        Some((song, known))
    }

    /// Hasn't somebody been told yet that a line of theirs went?
    fn has_to_tell(&self, now: u64) -> bool {
        self.told.iter().any(|(who, version)| {
            let is_here = self.past.when(*version).is_some_and(|when| when.saturating_add(AWAY) > now);
            is_here && !self.went_for(who, &((*version).max(1)..self.edits.len()).collect::<Vec<_>>()).is_empty()
        })
    }

    /// The same text, and who wrote what in it, without all that was there before.
    fn without_its_past(&self) -> Option<Self> {
        let written = self.written();
        let mut names: Vec<&String> = written.iter().map(|(_, who)| who).collect();
        names.sort();
        names.dedup();
        let mut new = Self::join(&self.me);
        let (mut base, mut end) = (String::new(), 0);
        for (at, _) in &written {
            base += &self.text[end..at.start];
            end = at.end;
        }
        new.begin(&(base + &self.text[end..])).ok()?;
        for (n, name) in names.iter().enumerate() {
            let (mut splices, mut missing) = (Vec::<Splice>::new(), 0);
            for (at, who) in written.iter().filter(|(_, who)| names[n..].contains(&who)) {
                let (place, says) = (at.start - missing, &self.text[at.clone()]);
                missing += says.len();
                match splices.last_mut().filter(|last| last.at == place) {
                    _ if who != *name => {}
                    Some(last) => last.new += says,
                    None => splices.push(Splice { at: place, old: String::new(), new: says.to_string() }),
                }
            }
            new.me.clone_from(name);
            new.edit(new.version(), &splices).ok()?;
        }
        new.me.clone_from(&self.me);
        new.count_all();
        (new.text == self.text).then_some(new)
    }

    /// The first line of a journal, and all changes since. (Then those from that number on.)
    pub(super) fn said_since(&self, edit: usize) -> Vec<Line> {
        let first = self.edits.first().filter(|_| edit == 0).map(|start| format!("song {:?}", start.brings));
        let rest = self.edits.iter().skip(edit.max(1)).map(|edit| self.line(edit));
        first.into_iter().chain(rest).map(Line::Said).collect()
    }
}

/// What is written down as long as a file is ours, and what was. Each of these only says what has to
/// be written, and `flush` does it.
#[derive(Default)]
pub(super) struct Book {
    journal: Option<Journal>,
    /// Why nothing can be written down.
    pub why: Option<String>,
    pub known: Known,
    /// So many changes of the song are in it, and these had no count then.
    written: usize,
    unsent: Vec<usize>,
    /// And so much has been shown to each.
    told: BTreeMap<String, usize>,
}

impl Book {
    /// The journal of this file, and the song as `me` knows it from there.
    pub fn open(me: &str, file: &Path) -> (Song, Self) {
        let mut book = Self::default();
        let since = Instant::now();
        let opened = loop {
            match Journal::open(file) {
                // (whoever was killed or is just leaving still has it for an instant)
                Err(e) if e.kind() == ErrorKind::WouldBlock && since.elapsed() < LEAVES => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                done => break done,
            }
        };
        let (journal, lines) = match opened {
            Ok(opened) => opened,
            Err(e) => {
                let is_taken = e.kind() == ErrorKind::WouldBlock;
                let why = if is_taken { "another program has the journal open".to_string() } else { e.to_string() };
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                book.why = Some(format!("what is done to {name} {UNWRITTEN}: {why}"));
                return (Song::join(me), book);
            }
        };
        let is_new = lines.is_empty();
        book.journal = Some(journal);
        let Some((mut song, known)) = Song::recalled(me, lines) else {
            return if is_new { (Song::join(me), book) } else { book.anew(me) };
        };
        (book.known, book.written, book.told) = (known, song.edits.len(), song.told.clone());
        // (nobody has heard these, and whoever made them is gone)
        let counted: Vec<_> = song.count_all().into_iter().map(|i| Line::Said(song.line(&song.edits[i]))).collect();
        book.add(&counted);
        (song, book)
    }

    /// Everybody has another song. This one's journal gets another name, and a new one begins.
    pub fn anew(self, me: &str) -> (Song, Self) {
        let mut book = Self { why: self.why, ..Self::default() };
        match self.journal.map(Journal::set_aside).transpose() {
            Ok(journal) => book.journal = journal,
            Err(e) => book.why = Some(format!("what is done to the song {UNWRITTEN}: {e}")),
        }
        (Song::join(me), book)
    }

    /// Nothing was in it.
    pub fn is_new(&self) -> bool {
        self.known.version == 0
    }

    /// All that has been done is on the disk.
    pub fn is_whole(&self) -> bool {
        self.journal.as_ref().is_some_and(|journal| journal.late.is_empty()) && self.why.is_none()
    }

    /// A program with this mark has the file from now on.
    pub fn begin(&mut self, song: &mut Song, mark: &str) {
        self.record(song);
        self.known.marks.push(mark.to_string());
        self.known.is_over = false;
        song.put = self.known.put(mark, 0).unwrap_or(0);
        self.add(&[Line::By(mark.to_string())]);
    }

    /// All that has come into the song since.
    pub fn record(&mut self, song: &Song) {
        let mut new = song.said_since(self.written);
        let sent = |i: &usize| song.edits[*i].count < LATER;
        new.extend(self.unsent.iter().filter(|i| sent(i)).map(|i| Line::Said(song.line(&song.edits[*i]))));
        self.unsent.retain(|i| !sent(i));
        self.unsent.extend((self.written.max(1)..song.edits.len()).filter(|i| !sent(i)));
        self.written = song.edits.len();
        for (who, version) in song.told.iter().filter(|(who, version)| self.told.get(*who) != Some(*version)) {
            new.push(Line::Told { who: who.clone(), version: *version });
        }
        if self.told != song.told {
            self.told.clone_from(&song.told);
        }
        self.add(&new);
    }

    /// Somebody has saved this, and that came of it.
    pub fn read(&mut self, song: &Song, stood: Stood, aside: Option<&Aside>, took: &Took, text: &str) {
        let (version, mut also) = took.knew.clone();
        also.extend(took.made);
        let is_it = took.made.is_none() || song.page_in(version, &also).text(&song.edits) == text;
        let read = Read {
            aside: aside.map(|aside| (aside.mark.clone(), aside.number)),
            stood,
            knew: took.knew.clone(),
            other: took.other,
            once: took.once,
            made: took.made.map(|made| song.line(&song.edits[made])),
            text: (!is_it).then(|| text.to_string()),
        };
        self.unsent.extend(took.made.filter(|made| song.edits[*made].count == LATER));
        self.written = song.edits.len();
        self.known.files.insert(stood, needs(took));
        self.add(&[Line::Read(read)]);
    }

    /// The song stands in the file as it was after so many changes.
    pub fn came(&mut self, song: &Song, version: usize, stood: Stood, seen: u64) {
        self.known.files.insert(stood, 0);
        self.known.last = Some((version, stood, seen));
        self.add(&[Line::Came { version, number: song.put & u64::from(u32::MAX), stood, seen }]);
    }

    /// Everybody has left.
    pub fn end(&mut self) {
        self.known.is_over = true;
        self.add(&[Line::Bye]);
    }

    /// After that, if it has more changes than this, it only says what the song is and who wrote what.
    /// (If that doesn't work it stays as it is.)
    pub fn shorten(&mut self, song: &Song, most: usize) {
        let (Some(journal), Some((_, stood, seen))) = (&mut self.journal, self.known.last) else { return };
        if song.edits.len() <= most || !journal.late.is_empty() || song.has_to_tell(seen) {
            return;
        }
        let (Some(new), Some(mark)) = (song.without_its_past(), self.known.marks.last()) else { return };
        let (version, number) = (new.edits.len(), song.put & u64::from(u32::MAX));
        let mut says = new.said_since(0);
        says.extend([Line::By(mark.clone()), Line::Came { version, number, stood, seen }]);
        says.extend(song.told.keys().map(|who| Line::Told { who: who.clone(), version }));
        says.push(Line::Bye);
        let _ = journal.begin_anew(&says);
    }

    fn add(&mut self, lines: &[Line]) {
        self.journal.iter_mut().for_each(|journal| journal.late += &whole(lines));
    }

    /// Is there anything that isn't on the disk yet?
    pub fn is_late(&self) -> bool {
        self.journal.as_ref().is_some_and(|journal| !journal.late.is_empty())
    }

    /// Now it is, or `why` says why not. Then it's tried again the next time.
    pub fn flush(&mut self) {
        let Some(journal) = &mut self.journal else { return };
        let says = |e: io::Error| format!("what is done to the song {UNWRITTEN}: {}: {e}", journal.path.display());
        self.why = journal.add(&[]).map_err(says).err();
    }

    /// Is this file's text in here?
    pub fn knows(&self, stood: &Stood) -> bool {
        self.known.files.contains_key(stood)
    }

    /// And has the song's file all that it brought? Not if that needs more than the first `most`
    /// changes.
    pub fn has(&self, stood: &Stood, most: usize) -> bool {
        let last = self.known.last.as_ref().map_or(0, |(version, ..)| *version);
        self.known.files.get(stood).is_some_and(|needs| *needs <= last.min(most))
    }

    /// Of those that made way for a new text, which one was the last?
    pub fn last_of(&self, all: &[Aside]) -> Option<usize> {
        let put = |i: &usize| self.known.put(&all[*i].mark, all[*i].number);
        (0..all.len()).filter(|i| put(i).is_some()).max_by_key(put)
    }
}

pub(super) struct Journal {
    path: PathBuf,
    file: File,
    /// Nobody else writes here as long as this is open, and whoever is killed lets go.
    _held: File,
    /// What couldn't be written yet. It comes before anything else.
    late: String,
}

/// Where Patina keeps what it needs itself: `PATINA_STATE`, or where the system wants that.
fn folder() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("patina-state-{}", std::process::id())));
    }
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("PATINA_STATE").or_else(|| {
        Some(if cfg!(target_os = "macos") {
            std::env::home_dir()?.join("Library/Application Support/Patina")
        } else if cfg!(windows) {
            var("LOCALAPPDATA")?.join("Patina")
        } else {
            var("XDG_STATE_HOME").or_else(|| Some(std::env::home_dir()?.join(".local/state")))?.join("patina")
        })
    })
}

/// Where the journal of this file is, also if nothing is there yet.
pub fn of(file: &Path) -> Option<PathBuf> {
    let file = end_of(file);
    let folder_of = file.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let file = fs::canonicalize(folder_of).ok()?.join(file.file_name()?);
    Some(folder()?.join("songs").join(format!("{:016x}.patina-journal", hash(file.as_os_str().as_encoded_bytes()))))
}

/// The lines that fit, in order. One that is there twice was only written again.
fn lines(all: &[u8]) -> Vec<Line> {
    let mut had = HashSet::new();
    let fits = |line: &[u8]| {
        let (is, says) = std::str::from_utf8(line).ok()?.split_once(' ')?;
        let is = u64::from_str_radix(is, 16).ok().filter(|_| is.len() == 16)?;
        (is == hash(says.as_bytes()) && (says == "bye" || had.insert(is))).then(|| Line::read(says))?
    };
    all.split(|byte| *byte == b'\n').filter_map(fits).collect()
}

/// Only this user can read it.
fn options() -> fs::OpenOptions {
    let mut options = File::options();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn whole(lines: &[Line]) -> String {
    let whole = |line: &Line| {
        let says = line.say();
        format!("\n{:016x} {says}", hash(says.as_bytes()))
    };
    lines.iter().map(whole).collect()
}

impl Journal {
    /// The journal of this file, and what it says so far. `WouldBlock`: another program has it.
    pub fn open(file: &Path) -> io::Result<(Self, Vec<Line>)> {
        let path = of(file).ok_or_else(|| io::Error::new(ErrorKind::NotFound, "there is no folder for it"))?;
        Self::at(path)
    }

    fn at(path: PathBuf) -> io::Result<(Self, Vec<Line>)> {
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        let held = options().open(path.with_extension("patina-lock"))?;
        held.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => ErrorKind::WouldBlock.into(),
            TryLockError::Error(e) => e,
        })?;
        let file = options().open(&path)?;
        let says = lines(&fs::read(&path)?);
        flush_names(&path);
        Ok((Self { path, file, _held: held, late: String::new() }, says))
    }

    /// These are on the disk now, in one go. If not they aren't lost: they come first the next time,
    /// also if there is nothing new by then.
    pub fn add(&mut self, new: &[Line]) -> io::Result<()> {
        self.late += &whole(new);
        if self.late.is_empty() {
            return Ok(());
        }
        // (half of it may be there. Then it's written once more, and each line counts once)
        did(&self.path, self.file.write_all(self.late.as_bytes()))?;
        did(&self.path, self.file.sync_data())?;
        self.late.clear();
        Ok(())
    }

    /// It gets another name, and a new one begins.
    fn set_aside(self) -> io::Result<Self> {
        fs::rename(&self.path, self.path.with_extension("patina-old"))?;
        let file = options().open(&self.path)?;
        flush_names(&self.path);
        Ok(Self { file, late: String::new(), ..self })
    }

    /// It says only this from now on. After an error it's as it was.
    pub fn begin_anew(&mut self, says: &[Line]) -> io::Result<()> {
        let new = self.path.with_extension("patina-new");
        let _ = fs::remove_file(&new);
        let mut file = did(&new, options().open(&new))?;
        did(&new, file.write_all(whole(says).as_bytes()))?;
        did(&new, file.sync_data())?;
        did(&self.path, fs::rename(&new, &self.path))?;
        flush_names(&self.path);
        self.late.clear();
        self.file = file;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("patina-journal-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder.join("songs/x.patina-journal")
    }

    fn some() -> Vec<Line> {
        let stood = Stood { is: 7, when: 1_766_031_532_000_000_000 };
        let edit = "edit 5 otter.k3x91/1 | start@19 \"C4\" => \"E4: \\n\\\"\"".to_string();
        let read = |aside: Option<(&str, u64)>, knew: Knew, once, made: Option<&String>, text: Option<&str>| {
            let aside = aside.map(|(mark, number)| (mark.to_string(), number));
            let (made, text, other) = (made.cloned(), text.map(str::to_string), knew.0 == 3);
            Line::Read(Read { aside, stood, knew, other, once, made, text })
        };
        vec![
            Line::Said(format!("song {:?}", "bpm 120\ntrack bass\nC4:1 D4\n")),
            Line::By("k3f9a7".to_string()),
            Line::Said(edit.clone()),
            Line::Came { version: 2, number: 1, stood, seen: u64::MAX },
            read(None, (2, vec![]), false, Some(&edit), None),
            read(Some(("k3f9a7", 12)), (1, vec![3, 4]), true, None, None),
            read(None, (3, vec![]), false, Some(&edit), Some("a: b\n\"c\" once\n")),
            read(None, (3, vec![9]), true, None, Some("")),
            Line::Told { who: "lark".to_string(), version: 3 },
            Line::Bye,
            Line::By("b2c4d5".to_string()),
            Line::Bye,
        ]
    }

    #[test]
    fn what_was_written_is_read_again() {
        let path = empty("again");
        let (mut journal, says) = Journal::at(path.clone()).unwrap();
        assert_eq!(says, []);
        for line in some() {
            journal.add(&[line]).unwrap();
        }
        assert_eq!(Journal::at(path.clone()).err().unwrap().kind(), ErrorKind::WouldBlock);
        drop(journal);
        let (mut journal, says) = Journal::at(path.clone()).unwrap();
        assert_eq!(says, some());
        journal.begin_anew(&some()[..2]).unwrap();
        journal.add(&some()[2..4]).unwrap();
        drop(journal);
        assert_eq!(Journal::at(path.clone()).unwrap().1, some()[..4]);
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    }

    /// Wherever it was cut, what was whole counts, and so does all that comes later.
    #[test]
    fn half_a_line_counts_for_nothing_and_spoils_none() {
        let path = empty("half");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let all = whole(&some());
        let next = Line::Told { who: "wren".to_string(), version: 9 };
        for cut in 0..=all.len() {
            let before = lines(&all.as_bytes()[..cut]);
            assert_eq!(before, some()[..before.len()], "{cut}");
            fs::write(&path, &all.as_bytes()[..cut]).unwrap();
            let (mut journal, _) = Journal::at(path.clone()).unwrap();
            journal.add(&[next.clone()]).unwrap();
            drop(journal);
            let after = Journal::at(path.clone()).unwrap().1;
            assert_eq!(after, [&before[..], &[next.clone()]].concat(), "{cut}");
        }
        assert_eq!(lines(all.as_bytes()).len(), some().len());
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    }

    /// The disk is full, or it says so after it has written: the next line comes after this one.
    #[test]
    fn what_could_not_be_written_comes_first_the_next_time() {
        let path = empty("full");
        let (mut journal, _) = Journal::at(path.clone()).unwrap();
        let [one, two] = [some()[0].clone(), some()[1].clone()];
        // (one that is only open to be read takes nothing)
        let there = std::mem::replace(&mut journal.file, File::open(&path).unwrap());
        assert!(journal.add(std::slice::from_ref(&one)).is_err() && !journal.late.is_empty());
        journal.file = there;
        // (and this much of it had come there)
        journal.file.write_all(&whole(&some()[..1]).as_bytes()[..30]).unwrap();
        journal.add(std::slice::from_ref(&two)).unwrap();
        assert!(journal.late.is_empty());
        journal.file.write_all(whole(&some()[..2]).as_bytes()).unwrap();
        drop(journal);
        assert_eq!(Journal::at(path.clone()).unwrap().1, [one, two]);
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    }
}
