// The song's file, for the page: what the hand has done is in it at once, and what
// somebody else has saved there comes back.
//
// Whoever writes in the file is seen, but not asked. An editor that still has the text from
// before your last changes writes over them: that is said, and Shift-Cmd-Z makes them again
// in what was saved.

use super::band::Score;
use super::errand::{fresh, Came, Errand, Version};
use super::others::FILE;
use super::{same, same_tracks};
use crate::hand::{back, put, Also, Edit, Hand, Moved, Splice};
use crate::live::{new_name, Change};
use crate::tune::desk;
use crate::watch::stamp;
use eframe::egui;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// The longest tick of a disk's clock, and some more. Two changes within one leave the
/// same time on a file, and if they are as long as each other, only its text tells.
const TICK: Duration = Duration::from_millis(2500);
/// How often the file is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(200);

/// Somebody has saved between our look at the file and our change.
const FASTER: &str = "somebody else has saved the song at this very moment, so this isn't in it: do it once more";

/// What somebody else has changed in a text: from which byte on, how many there
/// were, and how many there are.
#[derive(Clone, Copy)]
struct Gap {
    from: usize,
    was: usize,
    is: usize,
}

impl Gap {
    fn between(old: &str, new: &str) -> Gap {
        let from = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        let rest = old.len().min(new.len()) - from;
        let back = old.bytes().rev().zip(new.bytes().rev()).take(rest);
        let after = back.take_while(|(a, b)| a == b).count();
        Gap { from, was: old.len() - from - after, is: new.len() - from - after }
    }

    /// The edits that can be taken back (or made again) one after the other, the
    /// last one first, when the text has this gap. One that meets it is gone, and
    /// those before it too.
    fn carry(mut self, edits: &mut Vec<Vec<Splice>>) {
        let mut kept = Vec::new();
        for mut splices in std::mem::take(edits).into_iter().rev() {
            let before = |s: &Splice| s.at + s.old.len() <= self.from;
            if !splices.iter().all(|s| before(s) || s.at >= self.from + self.was) {
                break;
            }
            // (the edit under this one counts from the text without this one)
            let mut longer = 0;
            for s in &mut splices {
                if before(s) {
                    longer += s.new.len() as isize - s.old.len() as isize;
                } else {
                    s.at = s.at + self.is - self.was;
                }
            }
            self.from = self.from.wrapping_add_signed(longer);
            kept.push(splices);
        }
        kept.reverse();
        *edits = kept;
    }
}

/// How far one text is from another: how many lines only one of them has, and how long
/// the piece is in which they differ.
fn apart(a: &str, b: &str) -> (usize, usize) {
    let mut lines: HashMap<&str, isize> = HashMap::new();
    a.lines().for_each(|line| *lines.entry(line).or_default() += 1);
    b.lines().for_each(|line| *lines.entry(line).or_default() -= 1);
    let gap = Gap::between(a, b);
    (lines.values().map(|n| n.unsigned_abs()).sum(), gap.was + gap.is)
}

/// These edits, which were made one after the other in `old`, in `new`: each counts from
/// the text with those before it. With the text that they make. None if one of their
/// places isn't there any more.
fn again(old: &str, new: &str, edits: &[Vec<Splice>]) -> Option<(Vec<Vec<Splice>>, String)> {
    let (mut old, mut new, mut made) = (old.to_string(), new.to_string(), Vec::new());
    for splices in edits {
        let there = |s: &Splice| Some(Splice { at: place(&old, &new, s)?, ..s.clone() });
        let there = splices.iter().map(there).collect::<Option<Vec<_>>>()?;
        (old, new) = (put(&old, splices)?, put(&new, &there)?);
        made.push(there);
    }
    Some((made, new))
}

/// Where in `new` this place of `old` is. Between their first and their last difference
/// it is found by its whole line, if just one line there is the same.
fn place(old: &str, new: &str, s: &Splice) -> Option<usize> {
    let gap = Gap::between(old, new);
    if s.at + s.old.len() <= gap.from {
        return Some(s.at);
    }
    if s.at >= gap.from + gap.was {
        return Some(s.at + gap.is - gap.was);
    }
    let from = old[..s.at].rfind('\n').map_or(0, |i| i + 1);
    let line = old[from..].lines().next()?;
    let mut at = 0;
    let starts = new.split_inclusive('\n').map(|l| {
        at += l.len();
        (at - l.len(), l)
    });
    let mut same = starts.filter(|(at, l)| at + l.len() > gap.from && *at < gap.from + gap.is && l.lines().next() == Some(line));
    let (there, _) = same.next()?;
    same.next().is_none().then_some(there + s.at - from)
}

/// Where this place is in the text that came `by` a change.
fn carried(at: &Range<usize>, by: &Change) -> Range<usize> {
    let step = |place: usize, (is, was): (&Range<usize>, &String)| match place >= is.start + was.len() {
        true => place + is.len() - was.len(),
        false => place.min(is.end),
    };
    let to = |place: usize| by.at.iter().zip(&by.gone).fold(place, step);
    to(at.start)..to(at.end)
}

pub(super) struct Runner {
    path: PathBuf,
    me: String,
    /// The song as the file has it, and as it is drawn.
    now: Version,
    /// The file has a text that can't be read. It is not written over.
    broken: Option<String>,
    /// What takes an edit back, and what makes it again.
    undo: Vec<Vec<Splice>>,
    redo: Vec<Vec<Splice>>,
    /// Among what can be made again is an edit that somebody has saved over. The next
    /// pull doesn't throw it away.
    owed: bool,
    /// The file when it was last looked at.
    seen: Option<(SystemTime, u64)>,
    /// When that was new, and whether the text was read once more after a `TICK`.
    new_since: Instant,
    sure: bool,
    looked: Instant,
    /// The hand holds something on this track.
    holds: Option<String>,
    /// What this errand has done so far.
    done: Came,
    came: VecDeque<Came>,
    window: Option<egui::Context>,
}

impl Runner {
    pub fn open(path: &Path) -> Result<(Runner, Came), String> {
        let seen = stamp(&path.to_string_lossy());
        let hand = Arc::new(Hand::read(&desk::read(path)?, path.parent())?);
        let score = Arc::new(Score::of(&hand, None, None));
        let now = Version { number: 0, hand, score };
        let runner = Runner {
            path: path.to_path_buf(),
            me: new_name(""),
            broken: None,
            undo: Vec::new(),
            redo: Vec::new(),
            owed: false,
            seen,
            new_since: Instant::now(),
            sure: false,
            looked: Instant::now(),
            holds: None,
            done: Came::just(now.clone()),
            came: VecDeque::new(),
            window: None,
            now: now.clone(),
        };
        Ok((runner, Came::just(now)))
    }

    pub fn me(&self) -> &str {
        &self.me
    }

    /// The window that has to be woken when something comes.
    pub fn wakes(&mut self, window: &egui::Context) {
        self.window.get_or_insert_with(|| window.clone());
    }

    /// The hand holds something on this track, so its band stays where it lies. And the
    /// file isn't looked at before it lets go.
    pub fn holds(&mut self, track: Option<&str>) {
        self.holds = track.map(str::to_string);
    }

    /// Somebody else may have written in the file.
    pub fn rang(&mut self) -> bool {
        if self.holds.is_some() || self.looked.elapsed() < LOOK_EVERY {
            return false;
        }
        self.looked = Instant::now();
        !self.sure || stamp(&self.path.to_string_lossy()) != self.seen
    }

    /// It is done at once, and what came of it is there for the next picture.
    pub fn send(&mut self, errand: Errand) {
        self.done = Came { landed: matches!(errand, Errand::Edit { .. }), ..Came::just(self.now.clone()) };
        let said = match errand {
            Errand::Look => {
                self.look();
                None
            }
            Errand::Edit { of, step, edit } => Some(self.edit(&of, step, edit)),
            Errand::Splices { of, splices } => Some(self.write(&of, &splices)),
            Errand::Undo => Some(self.turn_back(false)),
            Errand::Redo => Some(self.turn_back(true)),
            // (nobody's changes are kept here one by one, so the page never asks for it)
            Errand::TakeBack(_) | Errand::Again(_) => Some(Ok(None)),
        };
        let done = std::mem::replace(&mut self.done, Came::just(self.now.clone()));
        let (looked, now, broken) = (self.now.number, self.now.clone(), self.broken.clone());
        self.came.push_back(Came { looked, now, broken, said, ..done });
        if let Some(window) = &self.window {
            window.request_repaint();
        }
    }

    pub fn is_out(&self) -> bool {
        !self.came.is_empty()
    }

    /// What came of the next errand.
    pub fn came(&mut self) -> Option<Came> {
        self.came.pop_front()
    }

    /// The same. (Nothing takes long here.)
    pub fn comes(&mut self) -> Option<Came> {
        self.came()
    }

    /// Can what somebody did be taken back by its number? Only your own, one after the other.
    pub fn can_take_back(&self, _edit: usize) -> bool {
        false
    }

    /// Is nothing on its way, and is this what the song says? Or can't it be read (`torn`)?
    #[cfg(test)]
    pub fn rests(&self, drawn: &str, torn: bool) -> bool {
        !self.is_out() && self.now.hand.text == drawn && self.broken.is_some() == torn
    }

    // ---- the file

    fn look(&mut self) {
        let seen = stamp(&self.path.to_string_lossy());
        if seen != self.seen {
            self.has_seen(seen);
        } else if self.sure {
            return;
        }
        let sure = self.new_since.elapsed() > TICK;
        // (an editor may be putting a new file in its place just now)
        let Ok(text) = desk::read(&self.path) else { return };
        self.sure = sure;
        // (some editors empty a file before they write it)
        if text.is_empty() && !sure {
            return;
        }
        self.go_on(text);
    }

    fn has_seen(&mut self, seen: Option<(SystemTime, u64)>) {
        (self.seen, self.new_since, self.sure) = (seen, Instant::now(), false);
    }

    /// The file says this now. How many of your last edits are not in it any more, or
    /// None if it can't be read.
    fn go_on(&mut self, text: String) -> Option<usize> {
        if text == self.now.hand.text {
            self.broken = None;
            return Some(0);
        }
        let new = match self.now.hand.again(&text) {
            Ok(new) => new,
            Err(e) => {
                self.broken = Some(format!("The file can't be read right now: {e}"));
                return None;
            }
        };
        let lost = self.carry(&text);
        self.broken = None;
        self.has(new, FILE, true);
        Some(lost)
    }

    /// The same for what stands in the file at this moment, before something is written
    /// there. How many of your last edits are gone?
    fn read(&mut self) -> Result<usize, String> {
        let theirs = desk::read(&self.path)?;
        self.go_on(theirs).ok_or_else(|| self.broken.clone().unwrap_or_default())
    }

    /// The text is another one now, and that was `who`. What is new there `glows`.
    fn has(&mut self, hand: Hand, who: &str, glows: bool) {
        let was = &self.now;
        let change = Change::between(&was.hand.text, &hand.text, was.number + 1, who, who == self.me);
        // (what was done before this one counts in the text as it is now)
        self.done.changes.iter_mut().flat_map(|earlier| &mut earlier.at).for_each(|at| *at = carried(at, &change));
        if glows {
            self.done.fresh.extend(fresh(&was.hand, &hand, std::slice::from_ref(&change), &self.me));
        }
        self.done.changes.push(change);
        let score = Arc::new(Score::of(&hand, Some(&was.score), self.holds.as_deref()));
        self.now = Version { number: was.number + 1, hand: Arc::new(hand), score };
    }

    /// Somebody has saved `new`, and your edits are carried over it. If it was read before
    /// your last ones, it is closer to the text from before them than to yours, and has
    /// lost them. That is said, and they wait to be made again. How many are they?
    fn carry(&mut self, new: &str) -> usize {
        let mut text = self.now.hand.text.clone();
        let (mut least, mut lost, mut read) = (apart(&text, new), 0, text.clone());
        for (i, splices) in self.undo.iter().rev().enumerate() {
            let Some(before) = put(&text, splices) else { break };
            text = before;
            let far = apart(&text, new);
            if far < least {
                (least, lost, read) = (far, i + 1, text.clone());
            }
        }
        let gone = self.undo.split_off(self.undo.len() - lost);
        let gone: Vec<Vec<Splice>> = gone.iter().map(|splices| back(splices)).collect();
        Gap::between(&read, new).carry(&mut self.undo);
        let made = again(&read, new, &gone);
        if lost > 0 {
            let keys = if cfg!(target_os = "macos") { "Shift-Cmd-Z" } else { "Ctrl-Shift-Z" };
            let (what, back) = match lost {
                1 => ("change".to_string(), format!("{keys} brings it back.")),
                _ => (format!("{lost} changes"), format!("{keys} brings them back, one by one.")),
            };
            let then = if made.is_some() { back } else { "It has something else in that place.".to_string() };
            self.done.lost = Some(format!("The file was saved without your last {what}. {then}"));
        }
        match made {
            Some((made, whole)) => {
                Gap::between(&self.now.hand.text, &whole).carry(&mut self.redo);
                self.redo.extend(made.into_iter().rev());
                self.owed |= lost > 0;
            }
            None => self.redo.clear(),
        }
        lost
    }

    // ---- the hand

    /// Change a step as it was in this version, in what somebody else may have written in
    /// the file since.
    fn edit(&mut self, of: &Version, step: usize, edit: Edit) -> Result<Option<String>, String> {
        self.read()?;
        let step = if of.hand.text == self.now.hand.text {
            step
        } else {
            let mine = &of.hand.steps[step];
            let channel = same_tracks(&of.hand.song, &self.now.hand.song)(mine.channel);
            let now = same(mine, channel, &self.now.hand);
            now.ok_or("somebody else has just changed this note, and this is how it is now")?
        };
        let moved = self.now.hand.edit(step, edit).map_err(|refused| refused.to_string())?;
        let Moved { hand, splices, also, .. } = moved;
        if splices.is_empty() {
            return Ok(None);
        }
        self.save(hand, &splices)?;
        // (what shares a level is one band here, and one sees that)
        let also = also.iter().filter(|also| **also != Also::SharedLevel);
        let also: Vec<String> = also.map(ToString::to_string).collect();
        Ok((!also.is_empty()).then(|| also.join(". ")))
    }

    /// The same with any characters. What nobody could read is not written.
    fn write(&mut self, of: &Version, splices: &[Splice]) -> Result<Option<String>, String> {
        self.read()?;
        let (old, new) = (&of.hand.text, &self.now.hand.text);
        let there = |s: &Splice| Some(Splice { at: place(old, new, s)?, ..s.clone() });
        let there = splices.iter().map(there).collect::<Option<Vec<_>>>();
        let both = there.and_then(|there| Some((put(new, &there)?, there)));
        let (text, there) = both.ok_or("somebody else has just changed that place, and this is how it is now")?;
        let hand = self.now.hand.again(&text)?;
        self.save(hand, &there)?;
        Ok(None)
    }

    /// Into the file with it. These splices have made it of what stands there.
    fn save(&mut self, hand: Hand, splices: &[Splice]) -> Result<(), String> {
        if !desk::write(&self.path, &self.now.hand.text, &hand.text)? {
            return Err(FASTER.into());
        }
        self.has_seen(stamp(&self.path.to_string_lossy()));
        self.undo.push(back(splices));
        if self.owed {
            Gap::between(&self.now.hand.text, &hand.text).carry(&mut self.redo);
        } else {
            self.redo.clear();
        }
        let me = self.me.clone();
        self.has(hand, &me, true);
        Ok(())
    }

    /// Take the last edit back, or make it again.
    fn turn_back(&mut self, again: bool) -> Result<Option<String>, String> {
        // (the edit that was meant is gone already, and that is said)
        if self.read()? > 0 {
            return Ok(None);
        }
        let (from, to) = if again { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(splices) = from.last() else { return Ok(None) };
        let Some(text) = put(&self.now.hand.text, splices) else {
            from.pop();
            return Err("that place has changed since, so it stays as it is".into());
        };
        let hand = self.now.hand.again(&text)?;
        if !desk::write(&self.path, &self.now.hand.text, &text)? {
            return Err(FASTER.into());
        }
        // (it is off the pile once it is in the file)
        to.extend(from.pop().map(|splices| back(&splices)));
        self.owed &= !self.redo.is_empty();
        self.has_seen(stamp(&self.path.to_string_lossy()));
        let me = self.me.clone();
        self.has(hand, &me, false);
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
