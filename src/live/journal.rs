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
// beside the song: it says what was deleted too. It goes on from one day to the next.

use super::lines::{hash, is_edit, Words};
use super::past::Knew;
use crate::aside::{did, end_of, flush_names};
use std::collections::HashSet;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// A text that stood in a file: its hash, and when it was written as the disk says, in
/// nanoseconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// What it was made from.
    pub knew: Knew,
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
    let rest = rest.strip_prefix(" once").map_or((false, rest), |rest| (true, rest));
    let (once, mut words) = (rest.0, Words(rest.1));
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
    Some(Read { aside, stood, knew, once, made, text })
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
pub(super) fn of(file: &Path) -> Option<PathBuf> {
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

    /// Nothing is left that it couldn't write.
    pub fn is_whole(&self) -> bool {
        self.late.is_empty()
    }

    /// How long it is, in bytes.
    pub fn size(&self) -> u64 {
        self.file.metadata().map_or(0, |file| file.len())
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
        let read = |aside: Option<(&str, u64)>, knew, once, made: Option<&String>, text: Option<&str>| {
            let aside = aside.map(|(mark, number)| (mark.to_string(), number));
            Line::Read(Read { aside, stood, knew, once, made: made.cloned(), text: text.map(str::to_string) })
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
    #[cfg(target_os = "linux")]
    fn what_could_not_be_written_comes_first_the_next_time() {
        let path = empty("full");
        let (mut journal, _) = Journal::at(path.clone()).unwrap();
        let [one, two] = [some()[0].clone(), some()[1].clone()];
        let there = std::mem::replace(&mut journal.file, File::options().append(true).open("/dev/full").unwrap());
        assert!(journal.add(std::slice::from_ref(&one)).is_err() && !journal.is_whole());
        journal.file = there;
        // (and this much of it had come there)
        journal.file.write_all(&whole(&some()[..1]).as_bytes()[..30]).unwrap();
        journal.add(std::slice::from_ref(&two)).unwrap();
        assert!(journal.is_whole());
        journal.file.write_all(whole(&some()[..2]).as_bytes()).unwrap();
        drop(journal);
        assert_eq!(Journal::at(path.clone()).unwrap().1, [one, two]);
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    }
}
