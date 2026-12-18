// Which edits the texts in a file held, written down for whoever has the file next.
//
// From a text alone nobody can tell what its reader had heard of: two ways there may leave the
// same one. So there is a note for each file, with the last texts that stood in it, and of each
// its hash and how many edits of every maker it held. A new text lies there whole, under a name
// of its own, before the note tells of it, and only then it gets its place (sheet.rs). And what
// somebody has saved is in the note before the others hear of it, and so are the song's last edits,
// line by line as they are sent, whoever made them: perhaps nobody else has heard them. So wherever
// a program is killed, the next one goes on as that one would have, and says what it had yet to say.
//
// The note changes in one step, and lies where Patina keeps such things (shelf.rs). If it's
// gone, or tells only of what others did and nobody knows, nobody can tell what had been read.

use super::lines::{hash, is_edit};
use super::page::Page;
use super::past::{Knew, Past};
use super::sheet::{did, end_of};
use super::words::lines_apart;
use super::{called, lines_beyond, Song, LATELY, LATER};
use crate::shelf::Shelf;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The longest note that is kept of what the file was before a song began with it. And so much of
/// what others may not have heard.
const MOST: usize = 1 << 16;

/// So many texts are compared at once.
const FEW: usize = 32;

/// Before a song's first line: there were more.
const CUT: &str = "-";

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
        let many = self.noted.len().saturating_sub(LATELY);
        self.noted_cut |= many > 0;
        self.noted.drain(..many);
    }

    /// The note for the file. If this version is to come there next, it tells of that too. A
    /// line for each text, and in it the makers of whom it held more or fewer edits than the
    /// one before: `HASH lark.k3x9a/12`. A `+` is a single edit, without one that its maker did
    /// before, and a `!` the one that somebody made by saving this there. Behind an empty line
    /// another song begins, with a `-` if more texts stood there before these. The last lines are the
    /// song's last edits.
    pub fn note(&self, next: Option<(usize, &str)>) -> String {
        let next = next.map(|(version, text)| Noted::new((version, Vec::new()), text, None));
        let mut had: BTreeMap<&str, usize> = BTreeMap::new();
        let mut out = self.began_with.clone();
        if self.noted_cut {
            out += &format!("{CUT}\n");
        }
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
        out + &self.may_be_unheard()
    }

    /// How many edits of mine have got their count and may be on their way.
    pub fn sent(&self) -> usize {
        let own = self.makers.get(&self.me).map_or(&[][..], Vec::as_slice);
        own.len() - own.iter().rev().take_while(|i| self.edits[**i].count == LATER).count()
    }

    /// The song's last edits, for nobody says whether the others have them. (What hasn't got its
    /// count yet nobody can have heard. It's in the text, and that is enough)
    fn may_be_unheard(&self) -> String {
        let all = self.order.iter().rev().map(|i| &self.edits[*i]);
        let sent = all.filter(|edit| edit.count < LATER && !edit.who.is_empty());
        let mut lines: Vec<String> = sent.take(LATELY).map(|edit| self.line(edit) + "\n").collect();
        let mut bytes = 0;
        lines.retain(|line| {
            bytes += line.len();
            bytes <= MOST
        });
        lines.into_iter().rev().collect()
    }

    /// The song began with a file that has this note. It stays, for others may still have the
    /// song that the file was before. If it gets too long only the oldest of those songs stays as
    /// it is, for whoever was away has that one. Of the later ones the end stays, and then not even
    /// that.
    pub fn began_with(&mut self, note: String) {
        // (what was said in that song is in this one's beginning)
        let texts: String = note.split_inclusive('\n').filter(|line| !is_edit(line)).collect();
        let mut songs: Vec<String> = texts.split("\n\n").map(|song| song.trim_end().to_string() + "\n\n").collect();
        let is_long = |songs: &[String]| songs.iter().map(String::len).sum::<usize>() > MOST;
        if is_long(&songs) {
            songs[1..].iter_mut().for_each(|song| *song = end_of_song(song));
        }
        while is_long(&songs) {
            songs.remove(usize::from(songs.len() > 1));
        }
        self.began_with = if texts.is_empty() { String::new() } else { songs.concat() };
    }

    /// Can somebody have made this file from the text with the hash `stood`, or one of those before
    /// it? Not if nobody remembers that, nor if they have gone on from a later one, or from one that
    /// is gone.
    pub fn goes_on_from(&self, file: &str, stood: u64) -> bool {
        let read = self.had_read(stood).map(|past| self.with_what_came(past, file));
        self.remembers(stood) && !read.is_some_and(|past| past.may_be_older(file, true) || self.has_later(file, &past))
    }

    /// Would this file bring in lines that others have written since, because it goes on from
    /// something that the song has said after all of these texts? Then they are older than the file:
    /// it has come here another way, or its note lies in another folder by now. (Two may have
    /// written the same line. So the later text has to be nearer, by whole lines and their places.)
    pub(super) fn has_later(&self, file: &str, past: &Past) -> bool {
        let Some(((version, also), read)) = past.closest(file) else { return false };
        let Ok((pieces, new)) = self.missing(&self.page_in(version, &also), file) else { return false };
        let since = lines_beyond(&self.text, &read);
        let is_there = |line: &str| since.iter().any(|(_, it)| *it == line.trim_end());
        if !pieces.iter().any(|piece| new[piece.new.clone()].lines().any(is_there)) {
            return false;
        }
        let had = |i: &usize| *i < version || also.binary_search(i).is_ok();
        let done = self.order.iter().take_while(|i| had(i)).count();
        self.nearest_after(done, file).is_some_and(|later| lines_apart(&later, file) < lines_apart(&read, file))
    }

    /// Of all that the song has said after so many of its edits, what is nearest to this file. (There
    /// may be thousands. So first it's a few of them, then a few around the nearest of those.)
    fn nearest_after(&self, done: usize, file: &str) -> Option<String> {
        let mut page = Page::default();
        self.order[..done].iter().for_each(|i| page.apply(*i, &self.edits));
        let (mut from, mut to) = ((done, page), self.order.len());
        loop {
            let step = (to - from.0).div_ceil(FEW);
            let (mut least, mut nearest) = (usize::MAX, None);
            while from.0 < to {
                let next = (from.0 + step).min(to);
                let mut page = from.1.clone();
                self.order[from.0..next].iter().for_each(|i| page.apply(*i, &self.edits));
                let text = page.text(&self.edits);
                let far = lines_beyond(&text, file).len() + lines_beyond(file, &text).len();
                let before = std::mem::replace(&mut from, (next, page));
                if far < least {
                    (least, nearest) = (far, Some((before, text)));
                }
            }
            let (before, text) = nearest?;
            if step == 1 {
                return Some(text);
            }
            (to, from) = ((before.0 + 2 * step).min(to), before);
        }
    }

    /// Somebody has left the file, and this note. Gives back the hashes of those texts from
    /// which one can go on, the last one first. (If nobody knows an edit in it, whoever had
    /// made that was gone before anybody heard of it. Then everybody hears of it now, or if that
    /// can't be it's the text without that.)
    pub fn recall(&mut self, note: &str) -> Vec<u64> {
        // (the edits are the last song's, and perhaps this is one of those before it)
        let (before, last) = note.rsplit_once("\n\n").unwrap_or(("", note));
        let (mut found, known) = (self.find_noted(last), self.edits.len());
        if !found.0.is_empty() {
            last.lines().filter(|line| is_edit(line)).for_each(|line| drop(self.hear_edit(line, 0)));
        }
        if self.edits.len() > known {
            self.settle();
            found = self.find_noted(last);
        }
        let songs = before.split("\n\n").map(|song| (song, self.find_noted(song))).chain([(last, found)]);
        let (songs, found): (Vec<_>, Vec<_>) = songs.unzip();
        let (noted, all): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let first = noted.iter().position(|noted| !noted.is_empty());
        self.noted_cut = first.is_some_and(|first| songs[first].lines().next() == Some(CUT));
        self.noted = noted.concat();
        let known = self.known();
        all.concat().into_iter().rev().filter(|is| known.contains(is)).collect()
    }

    /// What the note tells of one song: the texts from which one can go on, if it's this one, and
    /// the hashes of all.
    fn find_noted(&self, song: &str) -> (Vec<Noted>, Vec<u64>) {
        let (mut had, mut all) = (BTreeMap::new(), Vec::new());
        let mut noted: Vec<_> = song.lines().filter_map(|line| self.noted_in(line, &mut had, &mut all)).collect();
        if noted.is_empty() {
            return (noted, all);
        }
        // (one page that is in all of them, for the way from the start is long)
        let done = self.order.iter().take_while(|i| noted.iter().all(|noted| noted.knows(**i))).count();
        let mut base = (done, Page::default());
        self.order[..done].iter().for_each(|i| base.1.apply(*i, &self.edits));
        let mut is_ours = false;
        noted.retain_mut(|noted| {
            let text = self.page_from(&base, |i| noted.knows(i), |_| true).text(&self.edits);
            // (or it was another song)
            let is_it = hash(text.as_bytes()) == noted.is;
            // (and the one after it may begin with what's left without the lost ones)
            is_ours |= is_it && noted.lost.is_empty();
            noted.text = Some(text);
            is_it || !noted.lost.is_empty()
        });
        // (if not one of them is whole, it's another song)
        noted.retain(|_| is_ours);
        (noted, all)
    }

    /// A line of a note.
    fn noted_in<'a>(
        &self,
        line: &'a str,
        had: &mut BTreeMap<&'a str, usize>,
        all: &mut Vec<u64>,
    ) -> Option<Noted> {
        let mut words = line.split(' ');
        let is = u64::from_str_radix(words.next()?, 16).ok()?;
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
        if self.noted_cut {
            past.cut();
        }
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

/// The last two texts of a song that is over: whoever goes on from there has read the last one, or
/// that never came. The first of the two tells of all it held.
fn end_of_song(song: &str) -> String {
    let all: Vec<&str> = song.lines().filter(|line| !["", CUT].contains(line)).collect();
    let (old, last) = all.split_at(all.len().saturating_sub(1));
    let is_single = |word: &&str| word.starts_with(['+', '!']);
    let words = old.iter().flat_map(|line| line.split(' ').skip(1)).filter(|word| !is_single(word));
    let had: BTreeMap<&str, &str> = words.filter_map(|word| word.rsplit_once('/')).collect();
    let mut out = if old.len() > 1 || song.starts_with(CUT) { format!("{CUT}\n") } else { String::new() };
    if let Some(line) = old.last() {
        let mut words = line.split(' ');
        out += words.next().unwrap_or_default();
        had.iter().for_each(|(who, n)| out += &format!(" {who}/{n}"));
        words.filter(is_single).for_each(|word| out += &format!(" {word}"));
        out.push('\n');
    }
    last.iter().for_each(|line| out += &format!("{line}\n"));
    out + "\n"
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
    let whole = format!("{:016x}\n{says}", hash(says.as_bytes()));
    let there = folder.and_then(|()| did(&new, std::fs::write(&new, whole)));
    there.and_then(|()| did(note, std::fs::rename(&new, note))).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        io::Error::new(e.kind(), format!("{UNNOTED} {}: {e}", note.display()))
    })
}

#[cfg(test)]
mod tests;
