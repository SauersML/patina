// src/tune/desk.rs
//
// The note editor's hand on the song file: every edit becomes a word on a
// `tune` line, so a mouse can do nothing that the text can't say. Every
// other byte of the song stays: comments, order, spacing, line ends. (A
// line whose last word goes, goes whole, with its comment.)
//
// `rewrite` is the edit, text in and text out. `Desk` is the file around
// it. Edits, undo and redo stay in memory; only `save` writes, in one step,
// so a crash leaves the old song or the new one and never half of one. What
// was not saved when the window closes waits in a file beside the song. Such a
// file is never written over: another window's edits may be in it, or the disk
// may be full.

use super::notes::{self, Cuts, Note};
use super::{Analysis, NoteSettings, Pick, Request, Select};
use crate::live::hash;
use crate::song::strip_comment;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub(crate) mod places;
use places::did;

/// One thing done by hand. Notes count from 0 here, as in `Analysis`.
#[derive(Clone, Debug)]
pub enum Change<'a> {
    /// Set these options (`pitch=E4`) on one note.
    Set(usize, &'a [&'a str]),
    /// Take away what was done to this note alone or with others, and the
    /// joins that made it. `tune TRACK all` lines stay.
    PutBack(usize),
    /// A border at this second of the take.
    Cut(f64),
    /// Take away the border before this note: one set by hand goes back to
    /// what the tuner heard, one the tuner heard becomes a join.
    Uncut(usize),
}

/// A `tune` line of the track.
struct TuneLine {
    /// Which line of the song, from 0.
    at: usize,
    what: What,
}

enum What {
    Cuts(Cuts),
    /// The notes named, and the names of the options set on them.
    Notes(Select, Vec<String>),
}

/// The words of a line and the byte each starts at, without the comment.
fn words(line: &str) -> Vec<(usize, &str)> {
    let body = strip_comment(line);
    let start = body.as_ptr() as usize;
    body.split_whitespace().map(|w| (w.as_ptr() as usize - start, w)).collect()
}

fn put_word(line: &mut String, n: usize, new: &str) {
    let (at, len) = {
        let (at, word) = words(line)[n];
        (at, word.len())
    };
    line.replace_range(at..at + len, new);
}

/// Set `key=value` among a `tune` line's options: in its place, or after
/// the last word.
fn put_option(line: &mut String, key: &str, value: &str) {
    let all = words(line);
    let named = |w: &(usize, &str)| w.1.split_once('=').map_or(false, |(k, _)| k == key);
    // the last one counts when a line has two
    let found = all.iter().rposition(named);
    let end = all.last().map_or(0, |w| w.0 + w.1.len());
    match found {
        Some(n) => put_word(line, n, &format!("{}={}", key, value)),
        None => line.insert_str(end, &format!(" {}={}", key, value)),
    }
}

/// Take the times that `gone` picks off a `cut` or `join` line.
fn drop_times(line: &mut String, gone: &dyn Fn(&Pick) -> bool) {
    let list = words(line)[3].1.to_string();
    let left: Vec<&str> = list
        .split(',')
        .filter(|p| !Pick::parse(p).map_or(false, |p| gone(&p)))
        .collect();
    if left.is_empty() {
        line.clear();
    } else {
        put_word(line, 3, &left.join(","));
    }
}

/// The word that names exactly these notes (indices, ascending) by when
/// they are sung, so it still finds them when the take is cut differently.
fn name_of_notes(all: &[Note], wanted: &[usize]) -> String {
    let round = |t: f64| (t * 100.0).round() / 100.0;
    let named = |from: f64, to: f64| -> Vec<usize> {
        (0..all.len()).filter(|&k| notes::names(from, to, all[k].start, all[k].end)).collect()
    };
    let mut picks = Vec::new();
    let mut i = 0;
    while i < wanted.len() {
        let from = round(all[wanted[i]].start);
        // as many of them as one range names without naming another
        let whole = |j: &usize| named(from, round(all[wanted[*j]].end)) == wanted[i..=*j];
        let found = (i..wanted.len()).rev().find(whole);
        let j = found.unwrap_or(i);
        let mut pick = format!("@{:.2}s..{:.2}s", from, round(all[wanted[j]].end));
        if found.is_none() {
            // sung together with others: a note of a chord
            pick.push_str(&format!(":{}", notes::name_of(all[wanted[i]].center)));
        }
        picks.push(pick);
        i = j + 1;
    }
    picks.join(",")
}

/// The track that this line gives a vocal.
fn vocal_of(line: &str) -> Option<&str> {
    let w = words(line);
    let sings = w.len() > 2 && w[0].1 == "track" && w[2..].iter().any(|w| w.1.starts_with("vocal="));
    sings.then(|| w[1].1)
}

/// The vocal's `track` line.
fn track_line(lines: &[String], track: &str) -> Result<usize, String> {
    let mut found = (0..lines.len()).filter(|&i| vocal_of(&lines[i]) == Some(track));
    match (found.next(), found.next()) {
        (Some(i), None) => Ok(i),
        (None, _) => Err(format!("no `track {} vocal=take.wav` line", track)),
        _ => Err(format!("more than one `track {} vocal=` line", track)),
    }
}

fn tune_lines(lines: &[String], track: &str) -> Result<Vec<TuneLine>, String> {
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let words: Vec<&str> = words(line).into_iter().map(|w| w.1).collect();
        if words.len() < 3 || words[0] != "tune" || words[1] != track {
            continue;
        }
        let mut one = Request::default();
        one.read_line(&words[2..].join(" "))
            .map_err(|e| format!("line {}: {}", at + 1, e))?;
        let what = match one.edits.pop() {
            None => What::Cuts(one.cuts),
            Some((select, _)) => What::Notes(
                select,
                words[3..].iter().filter_map(|w| Some(w.split_once('=')?.0.to_string())).collect(),
            ),
        };
        found.push(TuneLine { at, what });
    }
    Ok(found)
}

/// A new line after the track's last `tune` line, or after its own.
fn add_line(lines: &mut Vec<String>, tunes: &[TuneLine], home: usize, mut new: String) {
    let after = tunes.last().map_or(home, |t| t.at);
    let end = if lines[0].ends_with("\r\n") { "\r\n" } else { "\n" };
    if lines[after].ends_with('\n') {
        new.push_str(end);
    } else {
        lines[after].push_str(end);
    }
    lines.insert(after + 1, new);
}

/// The borders set by hand in these lines.
fn cuts_of(tunes: &[TuneLine]) -> Cuts {
    let mut cuts = Cuts::default();
    for t in tunes {
        if let What::Cuts(c) = &t.what {
            cuts.cut.extend(&c.cut);
            cuts.join.extend(&c.join);
        }
    }
    cuts
}

fn cut_anew(an: &Analysis, cuts: &Cuts) -> Analysis {
    let mut an = an.clone();
    an.cut(cuts);
    an
}

/// Take seconds as a `cut` is written.
fn to_ms(t: f64) -> f64 {
    (t * 1000.0).round() / 1000.0
}

/// Is the middle of `from..to` sung in this note?
fn holds(n: &Note, from: f64, to: f64) -> bool {
    (n.start..n.end).contains(&(0.5 * (from + to)))
}

/// Which of the old notes each new one was, after the take is cut anew.
fn origins(old: &[Note], new: &[Note]) -> Vec<Vec<usize>> {
    if old.len() == new.len() {
        // a border moved, and maybe past the middle of a note
        return (0..new.len()).map(|k| vec![k]).collect();
    }
    let shared = |a: &Note, b: &Note| a.end.min(b.end) - a.start.max(b.start);
    let nearest = |n: &Note, all: &[Note]| {
        (0..all.len()).max_by(|&i, &j| shared(n, &all[i]).total_cmp(&shared(n, &all[j])))
    };
    let mut from: Vec<Vec<usize>> =
        new.iter().map(|n| nearest(n, old).into_iter().collect()).collect();
    for (k, n) in old.iter().enumerate() {
        if let Some(j) = nearest(n, new) {
            if !from[j].contains(&k) {
                from[j].push(k);
            }
        }
    }
    from
}

/// Every edit stays on its note: a line that would find other notes in the
/// new cut than it found in the old one, or that now counts past the last
/// note, names them anew. `gone` is a note (of the old) to leave out.
fn keep_names(
    lines: &mut [String],
    tunes: &[TuneLine],
    old: &[Note],
    new: &[Note],
    gone: Option<usize>,
) -> Result<(), String> {
    let from = origins(old, new);
    for t in tunes {
        let What::Notes(select @ Select::Some(picks), _) = &t.what else { continue };
        let lost = picks.iter().any(|p| p.missing(new).is_some() && p.missing(old).is_none());
        let had: Vec<bool> = (0..old.len()).map(|k| select.has(k + 1, &old[k])).collect();
        let meant = |j: usize| from[j].iter().any(|&k| had[k] && Some(k) != gone);
        if !lost && (0..new.len()).all(|j| select.has(j + 1, &new[j]) == meant(j)) {
            continue;
        }
        let wanted: Vec<usize> = (0..new.len()).filter(|&j| meant(j)).collect();
        let line = &mut lines[t.at];
        if !wanted.is_empty() {
            put_word(line, 2, &name_of_notes(new, &wanted));
        } else if gone.map_or(false, |k| had[k]) {
            line.clear();
        } else {
            return Err(format!(
                "line {}: it names a note the take doesn't have, and would now change another one",
                t.at + 1
            ));
        }
    }
    Ok(())
}

/// The song with one change made on `track`. `an` is the take as this text
/// cuts it. What comes back always loads: what the song would refuse or
/// warn of is an error here.
pub fn rewrite(text: &str, track: &str, an: &Analysis, change: &Change) -> Result<String, String> {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(String::from).collect();
    let home = track_line(&lines, track)?;
    let tunes = tune_lines(&lines, track)?;
    let all = &an.notes;
    let note = |k: usize| {
        all.get(k).ok_or_else(|| format!("note {}: the take has {}", k + 1, all.len()))
    };
    let by_hand = cuts_of(&tunes);
    // joins are made before cuts: the take with the joins alone
    let joined = || cut_anew(an, &Cuts { cut: Vec::new(), join: by_hand.join.clone() });
    let mut gone = None;
    match *change {
        Change::Set(k, options) => {
            let n = note(k)?;
            let mut set = NoteSettings::default();
            let mut pairs = Vec::new();
            for o in options {
                if !set.parse_option(o)? {
                    return Err(format!("'{}' is not a note's option", o));
                }
                pairs.extend(o.split_once('='));
            }
            // the last line that names this note alone, unless a later one
            // has the last word on one of these options
            let own = tunes.iter().rposition(|t| {
                matches!(&t.what, What::Notes(s @ Select::Some(_), _)
                    if s.has(k + 1, n) && (0..all.len()).all(|i| i == k || !s.has(i + 1, &all[i])))
            });
            let same = |keys: &[String]| pairs.iter().any(|(key, _)| keys.iter().any(|o| o == key));
            let overruled = |t: &TuneLine| {
                matches!(&t.what, What::Notes(s, keys) if s.has(k + 1, n) && same(keys))
            };
            match own.filter(|&o| !tunes[o + 1..].iter().any(overruled)) {
                Some(o) => {
                    for &(key, value) in &pairs {
                        put_option(&mut lines[tunes[o].at], key, value);
                    }
                }
                None => {
                    let name = name_of_notes(all, &[k]);
                    let new = format!("tune {} {} {}", track, name, options.join(" "));
                    add_line(&mut lines, &tunes, home, new);
                }
            }
        }
        Change::PutBack(k) => {
            let n = note(k)?;
            gone = Some(k);
            // the joins that made this note go too, unless it is only a
            // piece cut out of what they made
            let near = 0.6 * an.track.hop;
            // (how many notes there are with the cuts before `t` alone: one
            // that only moves a border adds none)
            let count = |t: f64| {
                let cut = by_hand.cut.iter().copied().filter(|&c| c < t).collect();
                cut_anew(an, &Cuts { cut, join: by_hand.join.clone() }).notes.len()
            };
            let parted = |t: f64| count(t - near) != count(t + near);
            let made = if by_hand.join.is_empty() || parted(n.start) || parted(n.end) {
                None
            } else {
                let mut joined = joined().notes;
                let at = (k + joined.len()).checked_sub(count(n.start + near));
                at.filter(|&i| i < joined.len()).map(|i| joined.swap_remove(i))
            };
            if let Some(h) = &made {
                for t in &tunes {
                    if matches!(&t.what, What::Cuts(c) if !c.join.is_empty()) {
                        drop_times(&mut lines[t.at], &|p| {
                            matches!(*p, Pick::Time(a, b) if a < b && holds(h, a, b))
                        });
                    }
                }
            }
        }
        Change::Cut(t) => {
            add_line(&mut lines, &tunes, home, format!("tune {} cut @{}s", track, to_ms(t)));
        }
        Change::Uncut(k) => {
            let border = note(k)?.start;
            let here = |t: f64| (t - border).abs() <= 0.6 * an.track.hop;
            if by_hand.cut.iter().any(|&t| here(t)) {
                for t in &tunes {
                    if matches!(&t.what, What::Cuts(c) if !c.cut.is_empty()) {
                        drop_times(&mut lines[t.at], &|p| {
                            matches!(*p, Pick::Time(a, b) if a == b && here(a))
                        });
                    }
                }
            } else {
                let joined = joined();
                let two = joined.notes.windows(2).find(|w| here(w[1].start));
                // (over a rest it would make one note of two phrases)
                let two = two.filter(|w| w[1].start - w[0].end < notes::CONSONANT_S);
                let two = two.ok_or_else(|| format!("no two notes meet at @{:.2}s", border))?;
                let new = format!("tune {} join @{:.2}s..{:.2}s", track, two[0].start, two[1].end);
                add_line(&mut lines, &tunes, home, new);
            }
        }
    }
    // (a new line comes after the old ones, so they are where they were)
    let cuts = cuts_of(&tune_lines(&lines, track)?);
    if cuts == by_hand {
        keep_names(&mut lines, &tunes, all, all, gone)?;
    } else {
        let now = cut_anew(an, &cuts);
        if let Some(w) = now.warnings.iter().find(|w| !an.warnings.contains(w)) {
            return Err(w.clone());
        }
        if matches!(change, Change::Cut(_)) && now.notes == an.notes {
            return Ok(text.to_string()); // there is a border already
        }
        keep_names(&mut lines, &tunes, all, &now.notes, gone)?;
    }
    tune_lines(&lines, track)?; // the new names too
    Ok(lines.concat())
}

/// Is this one of the track's `tune` lines?
fn tunes_track(line: &str, track: &str) -> bool {
    let w = words(line);
    w.len() > 1 && w[0].1 == "tune" && w[1].1 == track
}

/// What the song asks of this track's take. `base` has what no edit touches:
/// the track's own line and the melody written on it.
pub fn request(text: &str, track: &str, base: &Request) -> Result<Request, String> {
    let mut req = Request { edits: Vec::new(), cuts: Cuts::default(), ..base.clone() };
    for (at, line) in text.lines().enumerate() {
        if tunes_track(line, track) {
            let rest: Vec<&str> = words(line)[2..].iter().map(|w| w.1).collect();
            req.read_line(&rest.join(" ")).map_err(|e| format!("line {}: {}", at + 1, e))?;
        }
    }
    Ok(req)
}

/// The vocals of `mine` whose `tune` lines are not what they are in `base`.
fn edited<'a>(mine: &'a str, base: &str) -> Vec<&'a str> {
    let changed = |track: &&str| {
        let edits = |l: &&str| tunes_track(l, track);
        !mine.lines().filter(edits).eq(base.lines().filter(edits))
    };
    mine.lines().filter_map(vocal_of).filter(changed).collect()
}

/// `theirs` with the `tune` lines of `mine` for the vocals edited since
/// `base`.
fn merge(mine: &str, base: &str, theirs: &str) -> Result<String, String> {
    let graft_one = |song: String, track: &str| graft(mine, &song, track);
    edited(mine, base).into_iter().try_fold(theirs.to_string(), graft_one)
}

/// `theirs` with this track's `tune` lines as they are in `mine`.
fn graft(mine: &str, theirs: &str, track: &str) -> Result<String, String> {
    let edits = |line: &str| tunes_track(line, track);
    let mut lines: Vec<String> = theirs.split_inclusive('\n').map(String::from).collect();
    let end = if lines.first().map_or(false, |l| l.ends_with("\r\n")) { "\r\n" } else { "\n" };
    let place = match lines.iter().position(|l| edits(l)) {
        Some(first) => first,
        None => track_line(&lines, track)? + 1,
    };
    // (the lines before `place` are not this track's edits, so it stays)
    lines.retain(|l| !edits(l));
    let mut new: Vec<String> =
        mine.lines().filter(|l| edits(l)).map(|l| format!("{}{}", l, end)).collect();
    if let Some(before) = place.checked_sub(1).map(|i| &mut lines[i]) {
        if !new.is_empty() && !before.ends_with('\n') {
            before.push_str(end);
            if let Some(last) = new.last_mut() {
                last.truncate(last.len() - end.len());
            }
        }
    }
    lines.splice(place..place, new);
    Ok(lines.concat())
}

/// What became of a save.
#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use]
pub enum Saved {
    Yes,
    /// The file is not what it was when it was read, and nothing was
    /// written. Ask, then `save_into_theirs` or `take_theirs`.
    Changed,
}

/// A song file open in the note editor.
pub struct Desk {
    path: PathBuf,
    /// The song as it was read or last saved, and as it is edited now.
    saved: String,
    text: String,
    undo: Vec<String>,
    redo: Vec<String>,
    /// It began with edits that were not saved the last time.
    found: bool,
    /// Such edits, when the song was changed after them: nobody has said yet
    /// what becomes of them.
    older: Option<String>,
    /// The file beside the song in which our unsaved edits wait, or those we have found.
    beside: Option<Left>,
}

impl Desk {
    /// Read a song. Edits that `leave` put beside it are there again, not
    /// saved, and one undo takes them away. If the song was changed after
    /// them they only wait: ask, then `bring_back` or `drop_older`.
    pub fn open(path: &Path) -> Result<Desk, String> {
        let saved = read(path)?;
        let mut desk = Desk {
            path: path.to_path_buf(),
            text: saved.clone(),
            saved,
            undo: Vec::new(),
            redo: Vec::new(),
            found: false,
            older: None,
            beside: None,
        };
        for left in Left::all(path) {
            match merge(&left.says, &desk.saved, &desk.saved) {
                // (the song has them all)
                Ok(text) if text == desk.saved => {
                    let _ = left.remove();
                    continue;
                }
                Ok(text) if left.is_of(&desk.saved) => {
                    desk.undo.push(std::mem::replace(&mut desk.text, text));
                    desk.found = true;
                }
                // (also where the song has lost the vocal)
                _ => desk.older = Some(left.says.clone()),
            }
            // (what another window has left waits until this is decided)
            desk.beside = Some(left);
            break;
        }
        Ok(desk)
    }

    /// Did it begin with edits that were not saved the last time?
    pub fn found(&self) -> bool {
        self.found
    }

    /// Do unsaved edits wait that are older than the song?
    pub fn older(&self) -> bool {
        self.older.is_some()
    }

    /// The older edits after all: the `tune` lines of the vocals that were
    /// edited take the place of the song's. Nothing is saved, and one undo
    /// takes them away.
    pub fn bring_back(&mut self) -> Result<(), String> {
        let Some(left) = &self.older else { return Ok(()) };
        let new = merge(left, &self.saved, &self.saved)?;
        self.older = None;
        self.undo.push(std::mem::replace(&mut self.text, new));
        self.redo.clear();
        Ok(())
    }

    /// The older edits are not wanted any more.
    pub fn drop_older(&mut self) -> Result<(), String> {
        self.older = None;
        self.tidy()
    }

    /// Saved or taken back, no edit waits beside the song any more. (Where
    /// this fails `leave` tries again, and says so.)
    fn tidy(&mut self) -> Result<(), String> {
        if let Some(left) = self.beside.take_if(|_| self.older.is_none() && self.text == self.saved) {
            left.remove().inspect_err(|_| self.beside = Some(left))?;
        }
        Ok(())
    }

    /// The window closes. Edits that are not saved wait beside the song: the
    /// `track` and `tune` lines of the vocals that were edited, and no other.
    /// (Nobody can be asked: Cmd-Q on a Mac ends the program at once.)
    pub fn leave(&mut self) -> Result<(), String> {
        // (older ones that nobody has decided on stay as they are)
        if self.older() || !self.unsaved() {
            return self.tidy();
        }
        let tracks = edited(&self.text, &self.saved);
        let theirs = |l: &&str| tracks.iter().any(|t| vocal_of(l) == Some(*t) || tunes_track(l, t));
        let edits: String = self.text.split_inclusive('\n').filter(theirs).collect();
        let says = format!("{}\n{edits}", edits_of(&self.saved));
        if self.beside.as_ref().is_some_and(|left| left.says == says && left.is_there()) {
            return Ok(());
        }
        // (first the new ones are there, and then the old ones go)
        let old = self.beside.replace(Left::put(&self.path, says)?);
        old.map_or(Ok(()), |old| old.remove())
    }

    /// The song with every edit so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Is there an edit that isn't in the file?
    pub fn unsaved(&self) -> bool {
        self.text != self.saved
    }

    /// Is this the song as it was read or last saved?
    pub fn has_read(&self, text: &str) -> bool {
        self.saved == text
    }

    /// Is that what the file still says?
    pub fn is_current(&self) -> bool {
        read(&self.path).as_ref() == Ok(&self.saved)
    }

    /// A vocal that was edited here and in the file too: `save_into_theirs`
    /// would take the file's edits of it away.
    pub fn clash(&self) -> Option<String> {
        let theirs = read(&self.path).ok()?;
        let there = edited(&theirs, &self.saved);
        let here = edited(&self.text, &self.saved);
        here.into_iter().find(|track| there.contains(track)).map(String::from)
    }

    /// Make a change. False when it changes nothing.
    pub fn change(&mut self, track: &str, an: &Analysis, change: &Change) -> Result<bool, String> {
        let new = rewrite(&self.text, track, an, change)?;
        if new == self.text {
            return Ok(false);
        }
        self.undo.push(std::mem::replace(&mut self.text, new));
        self.redo.clear();
        let _ = self.tidy();
        Ok(true)
    }

    /// One change back. False when there is none.
    pub fn undo(&mut self) -> bool {
        let done = step(&mut self.text, &mut self.undo, &mut self.redo);
        let _ = self.tidy();
        done
    }

    /// One undone change forward again. False when there is none.
    pub fn redo(&mut self) -> bool {
        let done = step(&mut self.text, &mut self.redo, &mut self.undo);
        let _ = self.tidy();
        done
    }

    /// Where a cut at this second of the take would land, and the border
    /// that would move there. None where no cut can be made.
    pub fn try_cut(&self, track: &str, an: &Analysis, t: f64) -> Option<(f64, Option<f64>)> {
        let lines: Vec<String> = self.text.lines().map(String::from).collect();
        let cuts = cuts_of(&tune_lines(&lines, track).ok()?);
        notes::try_cut(&an.notes, &cuts, to_ms(t), &an.curves.pitch, an.track.hop)
    }

    /// Write the song, unless somebody else has changed the file.
    pub fn save(&mut self) -> Result<Saved, String> {
        if read(&self.path)? != self.saved {
            return Ok(Saved::Changed);
        }
        if self.unsaved() {
            if !write(&self.path, &self.saved, &self.text)? {
                return Ok(Saved::Changed);
            }
            self.saved = self.text.clone();
            let _ = self.tidy();
        }
        Ok(Saved::Yes)
    }

    /// The file as it is now, with the edits made here: the edited tracks'
    /// `tune` lines go into it, and the rest stays theirs.
    fn merged(&self, theirs: &str) -> Result<String, String> {
        // (saved or undone, it is no edit any more)
        merge(&self.text, &self.saved, theirs)
    }

    /// The file changed, and the edits made here are to be kept.
    pub fn save_into_theirs(&mut self) -> Result<(), String> {
        loop {
            let theirs = read(&self.path)?;
            let new = self.merged(&theirs)?;
            // (they may be saving this very moment)
            if write(&self.path, &theirs, &new)? {
                self.start_from(new);
                return Ok(());
            }
        }
    }

    /// The file changed, and the edits made here are to be dropped.
    pub fn take_theirs(&mut self) -> Result<(), String> {
        let theirs = read(&self.path)?;
        self.start_from(theirs);
        Ok(())
    }

    /// Somebody else has saved this text, and no edit was in the way. What was
    /// undone here can still be redone in it.
    pub fn go_on(&mut self, text: String) {
        // (one that the new text has already would be a key that does nothing)
        let again = |mine: &String| merge(mine, &self.saved, &text).ok().filter(|new| *new != text);
        let redo = self.redo.iter().filter_map(again).collect();
        self.start_from(text);
        self.redo = redo;
    }

    /// The song is this text now, and nothing in it was edited here.
    fn start_from(&mut self, text: String) {
        self.saved = text.clone();
        self.text = text;
        self.undo.clear();
        self.redo.clear();
        let _ = self.tidy();
    }
}

fn step(text: &mut String, from: &mut Vec<String>, to: &mut Vec<String>) -> bool {
    let Some(new) = from.pop() else { return false };
    to.push(std::mem::replace(text, new));
    true
}

/// Edits that were not saved, in a file of their own: `x.song.unsaved`, or
/// `x.song.unsaved-2` if somebody else's wait there. Nobody writes in it again.
struct Left {
    path: PathBuf,
    says: String,
}

/// Its first line: which song they were made in. (A clock can be wrong, and then the
/// times of two files don't tell which was first.)
fn edits_of(song: &str) -> String {
    format!("# edits of the song {:016x}", hash(song.as_bytes()))
}

impl Left {
    /// All that wait beside this song, the first first.
    fn all(path: &Path) -> Vec<Left> {
        let start = format!("{}.unsaved", path.file_name().unwrap_or_default().to_string_lossy());
        let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut all: Vec<(u32, PathBuf)> = files
            .filter_map(|file| {
                let name = file.file_name();
                let number = match name.to_str()?.strip_prefix(&start)? {
                    "" => 1,
                    more => more.strip_prefix('-')?.parse().ok()?,
                };
                Some((number, file.path()))
            })
            .collect();
        all.sort();
        all.into_iter().filter_map(|(_, path)| Some(Left { says: read(&path).ok()?, path })).collect()
    }

    /// Put these there, under the first name that nobody has.
    fn put(song: &Path, says: String) -> Result<Left, String> {
        let name = |n: u32| {
            let mut name = song.as_os_str().to_owned();
            name.push(if n == 1 { ".unsaved".to_string() } else { format!(".unsaved-{n}") });
            PathBuf::from(name)
        };
        let path = first_free(name, |path| fill(path, says.as_bytes()));
        Ok(Left { path: path.map_err(|e| format!("{}: {e}", name(1).display()))?, says })
    }

    /// Were they made in this song, as it is?
    fn is_of(&self, song: &str) -> bool {
        self.says.lines().next() == Some(&edits_of(song))
    }

    fn is_there(&self) -> bool {
        read(&self.path).as_ref() == Ok(&self.says)
    }

    /// They are saved or taken back. (If the file says something else by now, or is gone,
    /// another window did that.)
    fn remove(&self) -> Result<(), String> {
        if self.is_there() {
            std::fs::remove_file(&self.path).map_err(|e| format!("{}: {}", self.path.display(), e))?;
        }
        Ok(())
    }
}

/// A new file with this text, whole and on the disk, or none.
pub(crate) fn fill(path: &Path, text: &[u8]) -> std::io::Result<()> {
    /// "Not on this disk": a network drive on a Mac can't say when it's there.
    const CANNOT: [i32; 2] = if cfg!(target_os = "macos") { [45, 102] } else { [22, 95] };
    let mut f = std::fs::File::options().write(true).create_new(true).open(path)?;
    did("a new file is there, with nothing in it");
    // (until it's on the disk a power cut can leave it empty, though it has its name)
    let done = f.write_all(text).and_then(|()| match f.sync_all() {
        Err(e) if cfg!(unix) && e.raw_os_error().is_some_and(|n| CANNOT.contains(&n)) => Ok(()),
        done => done,
    });
    done.inspect(|_| did("the new file is whole")).inspect_err(|_| drop(std::fs::remove_file(path)))
}

pub(crate) fn read(path: &Path) -> Result<String, String> {
    crate::song::text_of(path)
}

/// Write beside the song, then let the two change places, if the song still says `was`.
/// False: somebody else has just saved there, and theirs is what it says.
pub(crate) fn write(path: &Path, was: &str, text: &str) -> Result<bool, String> {
    /// Two windows of this program may be saving at once, so no two saves share a file.
    static NUMBER: AtomicU32 = AtomicU32::new(1);
    let number = NUMBER.fetch_add(1, Relaxed);
    let replace = || -> std::io::Result<Result<bool, PathBuf>> {
        // (a link stays a link: what it points to is replaced)
        let path = std::fs::canonicalize(path)?;
        let named = |end: &str| {
            let mut name = std::ffi::OsString::from(".");
            name.push(path.file_name().unwrap_or_default());
            name.push(format!(".{}-{number}.{end}", std::process::id()));
            path.with_file_name(name)
        };
        let (new, old) = (named("tmp"), named("old"));
        // (what a program with our number has left there when it was killed)
        for left in [&new, &old] {
            put_away(left, &path, [was, text])?;
        }
        fill(&new, text.as_bytes())?;
        let done = change_places(&new, &path, &old, was);
        match put_away(&new, &path, [was, text])? {
            Some(beside) => Ok(Err(beside)),
            None => done.map(Ok),
        }
    };
    let name = path.display();
    replace().map_err(|e| format!("{name}: {e}"))?.map_err(|beside| {
        format!("{name} was saved twice in the same moment. The song has one of the two, and the other is in {}", beside.display())
    })
}

/// What has the new file's name now goes if it says one of these. If not, somebody has saved it
/// and it has no other place, so it gets a name that everybody sees.
fn put_away(left: &Path, song: &Path, known: [&str; 2]) -> std::io::Result<Option<PathBuf>> {
    let Ok(text) = std::fs::read(left) else { return Ok(None) };
    if known.iter().any(|known| known.as_bytes() == text) {
        let _ = std::fs::remove_file(left);
        did("what nobody needs is deleted");
        return Ok(None);
    }
    let name = |n: u32| song.with_extension(if n == 1 { "before.song".to_string() } else { format!("before-{n}.song") });
    let stays = |e: std::io::Error| std::io::Error::new(e.kind(), format!("{e}. A save of somebody else's is in {}", left.display()));
    let done = first_free(name, |to| places::place(left, to)).map(Some).map_err(stays);
    done.inspect(|_| did("somebody's save has a name that everybody sees"))
}

/// An editor that has found a file to write in it has emptied it after so long.
const AN_EDITOR: std::time::Duration = std::time::Duration::from_millis(10);

/// The new file comes to the song's place, and what stood there has the new one's name
/// then. If that isn't what had been read there, it goes back: somebody was faster. (An
/// editor that has only opened it goes on writing in the song's file so.)
/// `old` is a name that is free, for a disk that needs one more.
fn change_places(new: &Path, path: &Path, old: &Path, was: &str) -> std::io::Result<bool> {
    let is_read = |file: &Path| std::fs::read(file).map(|there| there == was.as_bytes());
    let may = std::fs::metadata(path)?.permissions();
    // (a new file may come there all the same: that is up to the folder)
    if may.readonly() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the song is read-only, so it stays as it is"));
    }
    std::fs::set_permissions(new, may)?;
    did("the new file has the song's permissions");
    #[cfg(windows)]
    let _held = places::hold(path)?;
    // (last of all, for a slow disk takes its time over the new one)
    if !is_read(path)? {
        return Ok(false);
    }
    #[cfg(test)]
    tests::meanwhile();
    match places::exchange(new, path, old) {
        // (on Windows only a new file that somebody puts there in the same instant is lost, and on
        // a stick, where a file has one name only, any save in it)
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
            std::fs::rename(new, path)?;
            did("the new file has replaced the song");
            return Ok(true);
        }
        done => done?,
    }
    // (an editor may have found this file before ours took the name, and empties it only now)
    let look_again = || {
        #[cfg(test)]
        tests::meanwhile();
        std::thread::sleep(AN_EDITOR);
        did("it is time for the second look");
        is_read(new)
    };
    if is_read(new).and_then(|same| if same { look_again() } else { Ok(false) }).unwrap_or(false) {
        return Ok(true);
    }
    #[cfg(test)]
    tests::meanwhile();
    places::exchange(new, path, old).map(|()| false)
}

/// Put something there under the first of these names that nobody has.
fn first_free(name: impl Fn(u32) -> PathBuf, put: impl Fn(&Path) -> std::io::Result<()>) -> std::io::Result<PathBuf> {
    let mut n = 1;
    loop {
        let path = name(n);
        match put(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{pyin, PitchSet};
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::io::BufRead;

    const REST: f64 = f64::NAN;

    thread_local! {
        /// What somebody does in the instants in which `write` isn't looking, one after the other.
        static MEANWHILE: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
        /// Or two files can't change places on this disk, as on Windows.
        static CAN_SWAP: Cell<bool> = const { Cell::new(true) };
        /// Or a file can have only one name, as on a stick.
        static CAN_LINK: Cell<bool> = const { Cell::new(true) };
        /// The program ends after so many steps of a save. (0: it doesn't.)
        static STEPS: Cell<u32> = const { Cell::new(0) };
    }

    pub(super) fn can_swap(yes: bool) {
        CAN_SWAP.set(yes);
    }

    pub(super) fn swap_or_not(new: &Path, path: &Path, how: u32) -> std::io::Result<()> {
        if CAN_SWAP.get() { places::rename(new, path, how) } else { Err(std::io::ErrorKind::Unsupported.into()) }
    }

    pub(super) fn link_or_not(file: &Path, name: &Path) -> std::io::Result<()> {
        if CAN_LINK.get() { std::fs::hard_link(file, name) } else { Err(std::io::ErrorKind::Unsupported.into()) }
    }

    /// A save has done one more step on the disk. If the program is to end after this one, it
    /// says so and does nothing more until it is killed.
    pub(crate) fn did(what: &str) {
        let left = STEPS.get();
        STEPS.set(left.saturating_sub(1));
        if left == 1 {
            println!("\nended after: {what}");
            std::thread::sleep(std::time::Duration::from_secs(60));
            std::process::exit(1);
        }
    }

    pub(super) fn meanwhile() {
        let next = MEANWHILE.with_borrow_mut(|all| (!all.is_empty()).then(|| all.remove(0)));
        if let Some(next) = next {
            next();
        }
    }

    /// Three notes: A4 and B4 slurred, a rest, C5. A second each.
    fn take() -> Analysis {
        let an = heard(&[(6900.0, 200), (7100.0, 200), (REST, 40), (7200.0, 200)]);
        assert_eq!(an.notes.len(), 3);
        an
    }

    /// A take on these pitches (cents), each for so many frames of 5 ms.
    fn heard(line: &[(f64, usize)]) -> Analysis {
        let cents: Vec<f64> = line.iter().flat_map(|&(c, n)| vec![c; n]).collect();
        let track = pyin::PitchTrack {
            hop: 0.005,
            f0: cents.iter().map(|&c| if c.is_nan() { 0.0 } else { pyin::hz_of(c) }).collect(),
            voiced_prob: vec![0.9; cents.len()],
            aperiodicity: vec![0.05; cents.len()],
            level_db: vec![-20.0; cents.len()],
        };
        let runs = notes::voiced_runs(&track);
        let (notes, curves, warnings) = notes::detect(&track, &Cuts::default());
        Analysis { rate: 44100, track, notes, curves, runs, warnings }
    }

    /// Cut the take as the song says, and list what it asks of each note.
    fn asks(text: &str, an: &mut Analysis) -> Vec<NoteSettings> {
        let req = request(text, "lead", &Request::default()).unwrap();
        an.cut(&req.cuts);
        assert!(an.warnings.is_empty(), "{:?}\n{}", an.warnings, text);
        let missing: Vec<String> = req.edits.iter().flat_map(|e| e.0.missing(&an.notes)).collect();
        assert!(missing.is_empty(), "{:?}\n{}", missing, text);
        let ask = |(k, n): (usize, &Note)| {
            let named = req.edits.iter().filter(|e| e.0.has(k + 1, n));
            named.fold(NoteSettings::default(), |sum, e| e.1.over(&sum))
        };
        an.notes.iter().enumerate().map(ask).collect()
    }

    fn pitches(text: &str, an: &mut Analysis) -> Vec<Option<f64>> {
        let to = |s: NoteSettings| match s.pitch {
            Some(PitchSet::To(c)) => Some(c),
            _ => None,
        };
        asks(text, an).into_iter().map(to).collect()
    }

    const SONG: &str = "bpm 120\n\
        \n\
        track   lead vocal=take.wav  at=8   # C#4 is mine\n\
        A4:2 B4:2\n\
        track bass\n\
        A2:4\n";

    #[test]
    fn an_edit_is_one_line_and_every_other_byte_stays() {
        for song in [SONG.to_string(), SONG.replace('\n', "\r\n")] {
            let mut an = take();
            let end = if song.contains('\r') { "\r\n" } else { "\n" };
            let new = rewrite(&song, "lead", &an, &Change::Set(1, &["pitch=C5"])).unwrap();
            let lines = new.split_inclusive('\n');
            let added: Vec<&str> = lines.filter(|l| l.starts_with("tune")).collect();
            assert_eq!(added.len(), 1, "{}", new);
            assert!(added[0].ends_with(&format!(" pitch=C5{}", end)), "{:?}", added);
            assert_eq!(new.replace(added[0], ""), song);
            assert_eq!(pitches(&new, &mut an), [None, Some(7200.0), None]);
            // the same note again: the same line
            let again = Change::Set(1, &["pitch=D5", "drift=0.5"]);
            let new = rewrite(&new, "lead", &an, &again).unwrap();
            assert_eq!(new.lines().filter(|l| l.starts_with("tune")).count(), 1, "{}", new);
            assert_eq!(pitches(&new, &mut an), [None, Some(7400.0), None]);
            assert_eq!(rewrite(&new, "lead", &an, &Change::PutBack(1)).unwrap(), song);
        }
    }

    #[test]
    fn a_song_that_ends_without_a_line_end_can_be_edited() {
        let an = take();
        let new = rewrite("track lead vocal=a.wav", "lead", &an, &Change::Cut(0.5)).unwrap();
        assert_eq!(new, "track lead vocal=a.wav\ntune lead cut @0.5s");
    }

    #[test]
    fn the_hand_has_the_last_word() {
        let mut an = take();
        let song = format!("{}tune lead 2 pitch=B4 # flat\ntune lead all pitch=keep\n", SONG);
        let new = rewrite(&song, "lead", &an, &Change::Set(1, &["pitch=C5"])).unwrap();
        assert!(new.starts_with(&song), "{}", new);
        assert_eq!(pitches(&new, &mut an), [None, Some(7200.0), None]);
        // nothing later speaks of drift: it goes on the note's last line
        let new = rewrite(&new, "lead", &an, &Change::Set(1, &["drift=0"])).unwrap();
        assert!(new.ends_with(" pitch=C5 drift=0\n"), "{}", new);
    }

    #[test]
    fn a_cut_leaves_every_edit_on_its_note() {
        let mut an = take();
        let song = format!("{}tune lead 2..3 vibrato=0\ntune lead 3 pitch=D5\n", SONG);
        let new = rewrite(&song, "lead", &an, &Change::Cut(0.5)).unwrap();
        assert_eq!(pitches(&new, &mut an), [None, None, None, Some(7400.0)]);
        let still: Vec<bool> =
            asks(&new, &mut an).iter().map(|s| s.vibrato == Some(0.0)).collect();
        assert_eq!(still, [false, false, true, true]);
        // a line that still finds its note stays as it was written
        let song = format!("{}tune lead 2 pitch=C5\n", SONG);
        let new = rewrite(&song, "lead", &take(), &Change::Cut(2.7)).unwrap();
        assert_eq!(new, format!("{}tune lead cut @2.7s\n", song));
        // and one that found none doesn't get one
        let song = format!("{}tune lead 4 pitch=C5\n", SONG);
        assert!(rewrite(&song, "lead", &take(), &Change::Cut(2.7)).is_err());
    }

    #[test]
    fn a_moved_border_leaves_every_edit_on_its_note() {
        // a short note slurred into a long one, and the border between them
        // moved to before the short one's middle
        let mut an = heard(&[(7200.0, 30), (7700.0, 100)]);
        let border = an.notes[1].start;
        assert!(an.notes.len() == 2 && border < 0.19, "{:?}", an.notes);
        let song = rewrite(SONG, "lead", &an, &Change::Set(0, &["pitch=D5"])).unwrap();
        let new = rewrite(&song, "lead", &an, &Change::Cut(border - 0.095)).unwrap();
        assert_eq!(pitches(&new, &mut an), [Some(7400.0), None], "{}", new);
        assert!((an.notes[1].start - (border - 0.095)).abs() < 1e-9, "{:?}", an.notes);
        // and back
        let back = rewrite(&new, "lead", &an, &Change::Uncut(1)).unwrap();
        assert_eq!(pitches(&back, &mut an), [Some(7400.0), None], "{}", back);
        assert_eq!(an.notes[1].start, border);
    }

    #[test]
    fn a_cut_that_cannot_be_made_is_not_written() {
        let an = take();
        for t in [2.1, 3.19] {
            assert!(rewrite(SONG, "lead", &an, &Change::Cut(t)).is_err(), "a cut at {} s", t);
        }
        let border = an.notes[1].start;
        assert_eq!(rewrite(SONG, "lead", &an, &Change::Cut(border)).unwrap(), SONG);
        assert!(rewrite(SONG, "lead", &an, &Change::Uncut(2)).is_err(), "joined over a rest");
        assert!(rewrite(SONG, "bass", &an, &Change::Cut(0.5)).is_err(), "bass is no vocal");
    }

    #[test]
    fn a_border_goes_and_comes_back() {
        let mut an = take();
        // one the tuner heard, and back by putting the whole note back
        let joined = rewrite(SONG, "lead", &an, &Change::Uncut(1)).unwrap();
        assert_eq!(asks(&joined, &mut an).len(), 2, "{}", joined);
        assert_eq!(rewrite(&joined, "lead", &an, &Change::PutBack(0)).unwrap(), SONG);
        // one set by hand
        let mut an = take();
        let cut = rewrite(SONG, "lead", &an, &Change::Cut(0.5)).unwrap();
        assert_eq!(asks(&cut, &mut an).len(), 4, "{}", cut);
        assert_eq!(rewrite(&cut, "lead", &an, &Change::Uncut(1)).unwrap(), SONG);
        // two joins, one over the other, both go
        let song = format!("{}tune lead join @0s..2s\ntune lead join @0s..3.2s\n", SONG);
        let mut whole = take();
        assert_eq!(asks(&song, &mut whole).len(), 1);
        assert_eq!(rewrite(&song, "lead", &whole, &Change::PutBack(0)).unwrap(), SONG);
        // one the tuner heard, next to a note cut by hand: the cut stays
        let both = rewrite(&cut, "lead", &an, &Change::Uncut(2)).unwrap();
        assert_eq!(asks(&both, &mut an).len(), 3, "{}", both);
        assert!((an.notes[1].start - 0.5).abs() < 1e-9 && an.notes[1].end > 1.9, "{}", both);
    }

    #[test]
    fn a_join_shorter_than_its_notes_is_edited_like_a_long_one() {
        let song = format!("{}tune lead join @0.92s..1.1s\n", SONG);
        let mut an = take();
        assert_eq!(asks(&song, &mut an).len(), 2, "{}", song);
        // it goes with the note it made
        assert_eq!(rewrite(&song, "lead", &an, &Change::PutBack(0)).unwrap(), SONG);
        // a cut inside it is made and taken away again
        let cut = rewrite(&song, "lead", &an, &Change::Cut(1.05)).unwrap();
        assert_eq!(asks(&cut, &mut an).len(), 3, "{}", cut);
        assert!((an.notes[1].start - 1.05).abs() < 1e-9, "{:?}", an.notes);
        assert_eq!(rewrite(&cut, "lead", &an, &Change::Uncut(1)).unwrap(), song);
    }

    #[test]
    fn a_join_made_here_takes_in_no_third_note() {
        let spans = |an: &Analysis| -> Vec<(usize, usize, bool)> {
            an.notes.iter().map(|n| (n.a, n.b, n.joined)).collect()
        };
        // four notes of 30 to 205 ms, slurred or with a consonant between
        let (long, gaps) = ([6, 13, 17, 41], [0, 7]);
        let (mut made, mut beside_short) = (0, 0);
        for take in 0..4usize.pow(4) * 8 {
            let mut line = Vec::new();
            for k in 0..4 {
                let cents = if k % 2 == 0 { 6900.0 } else { 8100.0 };
                line.push((cents, long[take / 4usize.pow(k) % 4]));
                line.push((REST, if k < 3 { gaps[take / 256 >> k & 1] } else { 0 }));
            }
            let first = heard(&line);
            for k in 1..first.notes.len() {
                // this border, and then those of the note it made
                let (mut song, mut an) = (SONG.to_string(), first.clone());
                while an.notes.len() > 1 {
                    let k = k.min(an.notes.len() - 1);
                    let mut want = spans(&an);
                    let two = (want[k - 1], want.remove(k));
                    want[k - 1].1 = two.1 .1;
                    song = rewrite(&song, "lead", &an, &Change::Uncut(k)).unwrap();
                    let cuts = request(&song, "lead", &Request::default()).unwrap().cuts;
                    // it is written in steps of 10 ms, so up to 5 ms beside them
                    let &(from, to) = cuts.join.last().unwrap();
                    let off = (from - two.0 .0 as f64 * 0.005).abs();
                    let off = off.max((to - two.1 .1 as f64 * 0.005).abs());
                    assert!(off < 0.0051, "{:?}: {} s beside {:?}", line, off, two);
                    beside_short += (k > 1 && want[k - 2].1 - want[k - 2].0 < 12
                        || want.get(k).map_or(false, |s| s.1 - s.0 < 12)) as usize;
                    an.cut(&cuts);
                    assert_eq!((spans(&an), an.warnings.len()), (want, 0), "{:?}
{}", line, song);
                    made += 1;
                }
            }
        }
        println!("{made} joins made, {beside_short} of them beside a note under 60 ms");
        assert!(made > 1000 && beside_short > 100, "{} {}", made, beside_short);
    }

    #[test]
    fn a_line_that_counts_past_the_last_note_names_its_notes_anew() {
        let line: Vec<(f64, usize)> =
            (0..5).map(|k| (6900.0 + 200.0 * (k % 2) as f64, 100)).collect();
        let mut an = heard(&line);
        assert_eq!(an.notes.len(), 5, "{:?}", an.notes);
        let song = format!("{}tune lead 3..5 vibrato=0\n", SONG);
        let new = rewrite(&song, "lead", &an, &Change::Uncut(4)).unwrap();
        let still: Vec<bool> =
            asks(&new, &mut an).iter().map(|s| s.vibrato == Some(0.0)).collect();
        assert_eq!(still, [false, false, true, true], "{}", new);
    }

    #[test]
    fn a_joined_note_comes_apart_with_its_border_moved() {
        // the last note is so short that its middle is where the joined
        // note was, once the border before it has moved
        let mut an = heard(&[(6900.0, 200), (7100.0, 200), (8100.0, 14)]);
        assert_eq!(an.notes.len(), 3, "{:?}", an.notes);
        let (border, end) = (an.notes[2].start, an.notes[2].end);
        let cut = border - 0.095;
        assert!(0.5 * (cut + end) < border - 0.002, "{:?}", an.notes);
        let song = rewrite(SONG, "lead", &an, &Change::Uncut(1)).unwrap();
        assert_eq!(asks(&song, &mut an).len(), 2, "{}", song);
        let song = rewrite(&song, "lead", &an, &Change::Cut(cut)).unwrap();
        assert_eq!(asks(&song, &mut an).len(), 2, "{}", song);
        // the short one is not what the join made
        assert_eq!(rewrite(&song, "lead", &an, &Change::PutBack(1)).unwrap(), song);
        let apart = rewrite(&song, "lead", &an, &Change::PutBack(0)).unwrap();
        assert_eq!(asks(&apart, &mut an).len(), 3, "{}", apart);
        assert!((an.notes[2].start - cut).abs() < 0.003, "{:?}", an.notes);
    }

    #[test]
    fn one_note_goes_back_and_the_others_keep_their_edit() {
        let mut an = take();
        let song = format!("{}tune lead all drift=0.5\ntune lead 1..3 vibrato=0.5\n", SONG);
        let new = rewrite(&song, "lead", &an, &Change::PutBack(1)).unwrap();
        let left: Vec<_> = asks(&new, &mut an).iter().map(|s| (s.drift, s.vibrato)).collect();
        assert_eq!(left, [(Some(0.5), Some(0.5)), (Some(0.5), None), (Some(0.5), Some(0.5))]);
    }

    /// A song file of its own for a test, gone with it.
    struct File(PathBuf);

    impl File {
        fn new(name: &str, text: &str) -> File {
            let name = format!("patina-desk-{}-{}", name, std::process::id());
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("desk.song"), text).unwrap();
            File(dir)
        }
        fn path(&self) -> PathBuf {
            self.0.join("desk.song")
        }
        fn text(&self) -> String {
            std::fs::read_to_string(self.path()).unwrap()
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn beside(path: &Path) -> PathBuf {
        path.with_extension("song.unsaved")
    }

    #[test]
    fn nothing_is_written_before_it_is_saved() {
        let file = File::new("save", SONG);
        let an = take();
        let mut desk = Desk::open(&file.path()).unwrap();
        let edit = Change::Set(0, &["pitch=G4"]);
        assert!(!desk.unsaved());
        assert!(desk.change("lead", &an, &edit).unwrap());
        assert!(!desk.change("lead", &an, &edit).unwrap(), "the same edit twice");
        assert!(desk.unsaved());
        assert_eq!(file.text(), SONG);
        // undone, there is nothing left to save
        assert!(desk.undo() && !desk.undo() && !desk.unsaved());
        assert!(desk.redo() && !desk.redo() && desk.unsaved());
        assert_eq!(file.text(), SONG);
        assert_eq!(desk.save(), Ok(Saved::Yes));
        assert!(!desk.unsaved());
        assert_eq!(file.text(), desk.text());
        assert_ne!(file.text(), SONG);
        // a step back over the save is an edit again
        assert!(desk.undo() && desk.unsaved());
        assert_eq!(std::fs::read_dir(&file.0).unwrap().count(), 1, "a file was left behind");
    }

    #[test]
    fn edits_that_were_not_saved_wait_beside_the_song() {
        let file = File::new("left", SONG);
        let beside = beside(&file.path());
        let an = take();
        let mut desk = Desk::open(&file.path()).unwrap();
        desk.leave().unwrap();
        assert!(!beside.exists(), "there was nothing to leave");
        assert!(desk.change("lead", &an, &Change::Set(0, &["pitch=G4"])).unwrap());
        let edited = desk.text().to_string();
        desk.leave().unwrap();
        assert_eq!(file.text(), SONG, "the song was written");

        // they are there again, still not saved, and can be undone
        let mut desk = Desk::open(&file.path()).unwrap();
        assert!(desk.found() && desk.unsaved() && desk.text() == edited);
        assert!(desk.undo() && !desk.unsaved() && desk.text() == SONG);
        assert!(!beside.exists(), "taken back, and still waiting");
        assert!(desk.redo());
        desk.leave().unwrap();
        assert!(beside.exists());
        assert_eq!(desk.save(), Ok(Saved::Yes));
        assert_eq!(file.text(), edited);
        assert!(!beside.exists(), "saved, and still waiting");
        assert!(!Desk::open(&file.path()).unwrap().found());
    }

    #[test]
    fn only_the_vocals_that_were_edited_wait_and_come_back() {
        let song = "track lead vocal=a.wav\nA4:2\ntrack back vocal=b.wav\ntune back 1 pitch=E3\n";
        let file = File::new("two", song);
        let open = || Desk::open(&file.path()).unwrap();
        let (an, edit) = (take(), Change::Set(0, &["pitch=G4"]));
        let mut desk = open();
        assert!(desk.change("lead", &an, &edit).unwrap());
        let mine = desk.text().lines().find(|l| l.starts_with("tune lead")).unwrap().to_string();
        // somebody else works on the other vocal while it is open here
        let theirs = song.replace("E3", "F3");
        std::fs::write(file.path(), &theirs).unwrap();
        desk.leave().unwrap();
        let waits = std::fs::read_to_string(beside(&file.path())).unwrap();
        assert_eq!(waits, format!("{}\ntrack lead vocal=a.wav\n{}\n", edits_of(song), mine));

        let mut desk = open();
        assert!(desk.older(), "the song was changed, and nobody is asked");
        assert_eq!(desk.text(), theirs);
        desk.bring_back().unwrap();
        assert_eq!(desk.text(), theirs.replace("a.wav\n", &format!("a.wav\n{}\n", mine)));
        // both edited: both wait
        assert!(desk.change("back", &an, &edit).unwrap());
        let both = desk.text().to_string();
        desk.leave().unwrap();
        let desk = open();
        assert!(desk.found() && !desk.older());
        assert_eq!(desk.text(), both);
        // every edit put back is an edit too
        let mut desk = open();
        assert_eq!(desk.save(), Ok(Saved::Yes));
        assert!(desk.change("lead", &an, &Change::PutBack(0)).unwrap());
        desk.leave().unwrap();
        assert!(!open().text().contains("tune lead"));
    }

    #[test]
    fn a_song_newer_than_the_unsaved_edits_is_not_covered_up() {
        let file = File::new("older", SONG);
        let beside = beside(&file.path());
        let mut desk = Desk::open(&file.path()).unwrap();
        assert!(desk.change("lead", &take(), &Change::Set(0, &["pitch=G4"])).unwrap());
        let mine = desk.text().lines().find(|l| l.starts_with("tune")).unwrap().to_string();
        desk.leave().unwrap();
        let theirs = SONG.replace("120", "90").replace("A2:4\n", "A2:4\ntune lead 2 drift=0\nC3:4");
        std::fs::write(file.path(), &theirs).unwrap();
        let open = || Desk::open(&file.path()).unwrap();

        // the song as it is, and closing the window decides nothing
        let mut desk = open();
        assert!(desk.older() && !desk.found() && !desk.unsaved());
        assert_eq!(desk.text(), theirs);
        desk.leave().unwrap();
        // brought back: only the edits, not saved, and one undo from gone
        let mut desk = open();
        assert!(desk.older());
        desk.bring_back().unwrap();
        assert!(!desk.older() && desk.unsaved());
        assert_eq!(desk.text(), theirs.replace("tune lead 2 drift=0", &mine));
        assert_eq!(file.text(), theirs);
        assert!(beside.exists(), "not saved, and gone");
        // or not wanted
        let mut desk = open();
        desk.drop_older().unwrap();
        assert!(!desk.older() && !desk.unsaved() && !beside.exists());
        assert_eq!((desk.text(), file.text()), (theirs.as_str(), theirs.clone()));
        // edits that the newer song has are no question
        std::fs::write(&beside, SONG.replace("A2:4\n", "A2:4\ntune lead 2 drift=0\n")).unwrap();
        assert!(!open().older() && !beside.exists());
    }

    #[test]
    fn saving_changes_only_this_tracks_tune_lines() {
        let song = "# mine\r\nbpm 120\r\n\r\ntrack lead  vocal=a.wav\t at=8  # one\r\n\
            tune back 1 pitch=E3   # not this one\r\ntune lead 3 drift=0  # nor this\r\n\
            A4:2   B4:2\r\ntrack back vocal=b.wav\r\n  tune lead all vibrato=1\r\n# end";
        let file = File::new("bytes", song);
        let mut an = take();
        let mut desk = Desk::open(&file.path()).unwrap();
        for change in [Change::Set(0, &["pitch=G4"]), Change::Cut(1.5), Change::PutBack(3)] {
            assert_eq!(desk.change("lead", &an, &change), Ok(true), "{:?}", change);
            asks(desk.text(), &mut an);
        }
        assert_eq!(desk.save(), Ok(Saved::Yes));
        let rest = |text: &str| -> String {
            text.split_inclusive('\n').filter(|l| !l.trim_start().starts_with("tune lead")).collect()
        };
        assert_eq!(rest(&file.text()), rest(song));
        assert_ne!(file.text(), song);
    }

    #[test]
    fn a_song_changed_outside_is_asked_about_and_not_overwritten() {
        let an = take();
        let theirs = SONG.replace("120", "90").replace("A2:4\n", "A2:4\ntune lead 2 drift=0\nC3:4");
        let edited = |file: &File| {
            let mut desk = Desk::open(&file.path()).unwrap();
            assert!(desk.change("lead", &an, &Change::Set(0, &["pitch=G4"])).unwrap());
            std::fs::write(file.path(), &theirs).unwrap();
            assert_eq!(desk.save(), Ok(Saved::Changed));
            assert_eq!(file.text(), theirs);
            assert!(desk.unsaved() && desk.text().contains("pitch=G4"), "the edit is gone");
            // both have edited this vocal; undone, only they have
            assert!(!desk.is_current() && desk.clash().as_deref() == Some("lead"));
            assert!(desk.undo() && desk.clash().is_none() && desk.redo());
            std::fs::write(file.path(), SONG.replace("120", "90")).unwrap();
            assert!(!desk.is_current() && desk.clash().is_none(), "they changed the tempo only");
            std::fs::write(file.path(), &theirs).unwrap();
            desk
        };
        // theirs
        let file = File::new("theirs", SONG);
        let mut desk = edited(&file);
        desk.take_theirs().unwrap();
        assert_eq!(desk.text(), theirs);
        assert!(!desk.unsaved() && !desk.undo());
        assert_eq!(file.text(), theirs);
        // mine: this track's edits as they are here, and the rest theirs
        let file = File::new("mine", SONG);
        let mut desk = edited(&file);
        let mine = desk.text().lines().find(|l| l.starts_with("tune")).unwrap().to_string();
        desk.save_into_theirs().unwrap();
        assert_eq!(file.text(), theirs.replace("tune lead 2 drift=0", &mine));
        assert!(!desk.unsaved());
        assert_eq!(desk.save(), Ok(Saved::Yes));
        // an edit that was undone doesn't undo theirs
        let file = File::new("undone", SONG);
        let mut desk = edited(&file);
        assert!(desk.undo());
        desk.save_into_theirs().unwrap();
        assert_eq!(file.text(), theirs);
        // a song of theirs that has no edits and ends without a line end
        let bare = "track lead vocal=a.wav";
        let both = format!("{}\n{}", bare, mine);
        assert_eq!(graft(&both, bare, "lead").unwrap(), both);
        // and one of mine that has none any more
        assert_eq!(graft(bare, &both, "lead").unwrap(), format!("{}\n", bare));
    }

    #[test]
    fn a_cut_lands_where_it_was_shown() {
        // (in the third, the first two notes are one by a join shorter than both)
        let join = format!("{}tune lead join @0.92s..1.1s\n", SONG);
        let mut joined = heard(&[(6900.0, 200), (7100.0, 200), (6900.0, 200)]);
        assert_eq!(asks(&join, &mut joined).len(), 2, "{:?}", joined.notes);
        let short = heard(&[(7200.0, 30), (7700.0, 100)]);
        for (song, an) in [(SONG, take()), (SONG, short), (join.as_str(), joined)] {
            let file = File::new("show", song);
            let mut desk = Desk::open(&file.path()).unwrap();
            let old: Vec<f64> = an.notes.iter().map(|n| n.start).collect();
            let (mut moved, mut split) = (0, 0);
            for j in 0..170 {
                let t = 0.02 * j as f64;
                let shown = desk.try_cut("lead", &an, t);
                let made = desk.change("lead", &an, &Change::Cut(t)).unwrap_or(false);
                assert_eq!(shown.is_some(), made, "at {} s", t);
                let Some((at, gone)) = shown else { continue };
                let mut now = an.clone();
                asks(desk.text(), &mut now);
                let new: Vec<f64> = now.notes.iter().map(|n| n.start).collect();
                let mut want: Vec<f64> = old.iter().copied().filter(|&b| Some(b) != gone).collect();
                want.push(at);
                want.sort_by(f64::total_cmp);
                assert_eq!(new, want, "at {} s", t);
                assert!((at - t).abs() <= 0.0026);
                *(if gone.is_some() { &mut moved } else { &mut split }) += 1;
                assert!(desk.undo());
            }
            assert!(moved > 0 && split > 0, "{} moved, {} split", moved, split);
        }
    }

    #[test]
    fn a_cut_where_a_moved_border_was_lands_where_it_was_shown() {
        // a short note slurred on both sides: a cut moves its start, and
        // the next is made exactly where that start was
        let mut an = heard(&[(6900.0, 200), (8100.0, 14), (7100.0, 200)]);
        assert_eq!(an.notes.len(), 3, "{:?}", an.notes);
        let (start, end) = (an.notes[1].start, an.notes[2].start);
        assert!(end - start <= 0.1, "{:?}", an.notes);
        let file = File::new("again", SONG);
        let mut desk = Desk::open(&file.path()).unwrap();
        assert!(desk.change("lead", &an, &Change::Cut(start - 0.06)).unwrap());
        asks(desk.text(), &mut an);
        assert_eq!(an.notes.len(), 3, "{:?}", an.notes);
        let shown = desk.try_cut("lead", &an, start);
        assert_eq!(shown, Some((start, Some(end))));
        assert!(desk.change("lead", &an, &Change::Cut(start)).unwrap());
        asks(desk.text(), &mut an);
        assert_eq!(an.notes.len(), 3, "{:?}", an.notes);
        assert_eq!(an.notes[2].start, start);
    }

    /// Like most editors: the new text is a file of its own first, and takes the song's name.
    fn save_as_an_editor(path: &Path, text: &str) {
        let new = path.with_extension("swp");
        std::fs::write(&new, text).unwrap();
        std::fs::rename(new, path).unwrap();
    }

    /// An editor saves after our last look at the file and before ours has come there.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_save_in_the_very_same_moment_is_not_written_over() {
        let theirs = SONG.replace("120", "90");
        for (is_open, swaps) in [(false, true), (true, true), (false, false), (true, false)] {
            can_swap(swaps);
            let file = File::new("moment", SONG);
            let mut desk = Desk::open(&file.path()).unwrap();
            assert!(desk.change("lead", &take(), &Change::Set(0, &["pitch=G4"])).unwrap());
            let mine = desk.text().to_string();
            let open = std::rc::Rc::new(RefCell::new(None));
            let (path, text, opened) = (file.path(), theirs.clone(), open.clone());
            MEANWHILE.with_borrow_mut(|all| {
                all.push(Box::new(move || match is_open {
                    false => save_as_an_editor(&path, &text),
                    // (others empty the song's own file, and write in it an instant later)
                    true => *opened.borrow_mut() = Some(std::fs::File::create(path).unwrap()),
                }))
            });
            let saved = desk.save();
            if let Some(mut song) = open.take() {
                song.write_all(theirs.as_bytes()).unwrap();
            }
            assert_eq!(file.text(), theirs, "their save is gone, and here one hears {saved:?}");
            assert_eq!(saved, Ok(Saved::Changed));
            assert!(desk.unsaved() && desk.text() == mine);
            assert_eq!(std::fs::read_dir(&file.0).unwrap().count(), 1, "a file was left behind");
            // and then both are in it
            desk.save_into_theirs().unwrap();
            assert_eq!(file.text(), mine.replace("120", "90"));
        }
    }

    /// Another window of this program saves in that moment, and has a new file of its own for it.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn two_windows_that_save_at_once_share_no_file() {
        let file = File::new("share", SONG);
        let [one, two] = ["90", "80"].map(|bpm| SONG.replace("120", bpm));
        let (path, text) = (file.path(), two.clone());
        MEANWHILE.with_borrow_mut(|all| all.push(Box::new(move || assert_eq!(write(&path, SONG, &text), Ok(true)))));
        assert_eq!(write(&file.path(), SONG, &one), Ok(false));
        assert_eq!(file.text(), two);
        assert_eq!(std::fs::read_dir(&file.0).unwrap().count(), 1, "a file was left behind");
    }

    /// An editor has found the song's file before ours takes the name, and empties it only once
    /// we have looked at what came out.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn what_an_editor_writes_right_after_our_look_is_not_lost() {
        let [ours, theirs] = ["90", "80"].map(|bpm| SONG.replace("120", bpm));
        for swaps in [true, false] {
            can_swap(swaps);
            let file = File::new("late", SONG);
            let editor = std::rc::Rc::new(RefCell::new(None));
            let save = |editor: &RefCell<Option<std::fs::File>>, text: &str| {
                if let Some(mut song) = editor.take() {
                    song.set_len(0).unwrap();
                    song.write_all(text.as_bytes()).unwrap();
                }
            };
            let (path, finds) = (file.path(), editor.clone());
            let (text, writes) = (theirs.clone(), editor.clone());
            MEANWHILE.with_borrow_mut(|all| {
                all.push(Box::new(move || *finds.borrow_mut() = Some(std::fs::File::options().write(true).open(path).unwrap())));
                all.push(Box::new(move || save(&writes, &text)));
            });
            let saved = write(&file.path(), SONG, &ours);
            // (if nobody has looked twice, they write now)
            save(&editor, &theirs);
            assert_eq!(file.text(), theirs, "their save is gone, and here one hears {saved:?}");
            assert_eq!(saved, Ok(false));
            assert_eq!(std::fs::read_dir(&file.0).unwrap().count(), 1, "a file was left behind");
        }
    }

    /// On Windows an editor that writes in the song's file at that moment is told that it can't.
    #[cfg(windows)]
    #[test]
    fn nobody_can_write_in_the_song_between_our_look_and_our_save() {
        let file = File::new("held", SONG);
        let path = file.path();
        let ours = SONG.replace("120", "90");
        MEANWHILE.with_borrow_mut(|all| {
            all.push(Box::new(move || {
                let turned_away = std::fs::write(path, "theirs").map_err(|e| e.raw_os_error());
                assert_eq!(turned_away, Err(Some(32)), "they could save, and ours goes over it");
            }))
        });
        assert_eq!(write(&file.path(), SONG, &ours), Ok(true));
        assert_eq!(file.text(), ours);
        // and right afterwards they can again
        std::fs::write(file.path(), "theirs").unwrap();
        // while they have it open to write, we say so, and nothing is written
        let theirs = std::fs::File::options().append(true).open(file.path()).unwrap();
        assert!(write(&file.path(), "theirs", &ours).is_err());
        drop(theirs);
        assert_eq!(file.text(), "theirs");
        assert_eq!(std::fs::read_dir(&file.0).unwrap().count(), 1, "a file was left behind");
    }

    /// They save once more while their first save is on its way back into its place.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn of_two_saves_in_the_very_same_moment_both_are_kept() {
        [true, false].into_iter().for_each(both_are_kept);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn both_are_kept(swaps: bool) {
        can_swap(swaps);
        let file = File::new("moments", SONG);
        let mut desk = Desk::open(&file.path()).unwrap();
        assert!(desk.change("lead", &take(), &Change::Set(0, &["pitch=G4"])).unwrap());
        let saves = ["90", "80"].map(|bpm| SONG.replace("120", bpm));
        for text in saves.clone() {
            let path = file.path();
            MEANWHILE.with_borrow_mut(|all| all.push(Box::new(move || save_as_an_editor(&path, &text))));
        }
        let said = desk.save();
        let mut there: Vec<PathBuf> = std::fs::read_dir(&file.0).unwrap().map(|file| file.unwrap().path()).collect();
        there.sort();
        let mut texts: Vec<String> = there.iter().map(|file| std::fs::read_to_string(file).unwrap()).collect();
        texts.sort();
        assert_eq!(texts, [saves[1].clone(), saves[0].clone()], "one of their saves is gone: {there:?}");
        assert!(said.is_err_and(|said| said.contains("desk.before.song")), "nobody hears where the other one is");
        assert!(desk.unsaved());
    }

    /// The program is killed after each step of a save, one after the other. Each time the song is
    /// there and whole, and so are the edit and what somebody else has saved in that very moment.
    #[test]
    fn wherever_a_save_is_ended_the_song_is_there() {
        const SONG_IS: &str = "PATINA_TEST_ENDED_SONG";
        const HOW: &str = "PATINA_TEST_ENDED_HOW";
        let theirs = ["90", "80"].map(|bpm| SONG.replace("120", bpm));
        if let (Some(path), Ok(how)) = (std::env::var_os(SONG_IS), std::env::var(HOW)) {
            // (in here we save, and are killed)
            let how: Vec<u32> = how.split(' ').map(|n| n.parse().unwrap()).collect();
            let path = PathBuf::from(path);
            let mut desk = Desk::open(&path).unwrap();
            assert!(desk.found());
            can_swap(how[0] == 1);
            CAN_LINK.set(how[1] == 1);
            STEPS.set(how[3]);
            for text in theirs.into_iter().take(how[2] as usize) {
                let path = path.clone();
                let save = move || {
                    save_as_an_editor(&path, &text);
                    println!("\nthey have saved");
                };
                MEANWHILE.with_borrow_mut(|all| all.push(Box::new(save)));
            }
            let said = desk.save();
            assert_eq!(said == Ok(Saved::Yes), how[2] == 0, "{said:?}");
            return;
        }
        let (an, edit) = (take(), Change::Set(0, &["pitch=G4"]));
        let ours = rewrite(SONG, "lead", &an, &edit).unwrap();
        let texts = [("old", SONG), ("new", ours.as_str()), ("their first", theirs[0].as_str()), ("their second", theirs[1].as_str())];
        // a step that only this kind of disk has, whether files can change places there, and
        // whether one can have two names
        let disks = [
            ("the two have changed places", 1, 1),
            ("the song has a second name", 0, 1),
            ("the new file has replaced the song", 0, 0),
        ];
        for (its_step, swaps, links) in disks {
            if cfg!(windows) && links == 1 {
                continue;
            }
            // (with one name only, what they save in that moment is lost, and that is known)
            for saves in 0..=2 * links {
                let mut steps: Vec<String> = Vec::new();
                loop {
                    let file = File::new("ended", SONG);
                    let mut desk = Desk::open(&file.path()).unwrap();
                    assert!(desk.change("lead", &an, &edit).unwrap());
                    desk.leave().unwrap();
                    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                        .args(["--exact", "tune::desk::tests::wherever_a_save_is_ended_the_song_is_there", "--nocapture"])
                        .env(SONG_IS, file.path())
                        .env(HOW, format!("{swaps} {links} {saves} {}", steps.len() + 1))
                        .stdout(std::process::Stdio::piped())
                        .spawn()
                        .unwrap();
                    let (mut ended, mut saved) = (None, 0);
                    for line in std::io::BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
                        saved += (line == "they have saved") as usize;
                        ended = line.strip_prefix("ended after: ").map(String::from);
                        if ended.is_some() {
                            child.kill().unwrap();
                            break;
                        }
                    }
                    let end = child.wait().unwrap();
                    assert!(ended.is_some() || end.success(), "the save itself went wrong");

                    let at = format!("{its_step}, {saves} saves of theirs, ended after {ended:?}");
                    let there: Vec<(String, String)> = std::fs::read_dir(&file.0)
                        .unwrap()
                        .map(|file| file.unwrap())
                        .map(|file| (file.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(file.path()).unwrap()))
                        .collect();
                    let song = there.iter().find(|file| file.0 == "desk.song");
                    let song = song.unwrap_or_else(|| panic!("{at}: the song is gone. There is {there:?}"));
                    let whose = texts.iter().find(|text| text.1 == song.1);
                    let whose = whose.unwrap_or_else(|| panic!("{at}: the song isn't whole: {:?}", song.1)).0;
                    let hidden: Vec<&str> = there.iter().map(|file| file.0.as_str()).filter(|name| name.starts_with('.')).collect();
                    let mut only_hidden = 0;
                    for text in &theirs[..saved] {
                        let mut has = there.iter().filter(|file| file.1 == *text).peekable();
                        assert!(has.peek().is_some(), "{at}: a save of theirs is gone. There is {there:?}");
                        only_hidden += has.all(|file| file.0.starts_with('.')) as u32;
                    }
                    println!("ENDED {at}: the song is the {whose} one, hidden {hidden:?}, saves of theirs that are only there: {only_hidden}");
                    assert!(ended.is_some() || hidden.is_empty(), "{at}: {hidden:?} was left behind");

                    let mut desk = Desk::open(&file.path()).unwrap();
                    assert!(desk.older() || desk.text().contains("pitch=G4"), "{at}: the edit is gone");
                    // and somebody who opens it now and saves once takes nothing away either
                    if !desk.unsaved() {
                        assert!(desk.change("lead", &an, &Change::Set(1, &["pitch=C5"])).unwrap());
                    }
                    assert_eq!(desk.save(), Ok(Saved::Yes), "{at}");
                    let now = read(&file.path()).unwrap_or_else(|e| panic!("{at}, and saved once more: {e}"));
                    assert_eq!(now, desk.text(), "{at}, and saved once more");
                    for (name, text) in there.iter().filter(|file| theirs.contains(&file.1) && file.0 != "desk.song") {
                        assert_eq!(read(&file.0.join(name)).as_ref(), Ok(text), "{at}, and saved once more: a save of theirs is gone");
                    }
                    let Some(step) = ended else { break };
                    steps.push(step);
                }
                if !steps.iter().any(|step| step == its_step) {
                    assert_eq!(swaps, 1, "this way was never gone: {steps:?}");
                    println!("NOT TESTED: files can't change places on this disk");
                }
            }
        }
    }

    /// Somebody has marked the song as not to be changed. The edits wait beside it then.
    #[test]
    fn a_song_that_is_read_only_stays_as_it_is() {
        let file = File::new("locked", SONG);
        let mut desk = Desk::open(&file.path()).unwrap();
        assert!(desk.change("lead", &take(), &Change::Set(0, &["pitch=G4"])).unwrap());
        let may = std::fs::metadata(file.path()).unwrap().permissions();
        let mut locked = may.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(file.path(), locked).unwrap();
        let said = desk.save();
        assert_eq!(file.text(), SONG, "it was changed all the same: {said:?}");
        assert!(said.is_err_and(|said| said.contains("read-only")));
        assert_eq!(std::fs::read_dir(&file.0).unwrap().count(), 1, "a file was left behind");
        desk.leave().unwrap();
        assert!(Desk::open(&file.path()).unwrap().found(), "the edits are gone");
        // and once it may be changed again they come into it
        std::fs::set_permissions(file.path(), may).unwrap();
        assert_eq!(desk.save(), Ok(Saved::Yes));
        assert!(file.text().contains("pitch=G4"));
    }

    /// Two windows have the song open and close one after the other, as they do when
    /// somebody logs out. Nobody is asked then, so both edits have to wait.
    #[test]
    fn of_two_windows_that_close_neither_takes_the_others_edits() {
        let song = "track lead vocal=a.wav\nA4:2\ntrack back vocal=b.wav\n";
        let file = File::new("windows", song);
        let open = || Desk::open(&file.path()).unwrap();
        let an = take();
        let (mut one, mut two) = (open(), open());
        assert!(one.change("lead", &an, &Change::Set(0, &["pitch=G4"])).unwrap());
        assert!(two.change("back", &an, &Change::Set(1, &["pitch=C5"])).unwrap());
        one.leave().unwrap();
        two.leave().unwrap();
        let mut seen = String::new();
        for _ in 0..2 {
            let mut desk = open();
            if desk.older() {
                desk.bring_back().unwrap();
            }
            seen += desk.text();
            let _ = desk.save().unwrap();
        }
        assert!(seen.contains("pitch=C5"), "the second window's edit is gone:\n{seen}");
        assert!(seen.contains("pitch=G4"), "the first window's edit is gone:\n{seen}");
    }

    /// Edits wait from the last time. The disk is full when the window closes again: the
    /// new ones can't be kept, and that is said, but the old ones were safe already.
    #[cfg(unix)]
    #[test]
    fn a_full_disk_takes_nothing_that_waits_already() {
        const SONG_IS: &str = "PATINA_TEST_FULL_DISK";
        let an = take();
        if let Some(path) = std::env::var_os(SONG_IS) {
            // (in here a file can be made, but nothing can be written in it)
            let mut desk = Desk::open(Path::new(&path)).unwrap();
            assert!(desk.found());
            assert!(desk.change("lead", &an, &Change::Set(1, &["pitch=C5"])).unwrap());
            assert!(desk.save().is_err(), "the disk isn't full");
            assert!(desk.leave().is_err(), "nobody hears that the edits can't be kept");
            return;
        }
        let file = File::new("full", SONG);
        let mut desk = Desk::open(&file.path()).unwrap();
        assert!(desk.change("lead", &an, &Change::Set(0, &["pitch=G4"])).unwrap());
        desk.leave().unwrap();
        let me = std::env::current_exe().unwrap();
        let test = "tune::desk::tests::a_full_disk_takes_nothing_that_waits_already";
        let inside = std::process::Command::new("sh")
            .args(["-c", "trap '' XFSZ; ulimit -f 0; exec \"$0\" --exact \"$1\" --nocapture"])
            .arg(me)
            .arg(test)
            .env(SONG_IS, file.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&inside.stdout).into_owned() + &String::from_utf8_lossy(&inside.stderr);
        assert!(inside.status.success() && said.contains("1 passed"), "{said}");
        assert_eq!(file.text(), SONG);
        let desk = Desk::open(&file.path()).unwrap();
        assert!(desk.text().contains("pitch=G4"), "what waited since the last time is gone:\n{}", desk.text());
    }

    /// The clock was ahead when the edits were left, and is right again when somebody
    /// changes the song. No time says any more what was first.
    #[test]
    fn a_clock_that_jumps_covers_no_song_up() {
        let file = File::new("clock", SONG);
        let mut desk = Desk::open(&file.path()).unwrap();
        assert!(desk.change("lead", &take(), &Change::Set(0, &["pitch=G4"])).unwrap());
        desk.leave().unwrap();
        for left in std::fs::read_dir(&file.0).unwrap().map(|left| left.unwrap().path()).filter(|left| *left != file.path()) {
            let ahead = std::time::SystemTime::now() + std::time::Duration::from_secs(86_400);
            std::fs::File::options().write(true).open(left).unwrap().set_modified(ahead).unwrap();
        }
        let theirs = SONG.replace("A2:4\n", "A2:4\ntune lead 1 pitch=E4\n");
        std::fs::write(file.path(), &theirs).unwrap();
        let desk = Desk::open(&file.path()).unwrap();
        assert!(desk.older() && !desk.found(), "nobody is asked, and one Save takes their pitch=E4 away");
        assert_eq!(desk.text(), theirs);
    }
}
