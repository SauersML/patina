// Which edits the texts in a file held, written down for whoever has the file next.
//
// From a text alone nobody can tell what its reader had heard of: two ways there may leave the
// same one. So there is a note for each file, with the last texts that stood in it, and of each
// its hash and how many edits of every maker it held. A new text lies there whole, under a name
// of its own, before the note tells of it, and only then it gets its place (sheet.rs). And what
// somebody has saved is in the note before the others hear of it. So wherever a program is
// killed, the next one goes on as that one would have.
//
// The note changes in one step, and lies where Patina keeps such things (shelf.rs). If it's
// gone, or tells only of what others did and nobody knows, nobody can tell what had been read.

use super::lines::hash;
use super::page::Page;
use super::past::{Knew, Past};
use super::sheet::end_of;
use super::{called, lines_beyond, Song, LATELY};
use crate::shelf::Shelf;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The longest note that is kept of what the file was before a song began with it.
const MOST: usize = 1 << 16;

/// What is said if a note can't be written.
pub(super) const UNNOTED: &str = "what it holds can't be written down in";

/// A text that stood in the file.
#[derive(Clone)]
pub(super) struct Noted {
    is: u64,
    knew: Knew,
    /// Somebody has saved it there, and this is the edit that came of it. Those who have nothing
    /// but the file are one and the same, so whoever saves there later knew of it, also if they go
    /// on from an older text.
    made: Option<usize>,
    /// If it was saved there, or is from a note. Otherwise it's quick to find again.
    text: Option<String>,
    /// It held these too, whose and which: a program of mine that is gone had them, and nobody has
    /// heard of them. What they changed is new in the file.
    lost: Vec<(String, usize)>,
}

impl Noted {
    pub fn new(knew: Knew, text: &str, made: Option<usize>) -> Self {
        let text_too = made.map(|_| text.to_string());
        Self { is: hash(text.as_bytes()), knew, made, text: text_too, lost: Vec::new() }
    }

    fn knows(&self, edit: usize) -> bool {
        edit < self.knew.0 || self.knew.1.binary_search(&edit).is_ok()
    }
}

impl Song {
    /// This stands in the file now. Or it did just `before` what stands there now.
    pub(super) fn notes(&mut self, noted: Noted, before: bool) {
        self.noted.insert(self.noted.len() - usize::from(before && !self.noted.is_empty()), noted);
        self.noted.drain(..self.noted.len().saturating_sub(LATELY));
    }

    /// The note for the file. If this version is to come there next, it tells of that too. A
    /// line for each text, and in it the makers of whom it held more or fewer edits than the
    /// one before: `HASH lark.k3x9a/12`. A `+` is a single edit, without one that its maker did
    /// before, and a `!` the one that somebody made by saving this there. Behind an empty line
    /// another song begins.
    pub fn note(&self, next: Option<(usize, &str)>) -> String {
        let next = next.map(|(version, text)| Noted::new((version, Vec::new()), text, None));
        let mut had: BTreeMap<&str, usize> = BTreeMap::new();
        let mut out = self.began_with.clone();
        for noted in self.noted.iter().chain(&next) {
            out += &format!("{:016x}", noted.is);
            for (who, own) in self.makers.iter().filter(|(who, _)| !who.is_empty()) {
                let first = own.iter().take_while(|i| noted.knows(**i)).count();
                if had.insert(who, first).unwrap_or(0) != first {
                    out += &format!(" {who}/{first}");
                }
                let single = (first..own.len()).filter(|n| noted.knows(own[*n]));
                single.for_each(|n| out += &format!(" +{who}/{}", n + 1));
                let made = own.iter().position(|i| noted.made == Some(*i));
                made.into_iter().for_each(|n| out += &format!(" !{who}/{}", n + 1));
            }
            noted.lost.iter().for_each(|(who, n)| out += &format!(" +{who}/{n}"));
            out.push('\n');
        }
        out
    }

    /// The song began with a file that has this note. The end of it stays, for others may still
    /// have the song that the file was before. (Or one of those before that. If they are too many,
    /// the oldest go.)
    pub fn began_with(&mut self, note: String) {
        let songs: Vec<String> = note.split("\n\n").map(end_of_song).filter(|song| !song.is_empty()).collect();
        let mut long = 0;
        let fits = songs.iter().rev().take_while(|song| {
            long += song.len() + 1;
            long <= MOST
        });
        let first = songs.len() - fits.count();
        self.began_with = songs[first..].iter().map(|song| format!("{song}\n")).collect();
    }

    /// Does this file hold a line that somebody has written in the song since, and that was in none
    /// of the texts that are said to have stood there? Then those are older than the file: it has
    /// come here another way, or its note is kept in another folder by now. (What `but` has
    /// written doesn't count.)
    pub(super) fn has_later(&self, file: &str, past: &Past, but: &str) -> bool {
        let Some((_, read)) = past.closest(file) else { return false };
        let new = lines_beyond(file, &read);
        let since = if new.is_empty() { Vec::new() } else { self.lacks(&read) };
        let since = since.iter().filter(|(who, _)| ![but, ""].contains(&called(who)));
        since.into_iter().any(|(_, line)| new.iter().any(|(_, it)| it == line))
    }

    /// Somebody has left the file, and this note. Gives back the hashes of those texts from
    /// which one can go on, the last one first. (If nobody knows an edit in it, whoever had
    /// made that was gone before anybody heard of it. Then it's the text without that.)
    pub fn recall(&mut self, note: &str) -> Vec<u64> {
        let (mut had, mut all) = (BTreeMap::new(), Vec::new());
        self.noted = note.lines().filter_map(|line| self.noted_in(line, &mut had, &mut all)).collect();
        // (one page that is in all of them, for the way from the start is long)
        let done = self.order.iter().take_while(|i| self.noted.iter().all(|noted| noted.knows(**i))).count();
        let mut base = (done, Page::default());
        self.order[..done].iter().for_each(|i| base.1.apply(*i, &self.edits));
        let (mut noted, mut is_ours) = (std::mem::take(&mut self.noted), false);
        noted.retain_mut(|noted| {
            let text = self.page_from(&base, |i| noted.knows(i), |_| true).text(&self.edits);
            // (or it was another song)
            let is_it = hash(text.as_bytes()) == noted.is;
            is_ours |= is_it;
            noted.text = Some(text);
            is_it || !noted.lost.is_empty()
        });
        // (if not one of them is whole, it's the note of another song)
        noted.retain(|_| is_ours);
        self.noted = noted;
        let known = self.known();
        all.into_iter().rev().filter(|is| known.contains(is)).collect()
    }

    /// A line of a note.
    fn noted_in<'a>(
        &self,
        line: &'a str,
        had: &mut BTreeMap<&'a str, usize>,
        all: &mut Vec<u64>,
    ) -> Option<Noted> {
        let mut words = line.split(' ');
        let is = words.next().filter(|is| !is.is_empty()).or_else(|| {
            had.clear();
            None
        })?;
        let is = u64::from_str_radix(is, 16).ok()?;
        all.push(is);
        let (mut single, mut saved) = (Vec::new(), None);
        for (who, n) in words.filter_map(|word| word.rsplit_once('/')) {
            let n: usize = n.parse().ok()?;
            match (who.strip_prefix('+'), who.strip_prefix('!')) {
                (Some(who), _) => single.push((who, n)),
                (_, Some(who)) => saved = Some((who, n)),
                _ => {
                    had.insert(who, n);
                }
            }
        }
        let (mut there, mut lost) = (vec![false; self.edits.len()], Vec::new());
        *there.first_mut()? = true;
        for (who, n) in had.iter() {
            let own = self.makers.get(*who).map_or(&[][..], Vec::as_slice);
            own.iter().take(*n).for_each(|i| there[*i] = true);
            lost.extend((own.len()..*n).map(|n| (who.to_string(), n + 1)));
        }
        let find = |(who, n): (&str, usize)| self.makers.get(who)?.get(n.checked_sub(1)?).copied();
        for (who, n) in single {
            match find((who, n)) {
                Some(i) => there[i] = true,
                None => lost.push((who.to_string(), n)),
            }
        }
        // (somebody else may still be there, and bring theirs later)
        if lost.iter().any(|(who, _)| called(who) != called(&self.me)) {
            return None;
        }
        let version = there.iter().take_while(|is| **is).count();
        let also = (version..there.len()).filter(|i| there[*i]).collect();
        Some(Noted { is, knew: (version, also), made: saved.and_then(find), text: None, lost })
    }

    /// What somebody can have read there while the text with this hash was the last one.
    pub(super) fn noted_up_to(&self, stood: u64) -> Option<Past> {
        let last = self.noted.iter().rposition(|noted| noted.is == stood)?;
        Some(self.noted_before(last + 1))
    }

    /// The first so many of them.
    pub(super) fn noted_before(&self, count: usize) -> Past {
        let (mut past, mut made, mut all) = (Past::default(), Vec::new(), Vec::new());
        for noted in self.noted[..count].iter().rev() {
            let (version, mut also) = noted.knew.clone();
            let find = || self.page_in(version, &also).text(&self.edits);
            let text = noted.text.clone().unwrap_or_else(find);
            also.extend(made.iter().filter(|edit| !noted.knows(**edit)));
            also.sort();
            all.push(((version, also), text));
            made.extend(noted.made);
        }
        all.into_iter().rev().for_each(|(knew, text)| past.add(knew, &text));
        past
    }

    /// The text with this hash, if the note tells of it.
    pub(super) fn text_noted(&self, stood: u64) -> Option<String> {
        self.noted.iter().rfind(|noted| noted.is == stood)?.text.clone()
    }

    /// Did the text with this hash hold something that went with its program? Then the song has yet
    /// to hear of that, though the note tells of the text.
    pub(super) fn has_lost(&self, stood: u64) -> bool {
        self.noted.iter().rfind(|noted| noted.is == stood).is_some_and(|noted| !noted.lost.is_empty())
    }

    /// Did the song say this when it came there, or was to?
    pub(super) fn has_noted(&self, text: &str) -> bool {
        let is = hash(text.as_bytes());
        self.all_noted().any(|noted| noted == is)
    }

    /// The hashes of all that the note tells of.
    pub(super) fn all_noted(&self) -> impl Iterator<Item = u64> + '_ {
        self.noted.iter().map(|noted| noted.is)
    }
}

/// Of a song that is over the last two texts are enough: whoever goes on from there has read the
/// last one, or that never came. The first of the two tells of all it held.
fn end_of_song(song: &str) -> String {
    let all: Vec<&str> = song.lines().collect();
    let (old, last) = all.split_at(all.len().saturating_sub(1));
    let is_single = |word: &&str| word.starts_with(['+', '!']);
    let words = old.iter().flat_map(|line| line.split(' ').skip(1)).filter(|word| !is_single(word));
    let had: BTreeMap<&str, &str> = words.filter_map(|word| word.rsplit_once('/')).collect();
    let mut out = String::new();
    if let Some(line) = old.last() {
        let mut words = line.split(' ');
        out += words.next().unwrap_or_default();
        had.iter().for_each(|(who, n)| out += &format!(" {who}/{n}"));
        words.filter(is_single).for_each(|word| out += &format!(" {word}"));
        out.push('\n');
    }
    last.iter().for_each(|line| out += &format!("{line}\n"));
    out
}

/// Where it's written down what this file held. (None: Patina is to keep nothing.)
pub fn note_of(file: &Path) -> Option<PathBuf> {
    let file = end_of(file);
    let folder = file.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let file = std::fs::canonicalize(folder).ok()?.join(file.file_name()?);
    Shelf::read(hash(file.to_string_lossy().as_bytes()))
}

/// What it says. (Nothing if it isn't whole: from half of it an older text would seem to be the
/// last one.)
pub(super) fn find(file: &Path) -> String {
    let note = note_of(file).and_then(|note| std::fs::read_to_string(note).ok()).unwrap_or_default();
    let whole = note.split_once('\n').filter(|(is, says)| *is == format!("{:016x}", hash(says.as_bytes())));
    whole.map(|(_, says)| says.to_string()).unwrap_or_default()
}

/// Write it, in one step. If that fails the old one is still there.
pub(super) fn write(note: Option<&Path>, says: &str) -> io::Result<()> {
    let Some(note) = note else { return Ok(()) };
    if says.is_empty() {
        return match std::fs::remove_file(note) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        };
    }
    let new = note.with_extension(format!("{}.{}", std::process::id(), Shelf::READ));
    let folder = note.parent().map_or(Ok(()), std::fs::create_dir_all);
    let there = folder.and_then(|()| std::fs::write(&new, format!("{:016x}\n{says}", hash(says.as_bytes()))));
    there.and_then(|()| std::fs::rename(&new, note)).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        io::Error::new(e.kind(), format!("{UNNOTED} {}: {e}", note.display()))
    })
}

#[cfg(test)]
mod tests;
