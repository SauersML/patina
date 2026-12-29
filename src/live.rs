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
//   patina 4 otter.k3x9 has 27 9f3c2a11d0e45b67 lark.9q2a/4
//   song "bpm 120\ntrack bass\nC4:1 D4\n"
//   edit 5 otter.k3x9/1 | start@19 "C4" => "E4" | after start@26 "\n" before end => "R:2\n"
//   edit 6 lark.9q2a/5 | otter.k3x9/1@0 "E4" => "F4"
//   back 7 lark.9q2a/6 of lark.9q2a/5
//   ready
//   here wren.x7f2/1
//   shown lark.9q2a/6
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
// Whoever sits before a program may be away for a week, and what goes meanwhile is told when they
// come back. So a program says what it has `shown` them, and the one that has the song's file
// writes that down. When they come again it says from which edit on nothing was shown: `unseen
// otter.k3x9/3`. And with `keep` somebody asks to hear once all that they have said is in the
// song's file. The answer is `kept`.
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
mod journal;
#[cfg(test)]
mod killed;
mod left;
mod lines;
mod page;
mod past;
mod sheet;
pub mod wish;
mod words;

pub use journal::of as journal_of;
pub use lines::hash;
use crate::hand::Splice;
use page::{said, Chars, Edit, Fate, Old, Page, Piece, What, Why};
use past::{Knew, Past, Text};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::ops::Range;
use std::time::{SystemTime, UNIX_EPOCH};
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
    /// It goes on from a text that is older than all that are known.
    Older,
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
            Refused::Older => "it goes on from a text that is too old, so nobody can tell what was changed",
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

/// A line that somebody had written, and that isn't there any more as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Went {
    /// All of it.
    pub was: String,
    /// Who had written in it.
    pub whose: Vec<String>,
    /// Who has changed it, or taken it out.
    pub by: String,
    /// Where that was, and what stands there now. None: nothing came in its place.
    pub line: usize,
    pub now: Option<String>,
}

/// Does this lack just the end of the old text, as if somebody had been stopped while they wrote
/// it? Then this is what it says with that end.
fn with_its_end(old: &str, file: &str) -> Option<String> {
    let all = Splice { at: 0, old: old.to_string(), new: file.to_string() };
    let (at, new) = words::changes(old, &[all])?.pop()?;
    let end = &old[at.clone()];
    let is_cut = at.end == old.len() && end.len() > new.len() && end.starts_with(&new);
    is_cut.then(|| format!("{}{end}", file.strip_suffix(&new).unwrap_or(file)))
}

/// How somebody has saved a text.
#[derive(Clone, Copy, Default)]
struct Saved {
    /// In nanoseconds since 1970, as the disk says.
    when: u64,
    /// In the old file that had made way for the new text with this number. None: in the file itself.
    aside: Option<u64>,
    /// They had read just what the song said after so many changes, and nothing in it is a slip.
    knew: Option<usize>,
    /// They may have been stopped while they wrote it, so a missing end is only meant once it's
    /// saved again.
    cut: bool,
}

/// What came of a text that somebody has saved.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Took {
    /// What it was made from.
    knew: Knew,
    made: Option<usize>,
    /// It's another song, and nobody goes on from what stood there before.
    other: bool,
    /// Not all of it was taken: the song has said this before, or it would take the whole song away.
    /// Saved once more it's meant.
    once: bool,
    /// The end was missing, and stays.
    cut: bool,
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
    /// It wants to hear once the song's file has all of this version. And it has told me that.
    keeps: Option<usize>,
    kept: bool,
    /// Of each maker, how many edits it has shown to whoever sits there.
    seen: BTreeMap<String, usize>,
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
    /// All that stood in the file.
    past: Past,
    /// How many new texts have come there (past.rs).
    put: u64,
    /// The `hash` of what was saved there last, if that is only meant once it's saved again.
    once: Option<u64>,
    links: BTreeMap<usize, Link>,
    linked: usize,
    /// Own edits that `undo` has said others changed.
    passed: Vec<usize>,
    /// What others had changed, and the text that came in last from the file didn't know.
    missed: Vec<usize>,
    /// How many edits the programs of each of these people have shown them so far.
    told: BTreeMap<String, usize>,
    /// Of each maker the first edit that no program of mine had shown when I came.
    unseen: BTreeMap<String, usize>,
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

/// In nanoseconds since 1970.
fn nanos(when: SystemTime) -> u64 {
    when.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64)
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
            put: 0,
            once: None,
            links: BTreeMap::new(),
            linked: 0,
            passed: Vec::new(),
            told: BTreeMap::new(),
            unseen: BTreeMap::new(),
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
        for (p, piece) in pieces.iter().enumerate() {
            let new = &brings[piece.new.clone()];
            let there = there[p].clone().filter(|_| stands[p]);
            let found = match &piece.old {
                Old::These(chars) if self.page.1.place(chars, &self.edits).is_some() => {
                    again::place(&self.page.1, &self.text, (chars, new), there, &self.edits)
                }
                _ if there.is_some() => there.map(|at| vec![(at, new.to_string())]),
                beside => {
                    let (at, sure) = self.spot(edit, p);
                    let at = match beside {
                        Old::Between(Some(_), _) => Some(at.end..at.end),
                        Old::Between(None, _) => Some(at.start..at.start),
                        Old::These(_) => sure.then(|| words::inside(&self.text, at, &old(piece))),
                    };
                    at.and_then(|at| again::beside(&self.text, at, new.to_string())).map(|change| vec![change])
                }
            };
            match found {
                Some(changes) => all.extend(changes),
                None => lost.push(match &piece.old {
                    Old::These(chars) => again::whole(chars, new, &self.edits),
                    Old::Between(..) => new.to_string(),
                }),
            }
        }
        // (an open bracket may be what they wrote)
        let closed = (0..2).all(|k| turns.iter().map(|turn| turn[k]).sum::<isize>() == 0);
        if lost.is_empty() && !again::fits(&self.text, &all, closed) {
            lost = all.drain(..).map(|(_, new)| new).collect();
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
        self.has_come(version, Some(text), 0);
    }

    /// The same, and it was seen there at this moment (in nanoseconds since 1970).
    fn has_come(&mut self, version: usize, text: Option<String>, seen: u64) {
        self.past.add(Text::new((version, Vec::new()), seen, self.put), text.as_deref());
        self.file = text.unwrap_or_default();
    }

    /// Both at once, and whoever writes there next has read it.
    pub fn save(&mut self) -> Option<&str> {
        self.save_at(UNIX_EPOCH)
    }

    /// The same for one that has come there at this moment.
    pub fn save_at(&mut self, when: SystemTime) -> Option<&str> {
        let (version, text) = self.unsaved()?;
        self.put += 1;
        self.has_come(version, Some(text), nanos(when));
        Some(&self.text)
    }

    /// The file, as it was found on disk, and not half written. What an editor,
    /// a script or git has changed in it becomes an edit. It is compared with
    /// the closest text that has stood in the file, and with what it was changed to:
    /// an older copy doesn't take back what others have done meanwhile, and saved
    /// again as it was it changes nothing (None, though `unsaved` then has something
    /// to write). If it was set aside, though, it is made `again`. Another song
    /// altogether replaces what is there now.
    pub fn outside(&mut self, file: &str) -> Result<Option<usize>, Refused> {
        self.outside_at(file, SystemTime::now())
    }

    /// The same for a file that was saved `when` the disk says: what had only just come into
    /// it then, nobody had read.
    pub fn outside_at(&mut self, file: &str, when: SystemTime) -> Result<Option<usize>, Refused> {
        if self.edits.is_empty() || file == self.file {
            return Ok(None);
        }
        let took = self.takes(file, Saved { when: nanos(when), ..Saved::default() })?;
        if file == self.text {
            self.saved(self.version(), file.to_string());
        }
        Ok(took.made)
    }

    /// The same for one that was saved in the old file which had made way for the text that came there
    /// as number `put` (each `save` is one).
    pub fn outside_before(&mut self, file: &str, put: u64) -> Result<Option<usize>, Refused> {
        let how = Saved { when: nanos(SystemTime::now()), aside: Some(put), ..Saved::default() };
        self.takes(file, how).map(|took| took.made)
    }

    /// Somebody has saved this.
    fn takes(&mut self, file: &str, how: Saved) -> Result<Took, Refused> {
        if file.len() > LONGEST_SONG {
            return Err(Refused::TooLong);
        }
        self.recall_texts();
        let is_again = how.aside.is_none() && self.once == Some(hash(file.as_bytes()));
        let is_meant = how.knew.or(is_again.then_some(self.version()));
        let now = || ((self.version(), Vec::new()), self.text.clone());
        let read = if is_meant.is_some() && self.once.is_none() { None } else { self.read_for(file, how.when, how.aside)? };
        // (after a restart the file may have more of what came than anybody has written down)
        let read = read.map(|read| if how.cut { self.with_what_it_has(read, file, how.when, how.aside) } else { read });
        let (((version, also), old), other) = match read {
            // (what was only asked never stood in the song: it's meant now, as it is)
            Some(((_, also), _)) if also.last().is_some_and(|last| self.edits[*last].asks) => (now(), true),
            _ if is_meant.is_some() => (((is_meant.unwrap_or(0), Vec::new()), String::new()), false),
            Some(read) => (read, false),
            None => (now(), true),
        };
        // (the end is that of the text it was made from: what others wrote since would come in twice)
        let whole = with_its_end(&old, file).filter(|_| how.cut && is_meant.is_none());
        let (is, file, is_cut) = (file, whole.as_deref().unwrap_or(file), whole.is_some());
        let is_new = |edit: &usize| !also.contains(edit) && self.edits[*edit].who != self.me;
        self.missed = (version..self.version()).filter(is_new).collect();
        let made = match also.last().copied().filter(|edit| self.is_aside(*edit)) {
            Some(aside) if old == is => self.again(aside).unwrap_or(None),
            _ => self.make_it_say(file, version, &also)?,
        };
        let once = is_cut || made.is_none() && is_meant.is_none() && file != self.text;
        let took = Took { knew: (version, also), made, other, once, cut: is_cut };
        self.takes_in(Some(is), hash(is.as_bytes()), &took, how.when, how.aside);
        Ok(took)
    }

    /// That came of a save, now or when it was written down. (Then what it says is worked out
    /// later, if anybody needs it.)
    fn takes_in(&mut self, file: Option<&str>, is: u64, took: &Took, when: u64, aside: Option<u64>) {
        if let Some(made) = took.made {
            if took.other {
                self.past.clear();
            }
            let (version, mut also) = took.knew.clone();
            also.push(made);
            // (what was only asked isn't in the song, so nobody is taken to have read it)
            let counts = Some(made).filter(|made| !self.edits[*made].asks);
            let put = aside.map_or(self.put, |aside| aside.saturating_sub(1));
            let mut text = Text::new((version, also), when, put);
            (text.made, text.aside) = (counts, aside);
            self.past.add(text, file);
        }
        // (where the file lay aside the same text may lie twice, so it's no second save)
        if aside.is_none() {
            self.once = took.once.then_some(is);
            self.file = file.unwrap_or_default().to_string();
        }
    }

    /// The texts that stood in the file, where only the journal has told of them so far.
    fn recall_texts(&mut self) {
        let mut all = self.past.unsaid();
        all.sort_by_key(|(_, (version, _))| *version);
        let mut base = (0, Page::default());
        for (i, (version, also)) in all {
            while let Some(edit) = self.order.get(base.0).filter(|edit| **edit < version) {
                base.1.apply(*edit, &self.edits);
                base.0 += 1;
            }
            let is_all = also.is_empty() && self.order[base.0..].iter().all(|edit| *edit >= version);
            let knew = |edit| edit < version || also.contains(&edit);
            let page = if is_all { None } else { Some(self.page_from(&base, knew, |_| true)) };
            self.past.says(i, &page.as_ref().unwrap_or(&base.1).text(&self.edits));
        }
    }

    /// What it said after so many edits.
    fn text_in(&self, version: usize) -> String {
        self.page_in(version, &[]).text(&self.edits)
    }

    /// Is this known from the file, or the song itself?
    fn has_said(&mut self, text: &str) -> bool {
        self.recall_texts();
        text == self.text || self.past.same(text).is_some()
    }

    /// Can this be the same song, or is it another one?
    fn is_one_with(&self, text: &str) -> bool {
        let (same, ours, theirs) = past::heard_in_both(&self.text, text);
        text == self.text || same * 8 > ours + theirs
    }

    /// The text it began with.
    fn began(&self) -> &str {
        self.edits.first().map_or("", |edit| edit.brings.as_str())
    }

    /// Does the file leave nothing of the song, or next to nothing? An editor that has
    /// tripped writes that as well as somebody who means it. Whoever saves the same
    /// once more, or nearly the same, means it.
    pub fn takes_all(&mut self, file: &str) -> bool {
        let is_blank = |text: &str| text.trim().is_empty();
        if is_blank(&self.text) {
            return false;
        }
        self.recall_texts();
        if let Some((_, text)) = self.past.closest(file) {
            return is_blank(file) && !is_blank(&text);
        }
        // (a song that has only grown a lot has little in common with it either)
        let (stays, all, _) = past::heard_in_both(&self.text, file);
        stays * 4 <= all
    }

    /// Set aside what somebody has written in the file, for everyone to see, and the song
    /// stays. Found there once more, it counts (`outside`).
    pub fn ask(&mut self, file: &str) -> Result<Option<usize>, Refused> {
        self.asks(file, Saved { when: nanos(SystemTime::now()), ..Saved::default() }).map(|took| took.made)
    }

    /// The same, however it was saved.
    fn asks(&mut self, file: &str, how: Saved) -> Result<Took, Refused> {
        if file.len() > LONGEST_SONG {
            return Err(Refused::TooLong);
        }
        let all = self.page.1.standing(0..self.text.len()).into_iter().map(|(_, chars)| chars).collect();
        let what = What::Pieces(vec![Piece { old: Old::These(all), new: 0..file.len() }]);
        let knew = (self.version(), Vec::new());
        let made = Some(self.put_in(what, file.to_string(), true)?);
        self.missed.clear();
        let took = Took { knew, made, other: false, once: true, cut: false };
        self.takes_in(Some(file), hash(file.as_bytes()), &took, how.when, how.aside);
        Ok(took)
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
        // (between two others, the same line only counts as there if it has stood in the file: who saved
        // this can't have read it otherwise, and it was put there twice)
        let has_stood = |at: &Range<usize>| self.writers(at.clone()).iter().all(|(_, by)| self.past.has_had(*by));
        let is_there = |old: &Old, at: &Range<usize>| matches!(old, Old::These(_)) || has_stood(at);
        let says = |old: &Old, new: &str| self.says(old, new).filter(|at| is_there(old, at));
        let there: Vec<_> = old.iter().zip(&changes).map(|(old, (_, new))| says(old, new)).collect();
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
    fn read_for(&self, file: &str, when: u64, aside: Option<u64>) -> Result<Option<(Knew, String)>, Refused> {
        // (of what stood there before an old file made way nothing is known)
        if aside.is_some() && self.past.before(aside) == 0 {
            return Err(Refused::Older);
        }
        let Some((at, text)) = self.past.closest_at(file, Some(when), aside) else { return Ok(None) };
        if self.past.may_be_older(at, text == file) {
            return Err(Refused::Older);
        }
        let mixed = self.mixed(aside);
        if let Some((i, text)) = mixed.closest(file) {
            let there = self.past.closest_at(file, None, aside).map_or(String::new(), |(_, there)| there);
            // (of two that are as close it takes the last)
            let mut both = Past::default();
            both.add(Text::new((0, Vec::new()), 0, 0), Some(&text));
            both.add(Text::new((0, Vec::new()), 0, 1), Some(&there));
            if text != there && both.closest(file).is_some_and(|(i, _)| i == 0) {
                return Ok(Some((mixed.knew(i, None), text)));
            }
        }
        Ok(Some((self.past.knew(at, aside), text)))
    }

    /// The text from which somebody has made this, after a restart. What only may have stood in the file
    /// says nothing of what was read there, so it goes on from the last text that surely stood there,
    /// with each of the edits that came later and that the file has, in its place: whoever has all
    /// that an edit brought has read it. (Of two that are as close, that one.)
    fn with_what_it_has(&self, read: (Knew, String), file: &str, when: u64, aside: Option<u64>) -> (Knew, String) {
        let known = self.past.known_only();
        let Some((at, _)) = known.closest_at(file, Some(when), aside) else { return read };
        let (version, mut also) = known.knew(at, aside);
        let mut page = self.page_in(version, &also);
        let mut text = page.text(&self.edits);
        let later = self.order.iter().copied().filter(|edit| *edit >= version && !also.contains(edit));
        for edit in later.collect::<Vec<_>>() {
            // (whoever has it had what it changes, and what it was put beside)
            let had = |c: &Chars| c.by < version || also.contains(&c.by);
            let rests = match &self.edits[edit].what {
                What::Pieces(pieces) => pieces.iter().all(|piece| match &piece.old {
                    Old::These(chars) => chars.iter().all(had),
                    Old::Between(left, right) => [left, right].into_iter().flatten().all(had),
                }),
                What::Back(_) => false,
            };
            if !rests || self.edits[edit].asks || self.is_aside(edit) {
                continue;
            }
            let mut with = page.clone();
            with.apply(edit, &self.edits);
            let there = with.text(&self.edits);
            if there != text && words::has_what_came(&text, &there, file) {
                (page, text) = (with, there);
                also.push(edit);
            }
        }
        also.sort();
        let mut both = Past::default();
        both.add(Text::new((0, Vec::new()), 0, 0), Some(&read.1));
        both.add(Text::new((0, Vec::new()), 0, 1), Some(&text));
        if both.closest(file).is_some_and(|(i, _)| i == 1) {
            ((version, also), text)
        } else {
            read
        }
    }

    /// What stood there before the last save, each with what has been saved since in it. None of
    /// these ever stood there: who saves something like it has read what was saved, and has taken
    /// out something else.
    fn mixed(&self, aside: Option<u64>) -> Past {
        let mut mixed = Past::default();
        let Some((last, before)) = self.past.last_saved(aside, LATELY) else { return mixed };
        let now = self.past.knew(last, aside);
        for i in before {
            let (version, also) = self.past.knew(i, aside);
            // (what was only asked never stood in the song)
            if !self.lately().contains(&version) || also.iter().any(|edit| self.edits[*edit].asks) {
                continue;
            }
            let most = version.max(now.0);
            let mut both: Vec<usize> = also.iter().chain(&now.1).copied().filter(|edit| *edit >= most).collect();
            both.sort();
            both.dedup();
            let text = self.page_in(version, &also).text(&self.edits);
            mixed.add(Text::new((most, both), 0, i as u64), Some(&text));
        }
        mixed
    }

    /// The edits that only asked and have been taken back since.
    fn lapsed(&self) -> HashSet<usize> {
        let back = self.edits.iter().filter_map(|edit| match edit.what {
            What::Back(of) => Some(of),
            What::Pieces(_) => None,
        });
        back.filter(|of| self.edits[*of].asks).collect()
    }

    /// Everybody leaves the song's file, and nobody is left whom the saves that only asked (`asks`)
    /// have asked. So I take them back, for everyone.
    fn lapse(&mut self) {
        let lapsed = self.lapsed();
        let open: Vec<usize> = (0..self.edits.len()).filter(|i| self.edits[*i].asks && !lapsed.contains(i)).collect();
        // (an edit that takes back one that was set aside is set aside itself, and changes nothing)
        for ask in &open {
            let _ = self.make(What::Back(*ask), String::new());
        }
        self.forget_lapsed();
    }

    /// What was asked by those that have lapsed counts as asked no more (`takes_all`): saved again it
    /// asks again.
    fn forget_lapsed(&mut self) {
        let lapsed = self.lapsed();
        if lapsed.is_empty() {
            return;
        }
        self.past.forget(|(_, also)| also.iter().any(|edit| lapsed.contains(edit)));
        let edits = &self.edits;
        let was_asked = |once: &u64| lapsed.iter().any(|ask| hash(edits[*ask].brings.as_bytes()) == *once);
        self.once.take_if(|once| was_asked(once));
    }

    /// The file says this, and nothing new comes of it.
    fn stands(&mut self, text: String) {
        self.file = text;
    }

    /// The versions that are quick to go back to.
    fn lately(&self) -> std::ops::RangeInclusive<usize> {
        let known = self.order[..self.early.0].iter().max().map_or(1, |last| last + 1);
        known.max(self.version().saturating_sub(LATELY)).max(1)..=self.version()
    }

    /// Whoever has the file may have read any of these there, and nobody knows when.
    fn may_have_come(&mut self, which: impl std::ops::RangeBounds<usize>) {
        for version in self.lately().filter(|version| which.contains(version)) {
            let text = self.page_in(version, &[]).text(&self.edits);
            self.past.add(Text::new((version, Vec::new()), u64::MAX, self.put), Some(&text));
        }
    }

    /// A file that nobody has written down, beside a song that came from elsewhere: it may say any
    /// text that the song ever had, however long ago, and nobody knows when. (Each is worked out
    /// once somebody needs it.)
    fn may_have_any(&mut self) {
        for version in 1..=self.version() {
            self.past.add(Text::new((version, Vec::new()), u64::MAX, self.put), None);
        }
    }

    /// Has this a line that came into the song only after the text it is closest to (the first of
    /// those that are as close)? Then it knew more than that, and nobody can tell what it was made from.
    fn knew_more(&mut self, file: &str) -> bool {
        self.recall_texts();
        let Some(text) = self.past.first_closest(file) else { return false };
        let since = lines_beyond(&self.text, &text);
        lines_beyond(file, &text).iter().any(|(_, line)| since.iter().any(|(_, later)| later == line))
    }

    /// Is this closer to a text that nobody could place than to any that the song has had?
    fn is_from(&mut self, unclear: &str, file: &str) -> bool {
        self.recall_texts();
        let Some((_, text)) = self.past.closest(file) else { return false };
        // (of two that are as close it takes the last)
        let mut both = Past::default();
        both.add(Text::new((0, Vec::new()), 0, 0), Some(&text));
        both.add(Text::new((0, Vec::new()), 0, 1), Some(unclear));
        both.closest(file).is_some_and(|(i, _)| i == 1)
    }

    /// Every edit that was set aside, in everyone's order. (Not what only asked and has lapsed:
    /// see `lapse`.)
    pub fn aside(&self) -> Vec<Aside> {
        let lapsed = self.lapsed();
        let mut all = Vec::new();
        for i in &self.order {
            let Some(Some(Fate::Aside(p, why))) = self.page.1.fate.get(*i).copied() else { continue };
            let edit = &self.edits[*i];
            if lapsed.contains(i) || matches!(edit.what, What::Back(of) if self.edits[of].asks) {
                continue;
            }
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

    /// What no program of mine has shown yet, as far as anybody has written that down.
    fn unseen(&self) -> Vec<usize> {
        let mine = self.told.get(called(&self.me));
        let is_new = |i: &usize| match mine {
            Some(n) => i >= n,
            None => self.unseen.get(self.who(*i)).is_some_and(|n| self.edits[*i].n >= *n),
        };
        (1..self.edits.len()).filter(is_new).collect()
    }

    /// Whoever sits here has been shown the edits up to this version, and those up to `before` are
    /// known to the one at the other end of this link, who writes that down.
    fn shown(&mut self, link: Option<usize>, before: usize, version: usize) {
        self.told.insert(called(&self.me).to_string(), version);
        self.unseen.clear();
        let mut new: BTreeMap<&str, usize> = BTreeMap::new();
        for edit in &self.edits[before.max(1).min(version)..version.min(self.edits.len())] {
            let n = new.entry(&edit.who).or_default();
            *n = edit.n.max(*n);
        }
        let says: String = new.iter().map(|(who, n)| format!(" {who}/{n}")).collect();
        // (whoever has only seen the beginning says so too: what comes after it is new to them)
        let is_new = before == 0 || !says.is_empty();
        if let Some(link) = link.and_then(|link| self.links.get_mut(&link)).filter(|_| is_new) {
            link.lines.push(format!("shown{says}"));
        }
    }

    /// The lines that went with these edits (the first comes first), or came with them and went again.
    /// Only mine, and those of whoever writes in the song's own file and has no name. What I have done
    /// myself I know.
    pub(crate) fn went(&self, new: &[usize]) -> Vec<Went> {
        let is_mine = |who: &str| [called(&self.me), house::FILE].contains(&called(who));
        // Which characters each of them has taken out
        let mut takes: Vec<(usize, Chars)> = Vec::new();
        for edit in new.iter().copied().filter(|edit| called(self.who(*edit)) != called(&self.me)) {
            let Some(Fate::Stands { root, back }) = self.page.1.fate.get(edit).copied().flatten() else { continue };
            let gone = self.edits[root].both(root).into_iter().skip(usize::from(back)).step_by(2).flatten();
            takes.extend(gone.filter(|chars| is_mine(self.whose(chars.by))).map(|chars| (edit, chars)));
        }
        if takes.is_empty() {
            return Vec::new();
        }
        let mut here = BTreeMap::new();
        for (at, c) in self.page.1.standing(0..self.text.len()) {
            here.insert((c.by, c.from), (c.to, at));
        }
        let now_at = |by: usize, byte: usize| {
            let ((of, from), (to, at)) = here.range(..=(by, byte)).next_back()?;
            (*of == by && byte < *to).then(|| at + byte - from)
        };
        let line_at = |text: &str, at: usize| {
            let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
            start..text[at..].find('\n').map_or(text.len(), |i| at + i)
        };
        // What had been shown, and what was there for a while since
        let is_new = |i: usize| new.binary_search(&i).is_ok();
        let short = new.iter().filter(|edit| takes.iter().any(|(by, chars)| chars.by == **edit && by != *edit));
        let pages = short.map(|last| self.page_with(|i| i <= *last || !is_new(i), |_| true));
        let mut all: Vec<Went> = Vec::new();
        for page in std::iter::once(self.page_with(|i| !is_new(i), |_| true)).chain(pages) {
            let text = page.text(&self.edits);
            let parts = page.standing(0..text.len());
            let mut lines: BTreeMap<usize, (usize, usize, usize)> = BTreeMap::new();
            for (at, c) in &parts {
                for (edit, gone) in takes.iter().filter(|(_, t)| t.by == c.by && t.from < c.to && c.from < t.to) {
                    let bytes = gone.from.max(c.from)..gone.to.min(c.to);
                    let went = bytes.filter(|byte| !text.as_bytes()[at + byte - c.from].is_ascii_whitespace());
                    for byte in went.filter(|byte| now_at(c.by, *byte).is_none()) {
                        let mut is = at + byte - c.from;
                        while !text.is_char_boundary(is) {
                            is -= 1;
                        }
                        lines.entry(line_at(&text, is).start).or_insert((*edit, c.by, byte));
                    }
                }
            }
            for (start, (edit, by, byte)) in lines {
                let line = line_at(&text, start);
                let was = text[line.clone()].trim_end();
                let count = |text: &str| text.lines().filter(|line| line.trim_end() == was).count();
                let is_there = count(&self.text) >= count(&text);
                if is_there || all.iter().any(|went| went.was == was && went.by == self.who(edit)) {
                    continue;
                }
                let of_it: Vec<_> = parts.iter().filter(|(at, c)| *at < line.end && line.start < at + c.to - c.from).collect();
                let mut whose: Vec<String> = of_it.iter().map(|(_, c)| self.whose(c.by).to_string()).collect();
                whose.retain(|who| is_mine(who));
                whose.dedup();
                // Some of it still stands, or something came in its place
                let rest = of_it.iter().find_map(|(at, c)| {
                    let bytes = (*at).max(line.start)..(at + c.to - c.from).min(line.end);
                    let mut bytes = bytes.filter(|i| !text.as_bytes()[*i].is_ascii_whitespace());
                    bytes.find_map(|i| now_at(c.by, c.from + i - at))
                });
                let now = rest.or_else(|| self.instead(edit, by, byte));
                let place = self.page.1.place(&[Chars { by, from: byte, to: byte + 1 }], &self.edits);
                let place = now.or(place.map(|(at, _)| at.start)).unwrap_or(0);
                let n = 1 + self.text.as_bytes()[..place].iter().filter(|b| **b == b'\n').count();
                let now = now.map(|_| self.text.lines().nth(n - 1).unwrap_or("").trim_end().to_string());
                all.push(Went { was: was.to_string(), whose, by: self.who(edit).to_string(), line: n, now });
            }
        }
        all
    }

    /// Where the text is that this edit has put in the place of that character. None: it has only
    /// taken it out, or that is gone too.
    fn instead(&self, edit: usize, by: usize, byte: usize) -> Option<usize> {
        let both = self.edits[self.root(edit)?].both(self.root(edit)?);
        let has = |chars: &[Chars]| chars.iter().any(|c| c.by == by && (c.from..c.to).contains(&byte));
        let new = both.chunks(2).find_map(|pair| match (has(&pair[0]), has(&pair[1])) {
            (true, _) => Some(&pair[1]),
            (_, true) => Some(&pair[0]),
            _ => None,
        })?;
        let (at, _) = self.page.1.place(new, &self.edits).filter(|_| !said(new, &self.edits).trim().is_empty())?;
        let says = self.text.get(at.clone()).filter(|says| !says.trim().is_empty())?;
        Some(at.start + says.len() - says.trim_start().len())
    }

    /// Lines that came with this save, right beside one that it didn't know and that is nearly the
    /// same: they may be one and the same, changed twice, or by somebody who had seen the other one
    /// before anybody could know that.
    fn twins(&self, took: &Took) -> Vec<usize> {
        let Some(made) = took.made else { return Vec::new() };
        let knew = |edit: usize| edit < took.knew.0 || took.knew.1.contains(&edit);
        let mut lines: Vec<(&str, bool, bool)> = self.text.lines().map(|line| (line, false, false)).collect();
        let (mut n, mut at) = (0, 0);
        for (part, edit) in self.writers(0..self.text.len()) {
            for (i, b) in self.text.as_bytes()[at..part.end].iter().enumerate() {
                if at + i >= part.start && !b.is_ascii_whitespace() {
                    lines[n].1 |= edit == made;
                    lines[n].2 |= edit != made && !knew(edit);
                }
                n += usize::from(*b == b'\n');
            }
            at = part.end;
        }
        let words = |line: &str| -> Vec<String> {
            let words = line.split(|c: char| c.is_whitespace()).filter(|word| word.contains(char::is_alphanumeric));
            words.map(str::to_string).collect()
        };
        let is_near = |a: &str, b: &str| {
            let (a, mut b) = (words(a), words(b));
            let most = a.len().max(b.len());
            let same = a.iter().filter(|word| b.iter().position(|it| it == *word).map(|i| b.swap_remove(i)).is_some());
            2 * same.count() >= most && most > 0
        };
        let is_one = |i: &usize| {
            let (a, b) = (lines[i - 1], lines[*i]);
            (a.1 && b.2 && !b.1 || b.1 && a.2 && !a.1) && is_near(a.0, b.0)
        };
        (1..lines.len()).filter(is_one).collect()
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

    /// Ask the one at the other end to say when the song's file has all that I have told so far.
    fn asks_to_keep(&mut self, link: usize) {
        if let Some(link) = self.links.get_mut(&link) {
            (link.kept, link.lines) = (false, [std::mem::take(&mut link.lines), vec!["keep".to_string()]].concat());
        }
    }

    fn is_kept(&self, link: usize) -> bool {
        self.links.get(&link).is_some_and(|link| link.kept)
    }

    /// The song's file has everything up to this version, and so has the journal.
    fn keeps(&mut self, version: usize) {
        for link in self.links.values_mut().filter(|link| link.keeps.is_some_and(|wants| wants <= version)) {
            link.keeps = None;
            link.lines.push("kept".to_string());
        }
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
