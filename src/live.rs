// One song, many hands.
//
// Everyone who has a song open holds the text it began with and every edit
// since, in one order that is everyone's: by a count, one more than the
// highest its maker had seen, then by name. Same edits, same song, and nobody
// is the server. There is one rule: an edit fits if what it replaces still
// stands there in one piece. If not it is set aside, for everyone, with the
// reason. The text alone decides that, never the song reader: a missing
// recording or an older Patina must not make two people hear two songs.
//
// What they say to each other is text, a line a message:
//
//   patina 3 otter.k3x9 has 27 9f3c2a11d0e45b67 lark.9q2a/4
//   song "bpm 120\ntrack bass\nC4:1 D4\n"
//   edit 5 otter.k3x9/1 | start@19 "C4" => "E4" | after start@26 "\n" before end => "R:2\n"
//   edit 6 lark.9q2a/5 | otter.k3x9/1@0 "E4" => "F4"
//   back 7 lark.9q2a/6 of lark.9q2a/5
//   ready
//   here wren.x7f2/1
//   bye
//
// The first says who I am and what I have: a song of 27 bytes with that
// hash, and lark's first four edits. The answer is what I lack, then `ready`.
// `start@19 "C4"` are the characters 19 bytes into the text it began with,
// `otter.k3x9/1@0 "E4"` those that otter's first edit brought: a place stays
// right while others write above it. 5, 6 and 7 are the counts. An edit gets
// its count when it is sent, so whoever was away comes last and pushes nobody
// aside. Quotes are written as in Rust.
//
// Someone else brings the lines from one to the other, in order: connect,
// then hand over what `lines` gives and `hear` what comes. When nothing more
// comes, `leave` knows whether they said goodbye or may come back, and then
// connect again. The window, an agent and a friend far away all do the same
// (live/house.rs). `here` says who else can be reached that way, and over how
// many others.
//
// Only the one at the other end is known for sure. What lark passes on as
// wren's is wren's by lark's word. But an edit under my own name that I
// didn't make is refused, and so are two under one number.

mod again;
pub mod door;
mod effect;
pub(crate) mod fence;
pub mod house;
pub mod join;
#[cfg(test)]
mod hands;
mod lines;
mod page;
mod past;
mod sheet;
mod since;
mod unheard;
pub mod wish;
mod words;

pub use lines::hash;

use crate::hand::Splice;
use page::{said, Chars, Edit, Fate, Old, Page, Piece, What, Why};
use past::{Knew, Past};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::time::SystemTime;
use unheard::Unheard;
pub(crate) use words::Kept;

/// The longest song, in bytes. All of Patina's own are below 0.25 MB.
const LONGEST_SONG: usize = 1 << 20;
/// The longest line said or heard: whoever brings them needn't read further.
pub const LONGEST_LINE: usize = 1 << 23;
/// So many bytes of edits, and so many edits, and then no more.
const MOST_BYTES: usize = 1 << 26;
const MOST_EDITS: usize = 50_000;
/// An edit that comes late takes its place among the last so many without
/// all the others being gone through again.
const LATELY: usize = 32;
/// The count of an edit that nobody else has seen yet.
const LATER: u64 = u64::MAX;

/// Why a line was not taken, or an edit not made.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    Unclear,
    TooLong,
    Full,
    OtherVersion,
    OtherSong,
    NoSong,
    SameName,
    /// An edit from before this one never came.
    Missing,
    /// Two different edits with one name and number.
    Twice,
    Untrue,
    NotThere,
    Nothing,
    /// Somebody has changed it since, and this is where it was.
    Changed(String, Range<usize>),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let why = match self {
            Refused::Unclear => "that is no line Patina knows",
            Refused::TooLong => "that is too long for a song",
            Refused::Full => "this song has had too many edits: to go on, everyone has to open it again",
            Refused::OtherVersion => "the other side is another version of Patina",
            Refused::OtherSong => "the other side has another song open",
            Refused::NoSong => "there is no song yet",
            Refused::SameName => "somebody else uses my name",
            Refused::Missing => "an edit from before this one never came",
            Refused::Twice => "there is another edit with the same name and number",
            Refused::Untrue => "it says something about the song that isn't so",
            Refused::NotThere => "the song says something else there",
            Refused::Nothing => "there is nothing to take back",
            Refused::Changed(by, _) => return write!(f, "{} has changed it since", called(by)),
        };
        f.write_str(why)
    }
}

/// An edit that didn't fit.
#[derive(Clone, Debug, PartialEq)]
pub struct Aside {
    /// For `again`.
    pub edit: usize,
    pub who: String,
    /// Where in the text it would have been, and so what stands there.
    pub at: Range<usize>,
    pub wanted: String,
    /// What `again` would change in the text as it is. Nothing, if that was
    /// to take an edit back.
    pub puts: Vec<Splice>,
    /// What it brings for places that aren't there any more. Then it can't be made
    /// `again`: whoever still wants it has to say where.
    pub lost: Vec<String>,
    /// Whose edit is in the way.
    pub by: String,
    pub why: String,
    /// It would take the whole song away. Saved once more it does.
    pub asks: bool,
}

/// What an edit did that still counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub edit: usize,
    pub who: String,
    pub yours: bool,
    /// The places in the text now. One is empty where something went.
    pub at: Vec<Range<usize>>,
    /// What stood there before, piece by piece. Empty where something is new.
    pub gone: Vec<String>,
    /// Who wrote what stands there now. What a step back brings back isn't by whoever
    /// took the step.
    pub wrote: Vec<(Range<usize>, String)>,
}

/// Something that stands, although a save in the file still had what was there before.
#[derive(Clone, Debug, PartialEq)]
pub struct Stays {
    /// Who made it: mostly one.
    pub makers: Vec<String>,
    pub edits: Vec<usize>,
    /// The places in the text now.
    pub at: Vec<Range<usize>>,
}

/// What the song's file is to somebody who finds it and hasn't written it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Adopted {
    /// The song has said just this before.
    Behind,
    /// Somebody has written there since. `outside` finds what.
    New,
    /// The same, but nobody can tell from which text they made it.
    Unclear,
    /// It's another song.
    Another,
}

/// What `place` has found: the text from which somebody made what the song's file says, and
/// whether that is sure.
pub struct Placed {
    read: Option<(Knew, String)>,
    is_sure: bool,
}

/// Somebody at the other end.
#[derive(Default)]
struct Link {
    who: String,
    lines: Vec<String>,
    /// It has said what it has, and so hears everything new.
    open: bool,
    /// It has told all that I lacked.
    ready: bool,
    /// Who can be reached through it, and over how many. And whom it was
    /// told that I can reach.
    beyond: BTreeMap<String, u32>,
    told: BTreeMap<String, u32>,
}

pub struct Song {
    me: String,
    /// As they came. The first is the text it began with.
    edits: Vec<Edit>,
    /// The same, in everyone's order.
    order: Vec<usize>,
    /// Each maker's own, first to last.
    makers: BTreeMap<String, Vec<usize>>,
    highest: u64,
    bytes: usize,
    /// The page after the first so many of `order`: all of them, once settled.
    page: (usize, Page),
    /// The same some edits ago.
    early: (usize, Page),
    text: String,
    /// What the file says.
    file: String,
    /// What it was last changed to from outside, and what I have written there
    /// since.
    past: Past,
    /// What stood there before that. Two who have nothing but the file are one and the same
    /// here, so each of these knew all that has been saved there since.
    older: Past,
    /// The same with what has been saved since in it. None of these ever stood there: who
    /// saves something like it has read what was saved, and has taken out something else.
    mixed: Past,
    /// The same for the old file that was last written in, and the `hash` of what stood
    /// there.
    late: Option<(u64, Past)>,
    /// What the file said when nobody could place it, or was last made of that.
    unclear: Option<String>,
    links: BTreeMap<usize, Link>,
    linked: usize,
    /// Own edits that `undo` has said others changed.
    passed: Vec<usize>,
    /// What others had changed, and the text that came in last from the file didn't know.
    missed: Vec<usize>,
}

/// A name nobody else has: `otter` becomes something like `otter.k3x9a`.
pub fn new_name(name: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut n = std::collections::hash_map::RandomState::new().build_hasher().finish();
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || "-_".contains(*c)).take(24).collect();
    let mut tag = || {
        let digit = (n % 32) as u32;
        n /= 32;
        char::from_digit(digit, 32).unwrap_or('0')
    };
    let tag: String = (0..5).map(|_| tag()).collect();
    format!("{}.{tag}", if name.is_empty() { "someone" } else { &name })
}

/// The lines that a text has beyond another one, and where they begin. Empty ones don't count.
fn lines_beyond<'a>(text: &'a str, than: &str) -> Vec<(usize, &'a str)> {
    let mut has: BTreeMap<&str, usize> = BTreeMap::new();
    than.lines().for_each(|line| *has.entry(line.trim_end()).or_default() += 1);
    let (mut all, mut at) = (Vec::new(), 0);
    for whole in text.split_inclusive('\n') {
        let line = whole.trim_end();
        match has.get_mut(line).filter(|n| **n > 0) {
            Some(n) => *n -= 1,
            None if line.is_empty() => {}
            None => all.push((at, line)),
        }
        at += whole.len();
    }
    all
}

/// The name without what makes it the only one.
pub fn called(who: &str) -> &str {
    who.rsplit_once('.').map_or(who, |(name, _)| name)
}

impl Song {
    /// A song from a file. `me` comes from `new_name`.
    pub fn open(me: &str, text: &str) -> Result<Self, Refused> {
        let mut song = Self::join(me);
        song.start(text)?;
        Ok(song)
    }

    /// Nobody has a song yet, so it is this one, from a file.
    pub fn start(&mut self, text: &str) -> Result<(), Refused> {
        self.begin(text)?;
        self.tell(&format!("song {text:?}"), 0);
        self.settle();
        self.saved(self.version(), text.to_string());
        Ok(())
    }

    /// A song that others have open: it comes with the first who connects.
    pub fn join(me: &str) -> Self {
        Self {
            me: me.to_string(),
            edits: Vec::new(),
            order: Vec::new(),
            makers: BTreeMap::new(),
            highest: 0,
            bytes: 0,
            page: (0, Page::default()),
            early: (0, Page::default()),
            text: String::new(),
            file: String::new(),
            past: Past::default(),
            older: Past::default(),
            mixed: Past::default(),
            late: None,
            unclear: None,
            links: BTreeMap::new(),
            linked: 0,
            passed: Vec::new(),
            missed: Vec::new(),
        }
    }

    pub fn me(&self) -> &str {
        &self.me
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Goes up with every edit. 0: there is no song yet.
    pub fn version(&self) -> usize {
        self.edits.len()
    }

    pub fn who(&self, edit: usize) -> &str {
        self.edits.get(edit).map_or("", |e| &e.who)
    }

    /// Whose change that was. Who only puts an edit in again isn't its maker.
    fn whose(&self, edit: usize) -> &str {
        match self.page.1.fate.get(edit) {
            Some(Some(Fate::Stands { root, back: false })) => self.who(*root),
            _ => self.who(edit),
        }
    }

    /// My edit: what the text said in `version`, and what it says instead.
    /// If others have changed that since, it is set aside like any other.
    /// None: it changes nothing.
    pub fn edit(&mut self, version: usize, splices: &[Splice]) -> Result<Option<usize>, Refused> {
        if self.edits.is_empty() {
            return Err(Refused::NoSong);
        }
        if version == 0 || version > self.version() {
            return Err(Refused::NotThere);
        }
        let then;
        let page = if version == self.version() {
            &self.page.1
        } else {
            then = self.page_in(version, &[]);
            &then
        };
        let text = page.text(&self.edits);
        let changes = words::changes(&text, splices).ok_or(Refused::NotThere)?;
        if changes.is_empty() {
            return Ok(None);
        }
        let (pieces, brings) = page.edit(&text, changes);
        self.make(What::Pieces(pieces), brings).map(Some)
    }

    /// Take back my own last change that still stands: an edit, or that I
    /// threw back somebody else's. If it has been changed since it stays, and
    /// the next `undo` goes on to the one before.
    pub fn undo(&mut self) -> Result<usize, Refused> {
        // For each edit, the last that put it in or took it out
        let mut last = vec![None; self.edits.len()];
        for i in &self.order {
            if let Some(Some(Fate::Stands { root, back })) = self.page.1.fate.get(*i) {
                last[*root] = Some((*i, *back));
            }
        }
        let stands = |i: &usize| match self.page.1.fate[*i] {
            Some(Fate::Stands { root, back: true }) => self.who(root) != self.me && last[root] == Some((*i, true)),
            Some(Fate::Stands { root, back: false }) => root == *i && last[root].is_some_and(|(_, out)| !out),
            _ => false,
        };
        let own = self.makers.get(&self.me).map_or(&[][..], Vec::as_slice);
        let own: Vec<usize> = own.iter().copied().rev().filter(stands).collect();
        for edit in own {
            match self.take_back(edit) {
                Err(Refused::Changed(..)) if self.passed.contains(&edit) => {}
                taken => {
                    if matches!(taken, Err(Refused::Changed(..))) {
                        self.passed.push(edit);
                    }
                    return taken;
                }
            }
        }
        Err(Refused::Nothing)
    }

    /// Put back what stood there before an edit, whoever made it. An `undo`
    /// can be taken back as well.
    pub fn take_back(&mut self, edit: usize) -> Result<usize, Refused> {
        let last = self.last_of(edit)?;
        match self.page.1.clone().take_back(self.edits.len(), last, &self.edits) {
            Ok(_) => self.make(What::Back(last), String::new()),
            Err((p, Why::Changed(by) | Why::Split(by))) => {
                let at = self.root(last).and_then(|root| self.now_at(root, p));
                Err(Refused::Changed(self.whose(by).to_string(), at.unwrap_or(0..0)))
            }
            Err((_, Why::Rests(_) | Why::Asks)) => Err(Refused::Nothing),
            Err((_, Why::TooLong)) => Err(Refused::TooLong),
        }
    }

    /// Would `take_back` do it now?
    pub fn can_take_back(&self, edit: usize) -> bool {
        let goes = |last| self.page.1.clone().take_back(self.edits.len(), last, &self.edits).is_ok();
        self.last_of(edit).is_ok_and(goes)
    }

    /// The edit to take back, if this one is meant.
    fn last_of(&self, edit: usize) -> Result<usize, Refused> {
        let out = |i: usize| match self.page.1.fate.get(i) {
            Some(Some(Fate::Stands { back, .. })) => Some(*back),
            _ => None,
        };
        // Taken back and put in again: then the last of those is meant
        let next = |of: usize| {
            let mut later = of + 1..self.edits.len();
            later.find(|i| self.edits[*i].what == What::Back(of) && out(*i).is_some())
        };
        let mut last = edit;
        while let Some(later) = next(last) {
            last = later;
        }
        if edit == 0 || out(edit).is_none() || out(edit) != out(last) {
            return Err(Refused::Nothing);
        }
        Ok(last)
    }

    /// Make an edit that was set aside once more, on top of what stands
    /// there now.
    pub fn again(&mut self, edit: usize) -> Result<Option<usize>, Refused> {
        let (splices, lost) = self.puts(edit);
        if !lost.is_empty() {
            return Err(Refused::NotThere);
        }
        if splices.is_empty() {
            return Err(Refused::Nothing);
        }
        self.edit(self.version(), &splices)
    }

    /// The pieces of an edit, on top of what stands there now, and what has no place there
    /// any more.
    fn puts(&self, edit: usize) -> (Vec<Splice>, Vec<String>) {
        let (mut all, mut lost): (Vec<words::Change>, _) = (Vec::new(), Vec::new());
        let Some(Edit { what: What::Pieces(pieces), brings, .. }) = self.edits.get(edit).filter(|_| edit > 0) else {
            return (Vec::new(), lost);
        };
        // What is there already stays, and doesn't come twice
        let there: Vec<_> = pieces.iter().map(|piece| self.says(&piece.old, &brings[piece.new.clone()])).collect();
        let old = |piece: &Piece| match &piece.old {
            Old::These(chars) => said(chars, &self.edits),
            Old::Between(..) => String::new(),
        };
        let turns: Vec<_> = pieces.iter().map(|piece| words::turns(&old(piece), &brings[piece.new.clone()])).collect();
        let mut stands: Vec<bool> = there.iter().map(Option::is_some).collect();
        words::whole_groups(&mut stands, &turns);
        // (in whole words)
        let wanted = |piece: &Piece| {
            let new = &brings[piece.new.clone()];
            match (&piece.old, page::is_behind(piece, new, &self.edits)) {
                (Old::These(chars), _) => again::whole(chars, new, &self.edits),
                (_, Some(note)) => again::whole(&[note], &(said(&[note], &self.edits) + new), &self.edits),
                _ => new.to_string(),
            }
        };
        for (p, piece) in pieces.iter().enumerate() {
            let new = &brings[piece.new.clone()];
            let there = there[p].clone().filter(|_| stands[p]);
            let behind = page::is_behind(piece, new, &self.edits);
            let found = match &piece.old {
                Old::These(chars) if self.page.1.place(chars, &self.edits).is_some() => {
                    again::place(&self.page.1, &self.text, (chars, new), there, &self.edits)
                }
                _ if there.is_some() => there.map(|at| vec![(at, new.to_string())]),
                // (the same for a length that comes behind a note)
                Old::Between(..) if behind.is_some() => {
                    let note = behind.as_slice();
                    let new = said(note, &self.edits) + new;
                    again::place(&self.page.1, &self.text, (note, &new), None, &self.edits)
                }
                beside => {
                    let (at, sure) = self.spot(edit, p);
                    let found = match beside {
                        Old::Between(left, _) => {
                            let at = if left.is_some() { at.end } else { at.start };
                            let (at, new) = again::on_lines(&self.text, at, new);
                            Some((at..at, new))
                        }
                        Old::These(_) => {
                            sure.then(|| (words::inside(&self.text, at, &old(piece)), new.to_string()))
                        }
                    };
                    found.and_then(|(at, new)| again::beside(&self.text, at, new, false)).map(|change| vec![change])
                }
            };
            match found {
                Some(changes) => all.extend(changes),
                None => lost.push(wanted(piece)),
            }
        }
        // (an open bracket may be what they wrote)
        let closed = (0..2).all(|k| turns.iter().map(|turn| turn[k]).sum::<isize>() == 0);
        let arrows = pieces.iter().flat_map(|piece| {
            let start = piece.new.start;
            brings[piece.new.clone()].match_indices('>').map(move |(i, _)| start + i..piece.new.end)
        });
        let jumps = arrows.filter(|at| page::note_of(edit, at.start, &self.edits).is_none());
        let jumps: Vec<&str> = jumps.map(|at| again::jump(&brings[at])).collect();
        let fits = again::fits(&self.text, &all, closed) && again::keeps_arrows(&self.text, &all, &jumps);
        if lost.is_empty() && !fits {
            all.clear();
            lost = pieces.iter().map(wanted).collect();
        }
        let splice = |(at, new): words::Change| Splice { at: at.start, old: self.text[at].to_string(), new };
        (all.into_iter().map(splice).collect(), lost)
    }

    /// What the file should say, if it says something else by now, and the version
    /// that is. Whoever has written it says so (`saved`). Until then nobody can
    /// have read it there.
    pub fn unsaved(&self) -> Option<(usize, String)> {
        let differs = !self.edits.is_empty() && self.file != self.text;
        differs.then(|| (self.version(), self.text.clone()))
    }

    /// The file says this now, as the song did in this version.
    pub fn saved(&mut self, version: usize, text: String) {
        self.past.add((version, Vec::new()), &text);
        self.file = text;
    }

    /// The same, and it came there `when` the disk says.
    pub fn came(&mut self, version: usize, text: String, when: SystemTime) {
        self.saved(version, text);
        self.past.came(when);
    }

    /// Both at once, and whoever writes there next has read it.
    pub fn save(&mut self) -> Option<&str> {
        self.save_at(SystemTime::UNIX_EPOCH)
    }

    /// The same for one that has come there at this moment.
    pub fn save_at(&mut self, when: SystemTime) -> Option<&str> {
        let (version, text) = self.unsaved()?;
        self.came(version, text, when);
        Some(&self.text)
    }

    /// The same for a new file. There may have been one before, and whoever has that open can
    /// have read whatever the song has said lately.
    pub fn save_anew(&mut self, when: SystemTime) {
        self.past = self.recalled();
        self.save_at(when);
    }

    /// The file, as it was found on disk, and not half written. What an editor,
    /// a script or git has changed in it becomes an edit. It is compared with
    /// the closest text that was in the file since it was last changed that
    /// way, and with what it was changed to: an older copy doesn't take back
    /// what others have done meanwhile, and saved again as it was it changes
    /// nothing (None, though `unsaved` then has something to write). If it was set
    /// aside, though, it is made `again`. Another song altogether replaces what is
    /// there now.
    pub fn outside(&mut self, file: &str) -> Result<Option<usize>, Refused> {
        self.outside_at(file, SystemTime::now())
    }

    /// The same for a file that was saved `when` the disk says: what had only just come into
    /// it then, nobody had read.
    pub fn outside_at(&mut self, file: &str, when: SystemTime) -> Result<Option<usize>, Refused> {
        if self.edits.is_empty() || file == self.file {
            return Ok(None);
        }
        let made = self.found(file, Some(when))?;
        if file == self.text {
            self.saved(self.version(), file.to_string());
        } else {
            self.file = file.to_string();
        }
        Ok(made)
    }

    /// The same for what somebody wrote where the file stood before it was given the
    /// text it has now. This is the `hash` of what had been read there: they can't have
    /// read a later one, only what has been written there since. But whoever writes in the
    /// file next has, and doesn't know of this yet.
    pub fn outside_before(&mut self, file: &str, stood: u64) -> Result<Option<usize>, Refused> {
        self.found_before(file, stood, false)
    }

    /// The same for what was left there by a program that was killed. Its song may have
    /// known less than ours did by then.
    pub fn outside_left(&mut self, file: &str, stood: u64) -> Result<Option<usize>, Refused> {
        self.found_before(file, stood, true)
    }

    fn found_before(&mut self, file: &str, stood: u64, left: bool) -> Result<Option<usize>, Refused> {
        if self.edits.is_empty() || file == self.file {
            return Ok(None);
        }
        let mut past = match self.late.take() {
            Some((what, past)) if what == stood => past,
            _ => match self.past.up_to(stood).map(|past| self.older.and(&past)).or_else(|| self.recalled().up_to(stood)) {
                Some(past) => self.with_what_came(past, file),
                None => return Ok(None),
            },
        };
        if left {
            past = Unheard::by(self, called(&self.me)).less(past, file);
        }
        let mut made = Ok(None);
        let (mut knew, text) = past.closest(file).unzip();
        // (whoever had the file before us may have heard it already)
        if text.map_or(true, |text| text != file) {
            let now = std::mem::replace(&mut self.past, past.clone());
            let before = (std::mem::take(&mut self.older), std::mem::take(&mut self.mixed));
            made = self.found(file, None);
            (self.older, self.mixed) = before;
            let read = std::mem::replace(&mut self.past, now);
            if let (Ok(Some(_)), Some(new)) = (&made, read.last()) {
                past.add(new.clone(), file);
                knew = Some(new.clone());
            }
        }
        // It may have stood in the song's file itself for an instant, and whoever read it
        // then goes on from there. (What the file says now stays the last of them.)
        if let Some(knew) = knew.filter(|_| made.is_ok()) {
            let now = self.past.pop();
            self.past.add(knew, file);
            now.into_iter().for_each(|(knew, text)| self.past.add(knew, &text));
        }
        self.late = Some((stood, past));
        made
    }

    /// What has come in from the file since may have been written in the old one, by the
    /// same one who has now written this there: if that explains more of it.
    fn with_what_came(&self, mut past: Past, file: &str) -> Past {
        let since = past.last().map_or(0, |(version, _)| *version);
        for edit in (since..self.version()).filter(|edit| called(self.who(*edit)) == called(&self.me)) {
            let Some((best, text)) = past.closest(file) else { break };
            let (version, mut also) = best.clone();
            if edit < version || also.contains(&edit) {
                continue;
            }
            also.push(edit);
            also.sort();
            let more = self.page_in(version, &also).text(&self.edits);
            // (of two that are as close it takes the last)
            let mut both = Past::default();
            both.add((version, also.clone()), &more);
            both.add(best.clone(), &text);
            if both.closest(file).is_some_and(|(knew, _)| knew != best) {
                past.add((version, also), &more);
            }
        }
        past
    }

    /// The text it began with.
    fn began(&self) -> &str {
        self.edits.first().map_or("", |edit| edit.brings.as_str())
    }

    /// Does the song remember the text with this `hash`? Without it nobody can tell
    /// what somebody has changed who had read that one.
    pub fn remembers(&self, stood: u64) -> bool {
        self.past.has(stood) || self.recalled().has(stood)
    }

    /// Does the file leave nothing of the song, or next to nothing? An editor that has
    /// tripped writes that as well as somebody who means it. Whoever saves the same
    /// once more, or nearly the same, means it.
    pub fn takes_all(&self, file: &str) -> bool {
        let is_blank = |text: &str| text.trim().is_empty();
        if is_blank(&self.text) {
            return false;
        }
        if let Some((_, text)) = self.past.closest(file) {
            return is_blank(file) && !is_blank(&text);
        }
        // (a song that has only grown a lot has little in common with it either)
        let (stays, all, _) = past::heard_in_both(&self.text, file);
        stays * 4 <= all
    }

    /// Set aside what somebody has written in the file, for everyone to see, and the song
    /// stays. Found there once more, it counts (`outside`). `late`: it was written where
    /// the file stood before, as in `outside_before`.
    pub fn ask(&mut self, file: &str, late: bool) -> Result<Option<usize>, Refused> {
        if file.len() > LONGEST_SONG {
            return Err(Refused::TooLong);
        }
        // (whoever had the file before us may have asked already)
        if late && self.edits.iter().any(|edit| edit.asks && edit.brings == file) {
            return Ok(None);
        }
        let all = self.page.1.standing(0..self.text.len()).into_iter().map(|(_, chars)| chars).collect();
        let what = What::Pieces(vec![Piece { old: Old::These(all), new: 0..file.len() }]);
        let version = self.version();
        let made = self.put_in(what, file.to_string(), true)?;
        self.missed.clear();
        if !late {
            // (whoever goes on from what stood there before hasn't read this)
            self.older = self.older.and(&std::mem::take(&mut self.past));
            self.file = file.to_string();
        }
        // (what the file says now stays the last that somebody can have read)
        let now = self.past.pop();
        self.past.add((version, vec![made]), file);
        now.into_iter().for_each(|(knew, text)| self.past.add(knew, &text));
        Ok(Some(made))
    }

    /// Somebody called this has written `file` from a text that nobody knows any more, for
    /// their program was killed. It may be one that the song never said (live/unheard.rs). So
    /// this is the song without what the file doesn't show: from a text that is too old they
    /// only seem to bring what the song has already, but from one that is too new they would
    /// take something back. This gives its hash, for `outside_left`. None: they have changed
    /// nothing lately, or perhaps they had missed more than this goes back to.
    pub fn read_by(&mut self, name: &str, file: &str) -> Option<u64> {
        if !self.lately().any(|version| called(self.who(version - 1)) == name) {
            return None;
        }
        let unheard = Unheard::by(self, name);
        let past = unheard.less(self.all_of_it(), file);
        if !unheard.is_sure(&past, file) {
            return None;
        }
        let (knew, text) = past.closest(file)?;
        let mut read = Past::default();
        read.add(knew, &text);
        let stood = hash(text.as_bytes());
        self.late = Some((stood, read));
        Some(stood)
    }

    /// The lines of the song that this text hasn't got, each with who wrote there last. (What
    /// it began with is nobody's.)
    pub fn lacks(&self, file: &str) -> Vec<(String, String)> {
        let who = |(at, line): (usize, &str)| {
            let last = self.page.1.standing(at..at + line.len()).iter().map(|(_, c)| c.by).max();
            (self.whose(last.unwrap_or(0)).to_string(), line.to_string())
        };
        lines_beyond(&self.text, file).into_iter().map(who).collect()
    }

    fn found(&mut self, file: &str, when: Option<SystemTime>) -> Result<Option<usize>, Refused> {
        if file.len() > LONGEST_SONG {
            return Err(Refused::TooLong);
        }
        let now = || ((self.version(), Vec::new()), self.text.clone());
        // (what was only asked never stood in the song: it's meant now, as it is)
        let stood = |((_, also), _): &(Knew, String)| !also.last().is_some_and(|last| self.edits[*last].asks);
        let read = self.read_for(file, when).filter(stood);
        let is_known = read.is_some();
        let ((version, mut also), old) = read.unwrap_or_else(now);
        let is_new = |edit: &usize| !also.contains(edit) && self.edits[*edit].who != self.me;
        self.missed = (version..self.version()).filter(is_new).collect();
        let made = match also.last().copied().filter(|edit| self.is_aside(*edit)) {
            Some(aside) if old == file => self.again(aside).unwrap_or(None),
            _ => self.make_it_say(file, version, &also)?,
        };
        if let Some(made) = made {
            also.push(made);
            let knew = (version, also);
            // (another song, and nobody goes on from what stood there before)
            (self.older, self.mixed) = if is_known { self.older_with(made, &knew) } else { Default::default() };
            self.past = Past::default();
            self.past.add(knew, file);
        }
        Ok(made)
    }

    /// All that this text changes in the page I had with these edits. If that changes
    /// something that was set aside by now, or only seemed to be in until others were
    /// heard, all that was set aside is still wanted, and one change with it.
    fn make_it_say(&mut self, file: &str, version: usize, also: &[usize]) -> Result<Option<usize>, Refused> {
        let knew = |i: usize| i < version || also.binary_search(&i).is_ok();
        let mut found = self.missing(&self.page_with(knew, |_| true), file)?;
        let rests = |piece: &Piece| match &piece.old {
            Old::These(chars) => chars.iter().any(|c| self.is_aside(c.by)),
            Old::Between(left, right) => [left, right].iter().all(|c| c.is_some_and(|c| self.is_aside(c.by))),
        };
        if found.0.iter().any(rests) {
            found = self.missing(&self.page_with(knew, |i| !self.is_aside(i)), file)?;
        }
        if found.0.is_empty() {
            return Ok(None);
        }
        self.make(What::Pieces(found.0), found.1).map(Some)
    }

    /// What this text has that the page hasn't, and the song neither: what it says there
    /// already is no change, for whoever wants it has it.
    fn missing(&self, page: &Page, file: &str) -> Result<(Vec<Piece>, String), Refused> {
        let text = page.text(&self.edits);
        let all = Splice { at: 0, old: text.clone(), new: file.to_string() };
        let mut changes = words::changes(&text, &[all]).ok_or(Refused::NotThere)?;
        let old: Vec<Old> = changes.iter().map(|(range, _)| page.old(&text, range.clone())).collect();
        let there: Vec<_> = old.iter().zip(&changes).map(|(old, (_, new))| self.says(old, new)).collect();
        // (a line that is moved may stand there by now. But then it's the same that is taken out
        // where it stood before, so it has to come in again)
        let goes = |(old, there): (&Old, &Option<Range<usize>>)| match old {
            Old::These(chars) if there.is_none() => self.page.1.place(chars, &self.edits).filter(|(_, sure)| *sure),
            _ => None,
        };
        let goes: Vec<Range<usize>> = old.iter().zip(&there).filter_map(goes).map(|(at, _)| at).collect();
        let stays = |at: Range<usize>| !goes.iter().any(|gone| gone.start < at.end && at.start < gone.end);
        let is_there = |(old, at): (&Old, Option<Range<usize>>)| match old {
            Old::These(_) => at.is_some(),
            Old::Between(..) => at.is_some_and(stays),
        };
        let mut there: Vec<bool> = old.iter().zip(there).map(is_there).collect();
        let turns: Vec<_> = changes.iter().map(|(range, new)| words::turns(&text[range.clone()], new)).collect();
        words::whole_groups(&mut there, &turns);
        let mut there = there.into_iter();
        changes.retain(|_| there.next() == Some(false));
        Ok(page.edit(&text, changes))
    }

    fn is_aside(&self, edit: usize) -> bool {
        matches!(self.page.1.fate.get(edit), Some(Some(Fate::Aside(..))))
    }

    /// Where the song says already what somebody wants instead of this, or in between.
    fn says(&self, old: &Old, new: &str) -> Option<Range<usize>> {
        let place = |chars: &[Chars]| self.page.1.place(chars, &self.edits).map(|(at, _)| at);
        let (left, right) = match old {
            Old::These(chars) => return place(chars).filter(|at| self.text[at.clone()] == *new),
            Old::Between(left, right) => (left, right),
        };
        let from = left.map_or(Some(0), |c| place(&[c]).map(|at| at.end))?;
        let to = right.map_or(Some(self.text.len()), |c| place(&[c]).map(|at| at.start))?;
        let there = self.text.get(from..to)?;
        // (beside others a new line is only the same if it is a whole one)
        let whole = |i: usize| new.ends_with('\n') && (i == 0 || there.as_bytes()[i - 1] == b'\n');
        let (i, _) = there.match_indices(new).find(|(i, _)| there == new || whole(*i))?;
        Some(from + i..from + i + new.len())
    }

    /// The text from which somebody has made this: the closest that has stood in the file.
    /// Only if one that never did is closer, they had read the last save.
    fn read_for(&self, file: &str, when: Option<SystemTime>) -> Option<(Knew, String)> {
        let all = self.older.and(&self.past);
        let best = all.closest_at(file, when)?;
        let (Some((knew, text)), Some((nearest, there))) = (self.mixed.closest(file), all.closest(file)) else {
            return Some(best);
        };
        // (of two that are as close it takes the last)
        let mut both = Past::default();
        both.add(knew.clone(), &text);
        both.add(nearest, &there);
        both.closest(file).filter(|(closest, _)| *closest == knew).or(Some(best))
    }

    /// What is `older` once this edit was made in the file, and what is `mixed`: whoever
    /// saves something like that knew what the file says now, and what is in it besides.
    fn older_with(&self, made: usize, now: &Knew) -> (Past, Past) {
        let (mut older, mut mixed) = (Past::default(), Past::default());
        let all: Vec<_> = self.older.and(&self.past).all().collect();
        for ((version, mut also), text, came) in all.into_iter().rev().take(LATELY).rev() {
            // (what was only asked never stood in the song)
            if !self.lately().contains(&version) || also.iter().any(|edit| self.edits[*edit].asks) {
                continue;
            }
            also.push(made);
            let most = version.max(now.0);
            let mut both: Vec<usize> = also.iter().chain(&now.1).copied().filter(|edit| *edit >= most).collect();
            both.sort();
            both.dedup();
            mixed.add((most, both), &self.page_in(version, &also).text(&self.edits));
            older.add((version, also), &text);
            came.into_iter().for_each(|when| older.came(when));
        }
        (older, mixed)
    }

    /// The versions that are quick to go back to.
    fn lately(&self) -> std::ops::RangeInclusive<usize> {
        let known = self.order[..self.early.0].iter().max().map_or(1, |last| last + 1);
        known.max(self.version().saturating_sub(LATELY)).max(1)..=self.version()
    }

    /// Has the song said this lately, to me or to somebody who hadn't heard of my
    /// last edits by then?
    pub fn has_said(&self, text: &str) -> bool {
        self.lately().rev().any(|version| {
            let own = (*self.lately().start()..version).rev().filter(|i| self.edits[*i].who == self.me);
            let unheard: Vec<usize> = own.take(4).collect();
            (0..=unheard.len()).any(|n| {
                let first = if n == 0 { version } else { unheard[n - 1] };
                let others: Vec<usize> = (first..version).filter(|i| !unheard[..n].contains(i)).collect();
                self.page_in(first, &others).text(&self.edits) == text
            })
        })
    }

    /// Whoever has the file open may have any of these.
    fn recalled(&self) -> Past {
        let mut past = Past::default();
        for version in self.lately() {
            let text = self.page_in(version, &[]).text(&self.edits);
            past.add((version, Vec::new()), &text);
        }
        past
    }

    /// The song as it is now, and nothing else. Whoever may have had a later edit without an
    /// earlier one is found from here: from an older text the later one would look new.
    fn all_of_it(&self) -> Past {
        let mut past = Past::default();
        past.add((self.version(), Vec::new()), &self.text);
        past
    }

    /// The file says this, as the song did a while ago. (`unsaved` has something to
    /// write then.)
    pub fn is_behind(&mut self, file: &str) {
        self.past = self.recalled();
        // (whoever writes there next has read this last, and nothing later)
        if let Some((knew, _)) = self.past.closest(file).filter(|(_, text)| text == file) {
            self.past.add(knew, file);
        }
        self.file = file.to_string();
    }

    /// The song as it is now, for `place`.
    pub fn copy(&self) -> Self {
        let (edits, order, makers) = (self.edits.clone(), self.order.clone(), self.makers.clone());
        let (page, early, text) = (self.page.clone(), self.early.clone(), self.text.clone());
        Self { edits, order, makers, page, early, text, ..Self::join(&self.me) }
    }

    /// The song's file, found by somebody who hasn't written it, and the song hasn't said
    /// this lately. It may be from last week. In a long song that takes seconds, so do it with
    /// a copy: others may have to wait for the song itself.
    pub fn place(&self, file: &str) -> Placed {
        let (read, is_sure) = unheard::read_in_the_file(self, file);
        Placed { read: read.closest(file), is_sure }
    }

    /// Take over that file. Unless something new is in it, `unsaved` has the song to write
    /// there.
    pub fn adopt(&mut self, file: &str, Placed { read, is_sure }: Placed) -> Adopted {
        self.past = self.recalled();
        // (whoever has the file open goes on from there)
        read.iter().for_each(|(knew, text)| self.past.add(knew.clone(), text));
        let what = match read {
            _ if self.past.closest(file).is_none() => Adopted::Another,
            Some((_, text)) if text == file => Adopted::Behind,
            _ if is_sure => Adopted::New,
            _ => Adopted::Unclear,
        };
        self.file = if what == Adopted::Behind { file.to_string() } else { String::new() };
        if what == Adopted::Unclear {
            self.is_unclear(file);
        }
        what
    }

    /// Is this made of a file that nobody could place? Somebody may still have that open, and
    /// what it lacks would go out of the song.
    pub fn is_from_unclear(&self, file: &str) -> bool {
        let Some(unclear) = self.unclear.as_ref().filter(|_| !file.trim().is_empty()) else { return false };
        let mut both = Past::default();
        if let Some((knew, text)) = self.older.and(&self.past).closest(file) {
            both.add(knew, &text);
        }
        // (of two that are as close it takes the last)
        both.add((0, Vec::new()), unclear);
        both.closest(file).is_some_and(|((version, _), _)| version == 0)
    }

    /// The file says this and nobody can place it. `unsaved` has the song to write there.
    pub fn is_unclear(&mut self, file: &str) {
        self.unclear = Some(file.to_string());
        self.file = file.to_string();
    }

    /// Every edit that was set aside, in everyone's order.
    pub fn aside(&self) -> Vec<Aside> {
        let mut all = Vec::new();
        for i in &self.order {
            let Some(Some(Fate::Aside(p, why))) = self.page.1.fate.get(*i).copied() else { continue };
            let edit = &self.edits[*i];
            let (at, _) = self.spot(*i, p);
            let (puts, lost) = self.puts(*i);
            let wanted = match &edit.what {
                What::Pieces(pieces) => edit.brings[pieces[p].new.clone()].to_string(),
                What::Back(_) => String::new(),
            };
            let (Why::Changed(by) | Why::Split(by) | Why::Rests(by)) = why else {
                let why = match edit.asks {
                    true => "that takes the whole song away, and only counts if it's saved once more",
                    false => "the song would be too long",
                };
                let (by, why, asks) = (String::new(), why.to_string(), edit.asks);
                all.push(Aside { edit: *i, who: edit.who.clone(), at, wanted, puts, lost, by, why, asks });
                continue;
            };
            // Who brought what stands there now
            let now = self.page.1.standing(at.clone()).iter().map(|(_, c)| c.by).find(|by| *by != 0);
            let by = self.whose(if let Why::Changed(by) = why { now.unwrap_or(by) } else { by }).to_string();
            let why = match why {
                Why::Changed(_) => format!("{} was first", called(&by)),
                Why::Split(_) => format!("{} put something in the middle of it", called(&by)),
                _ => format!("it builds on an edit by {} that was set aside", called(&by)),
            };
            all.push(Aside { edit: *i, who: edit.who.clone(), at, wanted, puts, lost, by, why, asks: false });
        }
        all
    }

    /// What the edits from this version on have done, whoever made them, in the
    /// order they came. Those that were set aside are in `aside`.
    pub fn changes(&self, since: usize) -> Vec<Change> {
        let of = |edit: usize| {
            let Fate::Stands { root, back } = self.page.1.fate.get(edit).copied().flatten()? else { return None };
            let both = self.edits[root].both(root);
            let (mut at, mut gone) = (Vec::new(), Vec::new());
            for pair in both.chunks(2) {
                let (old, now) = if back { (&pair[1], &pair[0]) } else { (&pair[0], &pair[1]) };
                let place = self.page.1.place(if now.is_empty() { old } else { now }, &self.edits);
                at.extend(place.map(|(at, _)| at));
                gone.push(said(old, &self.edits));
            }
            // (what the song began with is nobody's)
            let stands = at.iter().flat_map(|at| self.page.1.standing(at.clone())).filter(|(_, c)| c.by != 0);
            let wrote = stands.map(|(from, c)| (from..from + c.to - c.from, self.whose(c.by).to_string())).collect();
            let who = self.edits[edit].who.clone();
            Some(Change { edit, yours: who == self.me, who, at, gone, wrote })
        };
        (since.max(1)..self.edits.len()).filter_map(of).collect()
    }

    /// What others had changed by then, and whoever wrote in the file last didn't have it.
    /// Or they had it and took it back: from the file nobody can tell.
    pub fn missed(&self) -> &[usize] {
        &self.missed
    }

    /// An edit as every song of the same people knows it: its maker, and its number among
    /// theirs.
    pub fn signed(&self, edit: usize) -> Option<(String, usize)> {
        self.edits.get(edit).map(|edit| (edit.who.clone(), edit.n))
    }

    /// The edit that is signed so, if I have it.
    pub fn signed_so(&self, (who, n): &(String, usize)) -> Option<usize> {
        self.makers.get(who)?.get(n.checked_sub(1)?).copied()
    }

    /// Of these edits, which a save in the file didn't know: what stands just as it was made,
    /// so that `put_back` can bring what the save had. What was done at one place goes
    /// together, whoever did it, or something would come back that nobody had.
    pub fn stays(&self, missed: &[usize]) -> Vec<Stays> {
        let Some(first) = missed.iter().min() else { return Vec::new() };
        let mut all = self.changes(*first);
        all.retain(|change| missed.contains(&change.edit));
        // (what was put in and taken out again might as well never have been)
        let mut out = Vec::new();
        for change in &all {
            match self.edits[change.edit].what {
                What::Back(of) if missed.contains(&of) && !out.contains(&of) => out.extend([of, change.edit]),
                _ => {}
            }
        }
        let touch = |a: &[Range<usize>], b: &[Range<usize>]| {
            a.iter().any(|a| b.iter().any(|b| a.start <= b.end && b.start <= a.end))
        };
        let mut places: Vec<(Vec<usize>, Vec<Range<usize>>)> = Vec::new();
        for change in all.into_iter().filter(|change| !out.contains(&change.edit)) {
            let (mut edits, mut at) = (vec![change.edit], change.at);
            places.retain(|place| {
                let meets = touch(&place.1, &at);
                if meets {
                    edits.extend(&place.0);
                    at.extend(place.1.iter().cloned());
                }
                !meets
            });
            places.push((edits, at));
        }
        // (if the save had something else there, that was set aside, and is said already)
        let aside = self.aside();
        let had_another = |(edits, at): &(Vec<usize>, Vec<Range<usize>>)| {
            aside.iter().any(|aside| edits.iter().all(|edit| *edit < aside.edit) && touch(&[aside.at.clone()], at))
        };
        let mut stays: Vec<Stays> = Vec::new();
        for (edits, at) in places.into_iter().filter(|place| !had_another(place) && self.without(&place.0).is_some()) {
            let mut makers: Vec<String> = edits.iter().map(|edit| self.who(*edit).to_string()).collect();
            makers.sort();
            makers.dedup();
            match stays.iter_mut().find(|stays| stays.makers == makers) {
                Some(stays) => {
                    stays.edits.extend(edits);
                    stays.at.extend(at);
                }
                None => stays.push(Stays { makers, edits, at }),
            }
        }
        stays
    }

    /// The text as if these edits had never been. None: somebody has changed since what one of
    /// them did.
    fn without(&self, edits: &[usize]) -> Option<String> {
        let mut page = self.page.1.clone();
        // (the last one first: it may have changed what another one brought)
        for edit in self.order.iter().rev().filter(|edit| edits.contains(edit)) {
            page.take_back(self.edits.len(), self.last_of(*edit).ok()?, &self.edits).ok()?;
        }
        Some(page.text(&self.edits))
    }

    /// What stood there before these edits, all of it as one edit of mine. If somebody has
    /// changed it since, nothing happens.
    pub fn put_back(&mut self, edits: &[usize]) -> Result<Option<usize>, Refused> {
        let text = self.without(edits).ok_or(Refused::Nothing)?;
        let all = Splice { at: 0, old: self.text.clone(), new: text };
        self.edit(self.version(), &[all])
    }

    /// Where piece `p` of an edit is in the text, or would have been, and whether that is
    /// sure.
    fn spot(&self, mut i: usize, mut p: usize) -> (Range<usize>, bool) {
        let mut sure = true;
        loop {
            let (chars, on) = match &self.edits[i].what {
                What::Pieces(pieces) => {
                    let chars = pieces.get(p).map_or(Vec::new(), Piece::chars);
                    let on = chars.first().map(|c| c.by);
                    (chars, on)
                }
                What::Back(of) => match self.root(*of) {
                    Some(root) => return (self.now_at(root, p).unwrap_or(0..0), sure),
                    None => (Vec::new(), Some(*of)),
                },
            };
            if let Some((range, found)) = self.page.1.place(&chars, &self.edits) {
                return (range, sure && found);
            }
            // It rests on one that was set aside, and is where that would be: on all of one
            // of its pieces, or only near it
            match on.and_then(|on| Some((on, self.page.1.fate.get(on).copied().flatten()?))) {
                Some((on, Fate::Aside(q, _))) => {
                    let of = match (&self.edits[on].what, chars.first()) {
                        (What::Pieces(all), Some(c)) => {
                            all.iter().enumerate().find(|(_, piece)| piece.new.contains(&c.from))
                        }
                        _ => None,
                    };
                    let is_all = |new: &Range<usize>| chars[..] == [Chars { by: on, from: new.start, to: new.end }];
                    sure &= of.is_some_and(|(_, piece)| is_all(&piece.new));
                    (i, p) = (on, of.map_or(q, |(q, _)| q));
                }
                _ => return (0..0, false),
            }
        }
    }

    /// The edit whose pieces this one put in or took out.
    fn root(&self, edit: usize) -> Option<usize> {
        match self.page.1.fate.get(edit).copied().flatten()? {
            Fate::Stands { root, .. } => Some(root),
            Fate::Aside(..) => None,
        }
    }

    /// Where piece `p` of it is now, whether it is in or out.
    fn now_at(&self, root: usize, p: usize) -> Option<Range<usize>> {
        let both = self.edits[root].both(root);
        let both: Vec<Chars> = both.into_iter().skip(2 * p).take(2).flatten().collect();
        self.page.1.place(&both, &self.edits).map(|(at, _)| at)
    }

    /// Who wrote what in this part of the text: the places, each with its
    /// edit. What was there from the start is left out.
    pub fn writers(&self, range: Range<usize>) -> Vec<(Range<usize>, usize)> {
        let parts = self.page.1.standing(range).into_iter().filter(|(_, c)| c.by != 0);
        parts.map(|(at, c)| (at..at + c.to - c.from, c.by)).collect()
    }

    /// The same for all of the text, with the names: what somebody wrote in one piece
    /// is one.
    pub fn written(&self) -> Vec<(Range<usize>, String)> {
        let mut all: Vec<(Range<usize>, String)> = Vec::new();
        for (at, edit) in self.writers(0..self.text().len()) {
            let who = self.who(edit);
            match all.last_mut() {
                Some((last, same)) if last.end == at.start && same == who => last.end = at.end,
                _ => all.push((at, who.to_string())),
            }
        }
        all
    }

    /// Somebody is there. The number stands for them from now on.
    pub fn connect(&mut self) -> usize {
        self.linked += 1;
        self.links.insert(self.linked, Link { lines: vec![self.hello()], ..Link::default() });
        self.linked
    }

    /// Nothing more comes from them. If they didn't say goodbye the way is
    /// broken, and this is who may come back.
    pub fn leave(&mut self, link: usize) -> Option<String> {
        let who = self.links.remove(&link).map(|link| link.who).filter(|who| !who.is_empty());
        self.tell_who_is_here();
        who
    }

    /// Is there still somebody? (`hear` ends it when they say goodbye, or
    /// something that isn't so.)
    pub fn is_linked(&self, link: usize) -> bool {
        self.links.contains_key(&link)
    }

    /// Have I heard all that somebody knew when they came?
    pub fn is_told(&self) -> bool {
        self.links.values().any(|link| link.ready)
    }

    /// Those right beside me who have told me all they know.
    pub fn neighbours(&self) -> impl Iterator<Item = &str> {
        self.links.values().filter(|link| link.ready).map(|link| link.who.as_str())
    }

    /// Everyone who can be reached, however far away.
    pub fn here(&self) -> Vec<String> {
        self.reach(0).into_keys().collect()
    }

    /// I'm closing the song. The last line for everybody.
    pub fn goodbye(&mut self) {
        self.links.values_mut().for_each(|link| link.lines.push("bye".to_string()));
    }

    /// What they should hear next.
    pub fn lines(&mut self, link: usize) -> Vec<String> {
        self.links.get_mut(&link).map_or(Vec::new(), |link| std::mem::take(&mut link.lines))
    }

    /// One line from them, or many. If one is refused the link is gone with
    /// it, and what they said before that stays.
    ///
    /// Who was away for long has a lot to hear, and the later in a song, the
    /// longer a line takes. After 10000 edits ten lines take 9 ms in a small
    /// song and 22 ms in the longest, a hundred 20 and 45 ms, and all of them
    /// at once 1 to 2 s. So a window gives it about ten lines per picture.
    pub fn hear(&mut self, link: usize, lines: &str) -> Result<(), Refused> {
        let heard = lines.lines().try_for_each(|line| self.take(link, line));
        if heard.is_err() {
            self.links.remove(&link);
        }
        self.tell_who_is_here();
        self.send();
        self.settle();
        heard
    }

    /// The text it all begins with: an edit too, of an empty page.
    fn begin(&mut self, text: &str) -> Result<(), Refused> {
        if text.len() > LONGEST_SONG {
            return Err(Refused::TooLong);
        }
        let what = What::Pieces(vec![Piece { old: Old::Between(None, None), new: 0..text.len() }]);
        let brings = text.to_string();
        self.keep(Edit { count: 0, who: String::new(), n: 1, what, brings, asks: false }, text.len())
    }

    /// An edit of my own.
    fn make(&mut self, what: What, brings: String) -> Result<usize, Refused> {
        self.put_in(what, brings, false)
    }

    fn put_in(&mut self, what: What, brings: String, asks: bool) -> Result<usize, Refused> {
        let n = self.makers.get(&self.me).map_or(0, Vec::len) + 1;
        let edit = Edit { count: LATER, who: self.me.clone(), n, what, brings, asks };
        let long = self.line(&edit).len();
        if long > LONGEST_LINE {
            return Err(Refused::TooLong);
        }
        self.keep(edit, long)?;
        self.send();
        self.settle();
        Ok(self.edits.len() - 1)
    }

    fn keep(&mut self, edit: Edit, bytes: usize) -> Result<(), Refused> {
        if self.edits.len() >= MOST_EDITS || self.bytes + bytes > MOST_BYTES {
            return Err(Refused::Full);
        }
        self.bytes += bytes;
        if edit.count < LATER {
            self.highest = self.highest.max(edit.count);
        }
        let place = |e: &Edit| (e.count, e.who.clone(), e.n);
        let at = self.order.partition_point(|i| place(&self.edits[*i]) < place(&edit));
        if at < self.early.0 {
            self.early = (0, Page::default());
        }
        if at < self.page.0 {
            self.page = self.early.clone();
        }
        self.order.insert(at, self.edits.len());
        self.makers.entry(edit.who.clone()).or_default().push(self.edits.len());
        self.edits.push(edit);
        Ok(())
    }

    /// If somebody hears it, what I did alone gets its count and goes out.
    fn send(&mut self) {
        if !self.links.values().any(|link| link.ready) {
            return;
        }
        let from = self.order.partition_point(|i| self.edits[*i].count < LATER);
        for i in self.order[from..].to_vec() {
            self.highest += 1;
            self.edits[i].count = self.highest;
            self.tell(&self.line(&self.edits[i]), 0);
        }
    }

    /// Say it to everyone but the one it came from.
    fn tell(&mut self, line: &str, from: usize) {
        for (_, link) in self.links.iter_mut().filter(|(id, link)| link.open && **id != from) {
            link.lines.push(line.to_string());
        }
    }

    /// Bring page and text up to date.
    fn settle(&mut self) {
        if self.edits.is_empty() {
            return;
        }
        let all = self.order.len();
        self.order[self.page.0..].iter().for_each(|i| self.page.1.apply(*i, &self.edits));
        self.page.0 = all;
        if all > self.early.0 + 2 * LATELY {
            self.order[self.early.0..all - LATELY].iter().for_each(|i| self.early.1.apply(*i, &self.edits));
            self.early.0 = all - LATELY;
        }
        self.text = self.page.1.text(&self.edits);
    }

    /// The page as it was when I knew only the first so many edits, and these.
    /// Those I had not sent yet came last then, and their counts say the same
    /// now.
    fn page_in(&self, version: usize, also: &[usize]) -> Page {
        self.page_with(|i| i < version || also.binary_search(&i).is_ok(), |_| true)
    }

    /// The page with the edits somebody knew, or those of them that `count`.
    fn page_with(&self, knew: impl Fn(usize) -> bool, count: impl Fn(usize) -> bool) -> Page {
        self.page_from(&self.early, knew, count)
    }

    /// The same, if this is the page after the first so many of `order`.
    fn page_from(
        &self,
        (done, early): &(usize, Page),
        knew: impl Fn(usize) -> bool,
        count: impl Fn(usize) -> bool,
    ) -> Page {
        // If it's not long ago, most of that page is there. (What was set aside in it
        // did nothing to it.)
        let all = self.order[..*done].iter().all(|i| knew(*i));
        let (done, mut page) = if all { (*done, early.clone()) } else { (0, Page::default()) };
        self.order[done..].iter().filter(|i| knew(**i) && count(**i)).for_each(|i| page.apply(*i, &self.edits));
        page
    }
}
