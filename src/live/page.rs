// The song after some of its edits, and the rule for the next one.

use super::{words, LONGEST_SONG};
use std::ops::Range;

/// `from..to` of what the edit `by` brought.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Chars {
    pub by: usize,
    pub from: usize,
    pub to: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Old {
    These(Vec<Chars>),
    /// Something new between two characters, or an end of the text.
    Between(Option<Chars>, Option<Chars>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece {
    pub old: Old,
    /// In what the whole edit brings.
    pub new: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    Pieces(Vec<Piece>),
    /// Takes back another edit.
    Back(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Edit {
    pub count: u64,
    pub who: String,
    /// Its maker's first is 1.
    pub n: usize,
    pub what: What,
    pub brings: String,
    /// It takes the whole song away, so its maker only asks: everyone sets it aside.
    pub asks: bool,
}

/// What became of an edit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fate {
    /// It put the pieces of `root` in, or took them out again.
    Stands { root: usize, back: bool },
    /// This piece didn't fit.
    Aside(usize, Why),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Why {
    Changed(usize),
    Split(usize),
    /// It needs something that was set aside itself.
    Rests(usize),
    TooLong,
    /// It only asked.
    Asks,
}

/// Characters that came together, and the edit that took them away.
#[derive(Clone, Copy, Debug)]
struct Run {
    by: usize,
    from: usize,
    to: usize,
    gone: Option<usize>,
}

impl Run {
    fn len(&self) -> usize {
        self.to - self.from
    }

    fn stands(&self) -> bool {
        self.gone.is_none()
    }
}

/// The song after some of the edits. What is gone keeps its place.
#[derive(Clone, Default)]
pub(super) struct Page {
    runs: Vec<Run>,
    pub fate: Vec<Option<Fate>>,
}

impl Page {
    pub fn apply(&mut self, i: usize, edits: &[Edit]) {
        let fate = match &edits[i].what {
            _ if edits[i].asks => Err((0, Why::Asks)),
            What::Pieces(pieces) => self.replace(i, pieces, edits),
            What::Back(of) => self.take_back(i, *of, edits),
        };
        self.fate.resize(edits.len(), None);
        self.fate[i] = Some(fate.unwrap_or_else(|(piece, why)| Fate::Aside(piece, why)));
    }

    fn replace(&mut self, i: usize, pieces: &[Piece], edits: &[Edit]) -> Result<Fate, (usize, Why)> {
        let mut groups = Vec::new();
        // For something new: does it go behind its neighbour, or before it
        let mut beside = Vec::new();
        for (p, piece) in pieces.iter().enumerate() {
            let (chars, side) = match &piece.old {
                Old::These(chars) => (chars.clone(), None),
                Old::Between(left, right) => {
                    let new = &edits[i].brings[piece.new.clone()];
                    // (what belongs to a note stands in its line)
                    let in_line = is_behind(piece, new, edits).is_some();
                    let found = self.between(*left, *right, new, in_line, edits);
                    let (chars, behind) = found.map_err(|why| (p, why))?;
                    (chars, Some(behind))
                }
            };
            groups.push(chars);
            beside.push(side);
        }
        let cut = self.cut(&groups).map_err(|(p, by)| (p, Why::Rests(by)))?;
        let mut size = self.size() + edits[i].brings.len();
        for (p, runs) in cut.iter().enumerate().filter(|(p, _)| beside[*p].is_none()) {
            self.in_one_piece(runs).map_err(|why| (p, why))?;
            size -= runs.iter().map(|k| self.runs[*k].len()).sum::<usize>();
        }
        if size > LONGEST_SONG {
            return Err((0, Why::TooLong));
        }
        let places = cut.iter().zip(&beside).map(|(cut, side)| match side {
            Some(false) => [cut.first().map_or(self.runs.len(), |k| *k); 2],
            Some(true) => [cut.last().map_or(0, |k| k + 1); 2],
            None => [cut.first().map_or(0, |k| *k), cut.last().map_or(0, |k| k + 1)],
        });
        let places: Vec<[usize; 2]> = places.collect();
        let was = self.whole(&places, edits);
        let mut runs = Vec::with_capacity(self.runs.len() + pieces.len());
        let mut ends = Vec::with_capacity(pieces.len());
        let mut done = 0;
        for (((piece, cut), side), [_, point]) in pieces.iter().zip(&cut).zip(beside).zip(places) {
            if side.is_none() {
                cut.iter().for_each(|k| self.runs[*k].gone = Some(i));
            }
            runs.extend_from_slice(&self.runs[done..point]);
            let start = runs.len();
            if !piece.new.is_empty() {
                runs.push(Run { by: i, from: piece.new.start, to: piece.new.end, gone: None });
            }
            ends.push([start, runs.len()]);
            done = point;
        }
        runs.extend_from_slice(&self.runs[done..]);
        let before = std::mem::replace(&mut self.runs, runs);
        if let Some((p, by)) = self.torn(&ends, &was, i, edits) {
            self.runs = before;
            self.runs.iter_mut().filter(|run| run.gone == Some(i)).for_each(|run| run.gone = None);
            return Err((p, Why::Changed(by)));
        }
        Ok(Fate::Stands { root: i, back: false })
    }

    /// The first of these pieces where edit `i` and others have put a word together that no
    /// song can have, and who brought the rest of it. (`was`: which were whole before.)
    fn torn(&self, places: &[[usize; 2]], was: &[bool], i: usize, edits: &[Edit]) -> Option<(usize, usize)> {
        let pieces = places.iter().zip(was).enumerate().filter(|(_, (_, was))| **was);
        pieces.flat_map(|(p, (ends, _))| ends.map(|k| (p, k))).find_map(|(p, k)| {
            // Who else wrote there, rather than the text it all began with
            let other = |makers: &[usize]| {
                let others = makers.iter().copied().filter(|by| *by != i);
                others.clone().find(|by| *by != 0).or(others.min())
            };
            let word = self.broken(k, edits).and_then(|makers| {
                let other = other(&makers)?;
                makers.iter().any(|by| *by != other).then_some(other)
            });
            let arrow = || other(&self.astray(k, edits)?);
            word.or_else(arrow).map(|other| (p, other))
        })
    }

    /// Whether there is no broken word at either end of these places.
    fn whole(&self, places: &[[usize; 2]], edits: &[Edit]) -> Vec<bool> {
        let is_whole = |k: &usize| self.broken(*k, edits).is_none() && self.astray(*k, edits).is_none();
        places.iter().map(|ends| ends.iter().all(is_whole)).collect()
    }

    /// A `>` right behind a note says where it glides, and anywhere else it is a jump. The one
    /// this run begins with has become the other of the two: whose it is, and who did that.
    fn astray(&self, k: usize, edits: &[Edit]) -> Option<[usize; 2]> {
        let part = |run: &Run| &edits[run.by].brings[run.from..run.to];
        let mark = self.runs[k..].iter().find(|r| r.stands()).filter(|r| part(r).starts_with('>'))?;
        let left = self.runs[..k].iter().rev().find(|r| r.stands());
        let note = note_of(mark.by, mark.from, edits);
        if note.is_some() == left.is_some_and(|r| part(r).ends_with(words::in_word)) {
            return None;
        }
        let gone = note.and_then(|(by, at)| self.runs[self.at(by, at)?].gone);
        Some([mark.by, gone.or(left.map(|r| r.by)).unwrap_or(mark.by)])
    }

    /// Who made the word before this run, or in it, letter by letter, if no song can have it.
    fn broken(&self, k: usize, edits: &[Edit]) -> Option<Vec<usize>> {
        // The word, up to the first characters that aren't in it. In a chord it depends on the
        // others in the line too
        let (mut near, mut at) = self.near(k, |c| !words::in_word(c), edits);
        if near.iter().any(|(c, _)| "[]>".contains(*c)) {
            (near, at) = self.near(k, |c| c == '\n', edits);
        }
        let text: String = near.iter().map(|(c, _)| *c).collect();
        let word = words::broken(&text, at)?;
        let of_word = text.char_indices().zip(&near).filter(|((at, _), _)| word.contains(at));
        Some(of_word.map(|(_, (_, by))| *by).collect())
    }

    /// What stands before this run and from it on, each up to where it `stops`, with who made
    /// it, and how many bytes of that are before it.
    fn near(&self, k: usize, stops: impl Fn(char) -> bool, edits: &[Edit]) -> (Vec<(char, usize)>, usize) {
        let part = |run: &Run| &edits[run.by].brings[run.from..run.to];
        let mut near: Vec<(char, usize)> = Vec::new();
        let left = self.runs[..k].iter().rev().filter(|r| r.stands());
        for (c, by) in left.flat_map(|r| part(r).chars().rev().map(move |c| (c, r.by))) {
            near.push((c, by));
            if stops(c) {
                break;
            }
        }
        near.reverse();
        let at = near.iter().map(|(c, _)| c.len_utf8()).sum();
        let right = self.runs[k..].iter().filter(|r| r.stands());
        for (c, by) in right.flat_map(|r| part(r).chars().map(move |c| (c, r.by))) {
            near.push((c, by));
            if stops(c) {
                break;
            }
        }
        (near, at)
    }

    /// Put back what stood there before the edit `of`, which may have been
    /// taking something back itself.
    pub fn take_back(&mut self, i: usize, of: usize, edits: &[Edit]) -> Result<Fate, (usize, Why)> {
        let Some(Some(Fate::Stands { root, back })) = self.fate.get(of).copied() else {
            return Err((0, Why::Rests(of)));
        };
        let cut = self.cut(&edits[root].both(root)).map_err(|(g, by)| (g / 2, Why::Rests(by)))?;
        let mut size = self.size();
        let mut turns = Vec::new();
        for (p, pair) in cut.chunks(2).enumerate() {
            let (out, again) = if back { (&pair[0], &pair[1]) } else { (&pair[1], &pair[0]) };
            self.in_one_piece(out).map_err(|why| (p, why))?;
            if again.iter().any(|k| self.runs[*k].gone != Some(of)) {
                // It only took something away, and that is back already
                let stands = |k: &usize| matches!(self.fate.get(*k), Some(Some(Fate::Stands { .. })));
                let by = (0..edits.len()).find(|k| edits[*k].what == What::Back(of) && stands(k));
                return Err((p, Why::Changed(by.unwrap_or(of))));
            }
            size += again.iter().map(|k| self.runs[*k].len()).sum::<usize>();
            size -= out.iter().map(|k| self.runs[*k].len()).sum::<usize>();
            turns.extend(out.iter().map(|k| (*k, Some(i))).chain(again.iter().map(|k| (*k, None))));
        }
        if size > LONGEST_SONG {
            return Err((0, Why::TooLong));
        }
        let own = |pair: &[Vec<usize>]| {
            let own = || pair.iter().flatten();
            [own().min().copied().unwrap_or(0), own().max().map_or(0, |k| k + 1)]
        };
        let ends: Vec<[usize; 2]> = cut.chunks(2).map(own).collect();
        let was = self.whole(&ends, edits);
        let turn = |(k, gone): (usize, Option<usize>)| (k, std::mem::replace(&mut self.runs[k].gone, gone));
        let before: Vec<_> = turns.into_iter().map(turn).collect();
        if let Some((p, by)) = self.torn(&ends, &was, i, edits) {
            before.into_iter().for_each(|(k, gone)| self.runs[k].gone = gone);
            return Err((p, Why::Changed(by)));
        }
        Ok(Fate::Stands { root, back: !back })
    }

    /// The runs with these characters, cut to fit: each group's own. The
    /// groups are in the order they stand in. `Err` says which group isn't
    /// in the song, and who would have brought it.
    fn cut(&mut self, groups: &[Vec<Chars>]) -> Result<Vec<Vec<usize>>, (usize, usize)> {
        let mut wanted = groups.iter().enumerate().flat_map(|(g, chars)| chars.iter().map(move |c| (g, *c)));
        let mut next = wanted.next();
        let mut found = vec![Vec::new(); groups.len()];
        let mut runs = Vec::with_capacity(self.runs.len() + 2 * groups.len());
        for mut run in std::mem::take(&mut self.runs) {
            while let Some((g, c)) = next.filter(|(_, c)| c.by == run.by && run.from <= c.from && c.from < run.to) {
                if run.from < c.from {
                    runs.push(Run { to: c.from, ..run });
                }
                let to = c.to.min(run.to);
                found[g].push(runs.len());
                runs.push(Run { from: c.from, to, ..run });
                run.from = to;
                next = if to < c.to { Some((g, Chars { from: to, ..c })) } else { wanted.next() };
            }
            if run.from < run.to {
                runs.push(run);
            }
        }
        self.runs = runs;
        next.map_or(Ok(found), |(g, c)| Err((g, c.by)))
    }

    /// The rule: all of it still stands, with nothing new in between.
    fn in_one_piece(&self, runs: &[usize]) -> Result<(), Why> {
        let (Some(first), Some(last)) = (runs.first(), runs.last()) else { return Ok(()) };
        let mut own = runs.iter().peekable();
        for k in *first..=*last {
            let run = &self.runs[k];
            match (own.next_if_eq(&&k).is_some(), run.gone) {
                (true, Some(by)) => return Err(Why::Changed(by)),
                (false, None) => return Err(Why::Split(run.by)),
                _ => {}
            }
        }
        Ok(())
    }

    /// Where something new goes: behind its left neighbour, or before the
    /// right one if only that still stands. It may not break a line, unless it is for the
    /// middle of one.
    fn between(
        &mut self,
        left: Option<Chars>,
        right: Option<Chars>,
        new: &str,
        in_line: bool,
        edits: &[Edit],
    ) -> Result<(Vec<Chars>, bool), Why> {
        // What is gone says more than what is in the way
        let first = |why: Option<Why>, new: Why| why.filter(|w| !matches!(w, Why::Split(_))).or(Some(new));
        let mut why = None;
        for (side, behind) in [(left, true), (right, false)] {
            let chars: Vec<Chars> = side.into_iter().collect();
            let k = match self.cut(&[chars.clone()]) {
                Ok(cut) => cut[0].first().copied(),
                Err((_, by)) => {
                    why = first(why, Why::Rests(by));
                    continue;
                }
            };
            if let Some(by) = k.and_then(|k| self.runs[k].gone) {
                why = first(why, Why::Changed(by));
                continue;
            }
            let point = if behind { k.map_or(0, |k| k + 1) } else { k.unwrap_or(self.runs.len()) };
            let byte = |run: &Run, at: usize| edits[run.by].brings.as_bytes()[at];
            let before = self.runs[..point].iter().rev().find(|r| r.stands()).map(|r| byte(r, r.to - 1));
            let after = self.runs[point..].iter().find(|r| r.stands());
            if in_line || words::whole_lines(new, (before, after.map(|r| byte(r, r.from)))) {
                return Ok((chars, behind));
            }
            let by = self.runs[..point].iter().rev().find(|r| r.stands()).or(after).map_or(0, |r| r.by);
            why = first(why, Why::Split(by));
        }
        Err(why.unwrap_or(Why::Split(0)))
    }

    pub fn size(&self) -> usize {
        self.runs.iter().filter(|r| r.stands()).map(Run::len).sum()
    }

    pub fn text(&self, edits: &[Edit]) -> String {
        self.runs.iter().filter(|r| r.stands()).map(|r| &edits[r.by].brings[r.from..r.to]).collect()
    }

    /// The pieces of an edit that changes this page's text so, and what it brings.
    pub fn edit(&self, text: &str, changes: Vec<words::Change>) -> (Vec<Piece>, String) {
        let mut brings = String::new();
        let mut pieces = Vec::new();
        for (range, new) in changes {
            let old = self.old(text, range);
            let from = brings.len();
            brings.push_str(&new);
            pieces.push(Piece { old, new: from..brings.len() });
        }
        (pieces, brings)
    }

    /// What a change of this part of the text replaces, or what it comes between.
    pub fn old(&self, text: &str, range: Range<usize>) -> Old {
        let part = |range: Range<usize>| self.standing(range).into_iter().map(|(_, chars)| chars);
        if !range.is_empty() {
            return Old::These(part(range).collect());
        }
        let at = range.start;
        let left = text[..at].chars().next_back().map_or(0, char::len_utf8);
        let right = text[at..].chars().next().map_or(0, char::len_utf8);
        Old::Between(part(at - left..at).next(), part(at..at + right).next())
    }

    /// What stands in this part of the text, and who brought it.
    pub fn standing(&self, range: Range<usize>) -> Vec<(usize, Chars)> {
        let mut at = 0;
        let mut all: Vec<(usize, Chars)> = Vec::new();
        for run in self.runs.iter().filter(|r| r.stands()) {
            let (from, to) = (range.start.max(at), range.end.min(at + run.len()));
            if from < to {
                let c = Chars { by: run.by, from: run.from + from - at, to: run.from + to - at };
                match all.last_mut() {
                    // (cut there once, for something beside it)
                    Some((_, last)) if last.by == c.by && last.to == c.from => last.to = c.to,
                    _ => all.push((from, c)),
                }
            }
            at += run.len();
        }
        all
    }

    /// Where these characters are in the text, or what came in their place, and whether that
    /// is sure. None: they were never in it.
    pub fn place(&self, chars: &[Chars], edits: &[Edit]) -> Option<(Range<usize>, bool)> {
        self.place_of(chars, false, edits)
    }

    /// The same, and of a note that is in a chord with others now only its `own` place.
    pub fn place_of(&self, chars: &[Chars], own: bool, edits: &[Edit]) -> Option<(Range<usize>, bool)> {
        let mut chars = chars.to_vec();
        loop {
            let (start, first) = chars.iter().find_map(|c| self.edge((c.by, c.from), false, own, edits))?;
            let (end, last) = chars.iter().rev().find_map(|c| self.edge((c.by, c.to - 1), true, own, edits))?;
            let found = Some((start..end.max(start), first && last));
            if first && last {
                return found;
            }
            // What was replaced as a whole became all of what came, but no note a bar line
            let notes = |chars: &[Chars]| words::notes(&said(chars, edits));
            match chars.first().and_then(|c| self.replaced(c.by, c.from, edits)) {
                Some((was, now)) if was == chars && !now.is_empty() && (notes(&now) || !notes(&was)) => chars = now,
                _ => return found,
            }
        }
    }

    /// Where this byte of an edit is, or the `end` of it, or of the word that came in its place.
    pub fn edge(
        &self,
        (mut by, mut byte): (usize, usize),
        mut end: bool,
        own: bool,
        edits: &[Edit],
    ) -> Option<(usize, bool)> {
        let mut sure = true;
        loop {
            let k = self.at(by, byte)?;
            let before: usize = self.runs[..k].iter().filter(|r| r.stands()).map(Run::len).sum();
            let Some((was, now)) = self.replaced(by, byte, edits) else {
                return Some((before + byte - self.runs[k].from + usize::from(end), sure));
            };
            let (old, new) = (said(&was, edits), said(&now, edits));
            if new.is_empty() {
                return Some((before, false));
            }
            let (word, is) = words::became(&old, &new, offset(&was, by, byte)?, own);
            sure &= is;
            // Where nothing came it's before what is next, or behind the last
            let mut to = if end { word.end.saturating_sub(1) } else { word.start };
            if word.is_empty() {
                end = word.start == new.len();
                to = word.start - usize::from(end);
            }
            for c in now {
                if to < c.to - c.from {
                    (by, byte) = (c.by, c.from + to);
                    break;
                }
                to -= c.to - c.from;
            }
        }
    }

    /// The run with this byte of an edit.
    fn at(&self, by: usize, byte: usize) -> Option<usize> {
        self.runs.iter().position(|r| r.by == by && r.from <= byte && byte < r.to)
    }

    /// If this byte is gone, all that went with it, and what came in its place.
    fn replaced(&self, by: usize, byte: usize, edits: &[Edit]) -> Option<(Vec<Chars>, Vec<Chars>)> {
        let gone = self.runs[self.at(by, byte)?].gone?;
        let Some(Some(Fate::Stands { root, .. })) = self.fate.get(gone).copied() else { return None };
        let both = edits[root].both(root);
        let has = |chars: &[Chars]| offset(chars, by, byte).is_some();
        let pair = both.chunks(2).find(|pair| has(&pair[0]) || has(&pair[1]))?;
        let (was, now) = if has(&pair[0]) { (&pair[0], &pair[1]) } else { (&pair[1], &pair[0]) };
        Some((was.clone(), now.clone()))
    }
}

/// The note that this piece belongs to, if it is a length, a velocity or a glide behind one.
pub(super) fn is_behind(piece: &Piece, new: &str, edits: &[Edit]) -> Option<Chars> {
    let Old::Between(Some(note), _) = piece.old else { return None };
    (new.starts_with(words::MARKS) && said(&[note], edits).ends_with(words::in_word)).then_some(note)
}

/// The last character of the note that this mark came behind. (A jump came behind none.)
fn note_of(by: usize, at: usize, edits: &[Edit]) -> Option<(usize, usize)> {
    let What::Pieces(pieces) = &edits[by].what else { return None };
    let piece = pieces.iter().find(|piece| piece.new.contains(&at))?;
    let brings = &edits[by].brings;
    if piece.new.start < at {
        let before = brings[piece.new.start..at].chars().next_back().filter(|c| words::in_word(*c))?;
        return Some((by, at - before.len_utf8()));
    }
    match &piece.old {
        // (a mark in a mark's place came behind the same as that one)
        Old::These(chars) if said(chars, edits).starts_with(words::MARKS) => note_of(chars[0].by, chars[0].from, edits),
        Old::These(_) => None,
        Old::Between(..) => is_behind(piece, &brings[piece.new.clone()], edits).map(|note| (note.by, note.from)),
    }
}

/// What these characters say.
pub(super) fn said(chars: &[Chars], edits: &[Edit]) -> String {
    chars.iter().map(|c| &edits[c.by].brings[c.from..c.to]).collect()
}

/// How far into these characters that byte is.
fn offset(chars: &[Chars], by: usize, byte: usize) -> Option<usize> {
    let mut before = 0;
    for c in chars {
        if c.by == by && c.from <= byte && byte < c.to {
            return Some(before + byte - c.from);
        }
        before += c.to - c.from;
    }
    None
}

impl Piece {
    /// What it replaces, or what it stands beside.
    pub fn chars(&self) -> Vec<Chars> {
        match &self.old {
            Old::These(chars) => chars.clone(),
            Old::Between(left, right) => left.or(*right).into_iter().collect(),
        }
    }
}

impl Edit {
    pub fn name(&self) -> String {
        format!("{}/{}", self.who, self.n)
    }

    /// Those it was made on: whoever made it had read them.
    pub fn rests_on(&self) -> Vec<usize> {
        let of = |piece: &Piece| -> Vec<usize> {
            match &piece.old {
                Old::These(chars) => chars.iter().map(|c| c.by).collect(),
                Old::Between(left, right) => left.iter().chain(right).map(|c| c.by).collect(),
            }
        };
        match &self.what {
            What::Pieces(pieces) => pieces.iter().flat_map(of).collect(),
            What::Back(of) => vec![*of],
        }
    }

    /// The pieces of edit `i`: what stood there, what it brought, and so on.
    pub fn both(&self, i: usize) -> Vec<Vec<Chars>> {
        let What::Pieces(pieces) = &self.what else { return Vec::new() };
        let pair = |piece: &Piece| {
            let old = if matches!(piece.old, Old::These(_)) { piece.chars() } else { Vec::new() };
            let new = Chars { by: i, from: piece.new.start, to: piece.new.end };
            [old, if piece.new.is_empty() { Vec::new() } else { vec![new] }]
        };
        pieces.iter().flat_map(pair).collect()
    }
}
