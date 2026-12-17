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
pub(crate) mod fence;
pub mod house;
pub mod join;
#[cfg(test)]
mod hands;
mod lines;
mod page;
mod past;
mod sheet;
pub mod wish;
mod words;

pub use lines::hash;

use crate::hand::Splice;
use page::{said, Chars, Edit, Fate, Old, Page, Piece, What, Why};
use past::{knows, without, Knew, Past};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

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
    /// From this version on, what stands there is too new to have been read.
    new: usize,
    /// What the song's file may have known when it became mine, the oldest first.
    before: Vec<Knew>,
    /// The same for the old file that was last written in, and the `hash` of what stood
    /// there.
    late: Option<(u64, Past)>,
    links: BTreeMap<usize, Link>,
    linked: usize,
    /// Own edits that `undo` has said others changed.
    passed: Vec<usize>,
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
            new: usize::MAX,
            older: Past::default(),
            mixed: Past::default(),
            before: Vec::new(),
            late: None,
            links: BTreeMap::new(),
            linked: 0,
            passed: Vec::new(),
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
        self.past.add((version, Vec::new()), &text);
        self.file = text;
    }

    /// Both at once.
    pub fn save(&mut self) -> Option<&str> {
        let (version, text) = self.unsaved()?;
        self.saved(version, text);
        Some(&self.text)
    }

    /// What the song has said from this version on has only just come into its file. Whoever
    /// saves there now can hardly have read it.
    pub fn is_new_from(&mut self, version: usize) {
        self.new = version;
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
        if self.edits.is_empty() || file == self.file {
            return Ok(None);
        }
        let made = self.found(file)?;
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
        if self.edits.is_empty() || file == self.file {
            return Ok(None);
        }
        let mut past = match self.late.take() {
            Some((what, past)) if what == stood => past,
            _ => match self.past.up_to(stood).or_else(|| self.recalled().up_to(stood)) {
                Some(past) => self.with_what_came(past, file),
                None => return Ok(None),
            },
        };
        let mut made = Ok(None);
        let (mut knew, text) = past.closest(file).unzip();
        // (whoever had the file before us may have heard it already)
        if text.map_or(true, |text| text != file) {
            let now = std::mem::replace(&mut self.past, past.clone());
            let before = (std::mem::take(&mut self.older), std::mem::take(&mut self.mixed));
            made = self.found(file);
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
        let (mut left, mut stays) = (BTreeMap::new(), 0);
        for line in file.split_inclusive('\n') {
            *left.entry(line).or_insert(0) += 1;
        }
        for line in self.text.split_inclusive('\n') {
            if let Some(n) = left.get_mut(line).filter(|n| **n > 0) {
                *n -= 1;
                stays += line.len();
            }
        }
        stays * 4 <= self.text.len()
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
        if !late {
            // (whoever goes on from what stood there before hasn't read this)
            let before = std::mem::take(&mut self.past);
            before.all().for_each(|(knew, text)| self.older.add(knew, &text));
            self.file = file.to_string();
        }
        // (what the file says now stays the last that somebody can have read)
        let now = self.past.pop();
        self.past.add((version, vec![made]), file);
        now.into_iter().for_each(|(knew, text)| self.past.add(knew, &text));
        Ok(Some(made))
    }

    /// Somebody called this has written `file`, and nobody knows any more from which text, for
    /// their program was killed. It may be one that the song never said: an edit can come to
    /// somebody later than others that are behind it in everyone's order. So this looks for
    /// how many edits of each maker the file shows, and gives the `hash` of the text with just
    /// these, for `outside_before`.
    ///
    /// What the file shows as well without an edit counts as unread: from a text that is too
    /// old they only seem to bring what the song has already, but from one that is too new
    /// they would take something back. (Whoever took out somebody else's line just before the
    /// end has to do it again.) But they had read what they have changed themselves, and what
    /// that rests on.
    ///
    /// None: nobody can tell. They have changed nothing lately and the file says something
    /// new, or it may be older than what this goes back to.
    pub fn read_by(&mut self, name: &str, file: &str) -> Option<u64> {
        if self.edits.is_empty() {
            return None;
        }
        let (early, lately) = self.order.split_at(self.order.len().saturating_sub(4 * LATELY).max(1));
        let mut begin = Page::default();
        early.iter().for_each(|i| begin.apply(*i, &self.edits));
        let text = |knew: &Knew| {
            let mut page = begin.clone();
            lately.iter().filter(|i| knows(knew, **i)).for_each(|i| page.apply(*i, &self.edits));
            page.text(&self.edits)
        };
        let mut read = vec![false; self.edits.len()];
        for (i, edit) in self.edits.iter().enumerate().rev() {
            // (what I have made of another file of theirs may be newer than this one)
            read[i] |= called(&edit.who) == name && edit.who != self.me;
            if read[i] {
                let before = self.makers[&edit.who][..edit.n - 1].last().copied();
                before.into_iter().chain(edit.rests_on()).for_each(|before| read[before] = true);
            }
        }
        // Each time all of somebody's edits up to one, until it gets no closer
        let mut knew: Knew = (self.edits.len(), Vec::new());
        loop {
            let before = knew.clone();
            for own in self.makers.values() {
                let unsure = own.iter().rev().take_while(|i| !read[**i] && !early.contains(*i));
                let unsure: Vec<usize> = unsure.copied().filter(|i| knows(&knew, *i)).collect();
                if unsure.is_empty() {
                    continue;
                }
                let mut says = text(&knew);
                let mut past = Past::default();
                past.add(knew.clone(), &says);
                for i in unsure {
                    knew = without(&knew, i);
                    let less = text(&knew);
                    // (one that does nothing there can't be missed)
                    if less != says {
                        past.add(knew.clone(), &less);
                        says = less;
                    }
                }
                // (of those that are as close it takes the last)
                knew = past.closest(file)?.0;
            }
            if knew == before {
                break;
            }
        }
        let says = text(&knew);
        let has_changed = lately.iter().any(|i| called(&self.edits[*i].who) == name);
        // (does it lack all that this has tried of somebody's, and perhaps more?)
        let is_older = |own: &Vec<usize>| {
            let first = own.iter().position(|i| !knows(&knew, *i));
            let before = first.and_then(|n| own[..n].last());
            before.is_some_and(|i| !read[*i] && early.contains(i))
        };
        if says != file && (!has_changed || self.makers.values().any(is_older)) {
            return None;
        }
        let stood = hash(says.as_bytes());
        let mut past = Past::default();
        past.add(knew, &says);
        self.late = Some((stood, past));
        Some(stood)
    }

    fn found(&mut self, file: &str) -> Result<Option<usize>, Refused> {
        if file.len() > LONGEST_SONG {
            return Err(Refused::TooLong);
        }
        let now = || ((self.version(), Vec::new()), self.text.clone());
        // (what was only asked never stood in the song: it's meant now, as it is)
        let stood = |((_, also), _): &(Knew, String)| !also.last().is_some_and(|last| self.edits[*last].asks);
        let read = self.read_for(file).filter(stood);
        let is_known = read.is_some();
        let ((version, mut also), old) = read.unwrap_or_else(now);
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
        let there = |(range, new): &words::Change| self.says(&page.old(&text, range.clone()), new).is_some();
        let mut there: Vec<bool> = changes.iter().map(there).collect();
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
    fn read_for(&self, file: &str) -> Option<(Knew, String)> {
        let mut stood = Past::default();
        self.older.all().chain(self.past.all()).for_each(|(knew, text)| stood.add(knew, &text));
        let best = stood.closest_before(file, self.new)?;
        let Some((knew, text)) = self.mixed.closest(file) else { return Some(best) };
        // (of two that are as close it takes the last)
        let mut both = Past::default();
        both.add(knew, &text);
        both.add(best.0, &best.1);
        both.closest(file)
    }

    /// What is `older` once this edit was made in the file, and what is `mixed`: whoever
    /// saves something like that knew what the file says now.
    fn older_with(&self, made: usize, now: &Knew) -> (Past, Past) {
        let (mut older, mut mixed) = (Past::default(), Past::default());
        let all: Vec<_> = self.older.all().chain(self.past.all()).collect();
        for ((version, mut also), text) in all.into_iter().rev().take(LATELY).rev() {
            // (what was only asked never stood in the song)
            if !self.lately().contains(&version) || also.iter().any(|edit| self.edits[*edit].asks) {
                continue;
            }
            also.push(made);
            mixed.add(now.clone(), &self.page_in(version, &also).text(&self.edits));
            older.add((version, also), &text);
        }
        (older, mixed)
    }

    /// The versions that are quick to go back to.
    fn lately(&self) -> std::ops::RangeInclusive<usize> {
        let known = self.order[..self.early.0].iter().max().map_or(1, |last| last + 1);
        known.max(self.version().saturating_sub(LATELY)).max(1)..=self.version()
    }

    /// What the song has known lately, the newest first, and each time also without my own
    /// last edits: somebody may not have heard of them by then.
    fn knew(&self) -> impl Iterator<Item = Knew> + '_ {
        self.lately().rev().flat_map(move |version| {
            let own = (*self.lately().start()..version).rev().filter(|i| self.edits[*i].who == self.me);
            let unheard: Vec<usize> = own.take(4).collect();
            let without = |n: usize| {
                let first = if n == 0 { version } else { unheard[n - 1] };
                (first, (first..version).filter(|i| !unheard[..n].contains(i)).collect())
            };
            (0..=unheard.len()).map(without).collect::<Vec<Knew>>()
        })
    }

    /// Has the song said this lately, to me or to somebody who hadn't heard of my
    /// last edits by then? Or to whoever had its file before me?
    pub fn has_said(&self, text: &str) -> bool {
        let before = self.before.iter().rev().cloned();
        self.knew().chain(before).any(|(version, also)| self.page_in(version, &also).text(&self.edits) == text)
    }

    /// The same for whoever has the song's file after somebody from whom I have heard
    /// everything: what the file may know. Everybody has the edits in an order of their
    /// own, so it's how many there are of each maker.
    pub fn known(&self) -> Vec<BTreeMap<String, usize>> {
        let of = |(version, also): Knew| {
            let count = |own: &Vec<usize>| own.iter().filter(|i| **i < version || also.binary_search(i).is_ok()).count();
            self.makers.iter().map(|(who, own)| (who.clone(), count(own))).collect()
        };
        let mut all: Vec<BTreeMap<String, usize>> = self.knew().map(of).collect();
        all.dedup();
        all
    }

    /// The song's file is mine now, and it may have known this. (I have to have heard
    /// everything from whoever says so.)
    pub fn take_over(&mut self, known: &[BTreeMap<String, usize>]) {
        // (what came in from the file last may have got to others only)
        let of_file = self.makers.iter().filter(|(who, _)| called(who) == called(&self.me));
        let of_file: Vec<_> = of_file.map(|(who, own)| (who.clone(), own.len())).collect();
        let more = known.iter().flat_map(|known| {
            of_file.iter().flat_map(move |(who, all)| {
                let heard = known.get(who).copied().unwrap_or(0);
                (heard + 1..=*all).take(4).map(move |n| {
                    let mut more = known.clone();
                    more.insert(who.clone(), n);
                    more
                })
            })
        });
        let all: Vec<_> = more.chain(known.iter().cloned()).collect();
        let has = |known: &BTreeMap<String, usize>, i: &usize| {
            let edit = &self.edits[*i];
            known.get(&edit.who).is_some_and(|many| edit.n <= *many)
        };
        let knew = |known: &BTreeMap<String, usize>| {
            let version = (0..self.edits.len()).take_while(|i| has(known, i)).count();
            (version, (version..self.edits.len()).filter(|i| has(known, i)).collect())
        };
        self.before = all.iter().rev().map(knew).collect();
    }

    /// A new file says this now. There may have been one before, and whoever has that open
    /// can have read whatever the song has said lately.
    pub fn save_anew(&mut self) {
        self.past = self.recalled();
        self.save();
    }

    /// Whoever has the file open may have any of these.
    fn recalled(&self) -> Past {
        let mut past = Past::default();
        let lately = self.lately().map(|version| (version, Vec::new()));
        for (version, also) in self.before.iter().cloned().chain(lately) {
            let text = self.page_in(version, &also).text(&self.edits);
            past.add((version, also), &text);
        }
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

    /// The song's file, found by somebody who hasn't written it, and the song has
    /// never said this: `outside` will compare it with what the song said lately.
    /// False: it's another song.
    pub fn adopt(&mut self, file: &str) -> bool {
        self.past = self.recalled();
        let ours = self.past.closest(file).is_some();
        self.file.clear();
        ours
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
        // If it's not long ago, most of that page is there. (What was set aside in it
        // did nothing to it.)
        let (done, early) = &self.early;
        let all = self.order[..*done].iter().all(|i| knew(*i));
        let (done, mut page) = if all { (*done, early.clone()) } else { (0, Page::default()) };
        self.order[done..].iter().filter(|i| knew(**i) && count(**i)).for_each(|i| page.apply(*i, &self.edits));
        page
    }
}
