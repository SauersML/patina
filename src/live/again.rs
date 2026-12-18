// An edit that was set aside, once more, on top of what stands there now.
//
// Whoever still wants it means a certain note, and whoever was first may have changed
// that very note, or written the whole bar anew. So a note is looked for as a note: its
// pitch, its glide, its length and its velocity are each changed by themselves, and what
// others gave it otherwise stays. Something new goes beside the neighbours it had. If the
// note isn't there any more, or nobody can say which one it is, nothing goes in: better
// not at all than in the wrong bar.

use super::page::{said, Chars, Edit, Page, What};
use super::words::{
    self, around, broken, ends_behind, in_word, is_note, is_rest, letter, put, turns, whole_lines, Change, MARKS,
};
use std::ops::Range;

/// A byte of what an edit brought.
type Byte = (usize, usize);

/// A note that gets another glide, length or velocity.
struct Note {
    first: Byte,
    was: String,
    now: String,
    /// What else goes, and comes, behind it.
    rest: (Vec<Byte>, String),
}

/// What puts `new` where `old` was, in the text as it is. None: there is no place for it any
/// more. `there` is where it stands already.
pub(super) fn place(
    page: &Page,
    text: &str,
    (old, new): (&[Chars], &str),
    there: Option<Range<usize>>,
    edits: &[Edit],
) -> Option<Vec<Change>> {
    let mut all = Vec::new();
    let mut old = bytes(old);
    let (mut at, mut mine) = core(&said(&chars(&old), edits), new);
    if let Some(note) = note(&old, at.clone(), &mine, edits) {
        let (now, sure) = page.place_of(&chars(&[note.first]), true, edits)?;
        let (changes, end) = new_ends(text, now.end, &note.was, &note.now).filter(|_| sure)?;
        // (nothing, if somebody has given it just that)
        let nothing = changes.is_empty().then(|| (end..end, String::new()));
        all.extend(changes.into_iter().chain(nothing));
        let (gone, more) = note.rest;
        if gone.is_empty() {
            if !more.is_empty() {
                all.push(beside(text, end..end, more, false)?);
            }
            return Some(all);
        }
        (at, mine) = core(&said(&chars(&gone), edits), &more);
        old = gone;
        if at.is_empty() && mine.is_empty() {
            return Some(all);
        }
    } else if let Some(there) = there {
        return Some(vec![(there, new.to_string())]);
    }
    let range = if at.is_empty() {
        let point = point(page, text, &old, at.start, edits)?;
        point..point
    } else {
        let goes = chars(&old[at.clone()]);
        let (mut range, mut sure) = page.place_of(&goes, true, edits)?;
        // (one end of a chord goes only with all of it)
        if turns(&said(&goes, edits), &text[range.clone()])[1] != 0 {
            (range, sure) = page.place(&goes, edits)?;
        }
        if sure {
            range
        } else {
            let range = between(page, text, old[at.start], old[at.end - 1], edits)?;
            if !words::notes(&text[range.clone()]) {
                // What I took away is gone already
                all.push((range.start..range.start, String::new()));
                return mine.is_empty().then_some(all);
            }
            range
        }
    };
    // A length is one only behind its mark, and what a glide goes to now is no note any more
    let (was, now) = (before(&old, at.start, edits), &text[..range.start]);
    let [had, has] = [was, now].map(|s| s.ends_with(MARKS));
    if had != has && (had || !range.is_empty()) {
        return None;
    }
    all.push(beside(text, range, mine, was.ends_with(in_word))?);
    Some(all)
}

fn bytes(chars: &[Chars]) -> Vec<Byte> {
    chars.iter().flat_map(|c| (c.from..c.to).map(|at| (c.by, at))).collect()
}

fn chars(bytes: &[Byte]) -> Vec<Chars> {
    let mut all: Vec<Chars> = Vec::new();
    for (by, at) in bytes {
        match all.last_mut() {
            Some(last) if (last.by, last.to) == (*by, *at) => last.to += 1,
            _ => all.push(Chars { by: *by, from: *at, to: at + 1 }),
        }
    }
    all
}

/// What came together with this byte.
fn came_with((by, at): Byte, edits: &[Edit]) -> Option<Range<usize>> {
    let What::Pieces(pieces) = &edits[by].what else { return None };
    pieces.iter().map(|piece| piece.new.clone()).find(|new| new.contains(&at))
}

/// What came before number `at` of these bytes, together with it.
fn before<'a>(old: &[Byte], at: usize, edits: &'a [Edit]) -> &'a str {
    let near = if at > 0 { Some(old[at - 1]) } else { old.first().and_then(|first| next(*first, false, edits)) };
    near.map_or("", |(by, at)| &edits[by].brings[..=at])
}

/// The byte before or behind this one, if it came together with it.
fn next((by, at): Byte, behind: bool, edits: &[Edit]) -> Option<Byte> {
    let near = if behind { at + 1 } else { at.checked_sub(1)? };
    came_with((by, at), edits)?.contains(&near).then_some((by, near))
}

/// The rest of the words that these bytes begin and end in, as it came with them.
fn around_them(old: &[Byte], edits: &[Edit]) -> Option<[Vec<Byte>; 2]> {
    let ((by, first), (other, last)) = (*old.first()?, *old.last()?);
    let (from, to) = (came_with((by, first), edits)?.start, came_with((other, last), edits)?.end);
    let left = from + edits[by].brings[from..first].trim_end_matches(in_word).len();
    let right = to - edits[other].brings[last + 1..to].trim_start_matches(in_word).len();
    Some([(left..first).map(|at| (by, at)).collect(), (last + 1..right).map(|at| (other, at)).collect()])
}

/// The whole words that this makes of those.
pub(super) fn whole(old: &[Chars], new: &str, edits: &[Edit]) -> String {
    let Some(sides) = around_them(&bytes(old), edits) else { return new.to_string() };
    let [mut before, mut behind] = sides.map(|side| said(&chars(&side), edits));
    let was = said(old, edits);
    if !was.starts_with(in_word) && !new.starts_with(in_word) {
        before.clear();
    }
    if !was.ends_with(in_word) && !new.ends_with(in_word) {
        behind.clear();
    }
    before + new + &behind
}

/// What of a claimed stretch becomes something else, in whole words.
fn core(old: &str, new: &str) -> (Range<usize>, String) {
    let (a, b) = (words::words(old), words::words(new));
    let top = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut tail = a[top..].iter().rev().zip(b[top..].iter().rev()).take_while(|(x, y)| x == y).count();
    // (a note that a glide goes to now is something else)
    let glides = |words: &[&str]| words[..words.len() - tail].ends_with(&[">"]);
    if tail > 0 && a[a.len() - tail].starts_with(letter) && glides(&a) != glides(&b) {
        tail -= 1;
    }
    let start: usize = a[..top].iter().map(|s| s.len()).sum();
    let len: usize = a[top..a.len() - tail].iter().map(|s| s.len()).sum();
    (start..start + len, b[top..b.len() - tail].concat())
}

/// The note that gets `new` in this part of `old`, if its pitch stays.
fn note(old: &[Byte], at: Range<usize>, new: &str, edits: &[Edit]) -> Option<Note> {
    // What came with it on both sides says which note that is
    let [before, behind] = around_them(old, edits)?;
    let (start, end) = (before.len() + at.start, before.len() + at.end);
    let all = [&before[..], old, &behind[..]].concat();
    let was = said(&chars(&all), edits);
    let now = [&was[..start], new, &was[end..]].concat();
    let mine = start + new.len();
    let (word, to) = (around(&was, start..start), around(&now, start..start).end);
    let (old_note, new_note) = (&was[word.clone()], &now[word.start..to]);
    if word.start == start || end > word.end && to > mine || old_note == new_note {
        return None;
    }
    if !is_note(old_note) || !is_note(new_note) {
        return None;
    }
    let head = ends_behind(old_note).0;
    if head > start - word.start || old_note[..head] != new_note[..ends_behind(new_note).0] {
        return None;
    }
    let rest = (all[word.end..end.max(word.end)].to_vec(), now[to..to.max(mine)].to_string());
    Some(Note { first: all[word.start], was: old_note.to_string(), now: new_note.to_string(), rest })
}

/// A note was `was`, and is to be `now`. The same for the note in the text that ends there,
/// or goes on there with its length, and where that ends.
fn new_ends(text: &str, end: usize, was: &str, now: &str) -> Option<(Vec<Change>, usize)> {
    let at = around(text, end..end);
    let note = &text[at.clone()];
    if !is_note(note) {
        return None;
    }
    let (head, have) = ends_behind(note);
    let (old, new) = (ends_behind(was).1, ends_behind(now).1);
    let velocity = have[2].clone().map_or(note.len(), |r| r.start);
    let mut changes: Vec<Change> = Vec::new();
    for (k, place) in [head, velocity, note.len()].into_iter().enumerate() {
        let [old, new] = [(was, &old[k]), (now, &new[k])].map(|(s, r)| r.clone().map_or("", |r| &s[r]));
        if old != new {
            changes.push((have[k].clone().unwrap_or(place..place), new.to_string()));
        }
    }
    changes.sort_by_key(|(range, _)| (range.start, range.end));
    let fits = is_note(&put(note, &changes));
    let there = |(range, new): Change| (at.start + range.start..at.start + range.end, new);
    fits.then(|| (changes.into_iter().map(there).collect(), at.end))
}

/// All that came in the place of these bytes: what is between their neighbours now, if both
/// are there and still in one line.
fn between(page: &Page, text: &str, first: Byte, last: Byte, edits: &[Edit]) -> Option<Range<usize>> {
    let (left, right) = (next(first, false, edits)?, next(last, true, edits)?);
    let (from, left_is) = page.edge(left, true, false, edits)?;
    let (mut to, right_is) = page.edge(right, false, false, edits)?;
    let mut from = word_end(text, from);
    if !left_is || !right_is || from > to || text[from..to].contains('\n') {
        return None;
    }
    if !edits[first.0].brings[first.1..].starts_with(char::is_whitespace) {
        from = to - text[from..to].trim_start().len();
    }
    if !edits[last.0].brings[..=last.1].ends_with(char::is_whitespace) {
        to = from + text[from..to].trim_end().len();
    }
    Some(from..to)
}

fn word_end(text: &str, at: usize) -> usize {
    if text[..at].ends_with(in_word) { around(text, at..at).end } else { at }
}

/// Where something new goes that came between these bytes, before number `at`: beside the
/// first of its neighbours that is still there.
fn point(page: &Page, text: &str, old: &[Byte], at: usize, edits: &[Edit]) -> Option<usize> {
    let is_at = |near: Option<Byte>, end: bool| {
        let (at, sure) = page.edge(near?, end, false, edits)?;
        sure.then_some(at)
    };
    let (left, right) = (at.checked_sub(1).map(|i| old[i]), old.get(at).copied());
    let further = |near: Option<Byte>, from: Option<&Byte>, behind: bool| match near {
        Some(_) => None,
        None => next(*from?, behind, edits),
    };
    is_at(left, true)
        .or_else(|| is_at(right, false))
        .or_else(|| is_at(further(left, old.first(), false), true).map(|at| word_end(text, at)))
        .or_else(|| is_at(further(right, old.last(), true), false))
}

/// Where whole lines can come in that had their place here, and how: between two lines. Behind
/// somebody's notes a wish would only be a comment.
pub(super) fn on_lines(text: &str, at: usize, new: &str) -> (usize, String) {
    let fits = |at: &usize| whole_lines(new, (text[..*at].bytes().next_back(), text[*at..].bytes().next()));
    let ends = text[at..].match_indices('\n').flat_map(|(i, _)| [at + i, at + i + 1]);
    match [at].into_iter().chain(ends).chain([text.len()]).find(fits) {
        Some(at) => (at, new.to_string()),
        // (the last line has no end)
        None => (text.len(), format!("\n{}", new.strip_suffix('\n').unwrap_or(new))),
    }
}

/// Words for this place, with a space where they would run into others. None: they would be
/// in the middle of a note, or a glide (`behind` a note, then) would have none and be a jump.
pub(super) fn beside(text: &str, mut at: Range<usize>, mut new: String, behind: bool) -> Option<Change> {
    let in_note = |c: char| in_word(c) && !"[]|".contains(c);
    let (before, rest) = (&text[..at.start], &text[at.end..]);
    if at.is_empty() && before.ends_with(in_note) && rest.starts_with(in_note) && !new.chars().all(in_word) {
        return None;
    }
    if new.is_empty() && text[at.clone()].ends_with('>') && rest.starts_with(['+', '-']) {
        // (what is left would be how far it glides)
        return None;
    }
    // (beside an odd chord as well)
    let breaks = |new: &str, place: usize| broken(&[before, new, rest].concat(), place).is_some();
    let meet = before.ends_with(in_word) && new.starts_with(in_word);
    if behind && new.starts_with('>') {
        if !meet {
            return None;
        }
    } else if meet && new.starts_with('>') && !text[at.clone()].starts_with(MARKS) {
        new.insert(0, ' ');
    } else if meet && (before.ends_with(']') || broken(text, at.start).is_none()) && breaks(&new, at.start) {
        if new.starts_with(MARKS) {
            return None;
        }
        new.insert(0, ' ');
    }
    let theirs = rest.starts_with(MARKS);
    if rest.starts_with('>') && !text[..at.end].ends_with(in_word) {
        // Their jump would be a glide right behind a note
        if new.ends_with(in_word) || new.is_empty() && before.ends_with(in_word) {
            new.push(' ');
        }
    } else if theirs && !at.is_empty() && text[at.clone()].ends_with(in_word) && !new.ends_with(in_word) {
        // The note goes, with all that others gave it
        at.end = around(text, at.end..at.end).end;
    } else if rest.starts_with(in_word)
        && (rest.starts_with('[') || broken(text, at.end).is_none())
        && breaks(&new, at.start + new.len())
    {
        if theirs {
            at.end = around(text, at.end..at.end).end;
        } else if new.ends_with(MARKS) {
            return None;
        } else if !new.is_empty() {
            new.push(' ');
        }
    }
    Some((at, new))
}

/// Whether every word that these changes touch is still as whole as it was, and every line,
/// if they close all brackets they open.
pub(super) fn fits(text: &str, changes: &[Change], closed: bool) -> bool {
    if changes.windows(2).any(|two| two[0].0.end > two[1].0.start) {
        return false;
    }
    // No bracket goes without its other half
    let turned = |k: usize| changes.iter().map(|(at, new)| turns(&text[at.clone()], new)[k]).sum::<isize>();
    if closed && (turned(0) != 0 || turned(1) != 0) {
        return false;
    }
    let now = put(text, changes);
    let mut start = 0;
    let mut done = 0;
    changes.iter().all(|(range, new)| {
        start += range.start - done;
        done = range.end;
        let own = start..start + new.len();
        start = own.end;
        let was_whole = [range.start, range.end].iter().all(|at| broken(text, *at).is_none());
        // (what is broken in the new words alone is their maker's)
        let torn = |at: usize| broken(&now, at).is_some_and(|word| word.start < own.start || own.end < word.end);
        let [was, is] = [lines_with(text, range), lines_with(&now, &own)].map(closes);
        let worse = was.iter().zip(is).any(|(was, is)| *was && !is);
        !(was_whole && (torn(own.start) || torn(own.end)) || closed && worse)
    })
}

/// Whether these changes leave every glide of the text a glide and every jump a jump, and bring no
/// other jumps than `jumps`: a glide whose note went elsewhere would be one.
pub(super) fn keeps_arrows(text: &str, changes: &[Change], jumps: &[&str]) -> bool {
    let now = put(text, changes);
    let is_jump = |s: &str, at: usize| !s[..at].ends_with(in_word);
    let (mut done, mut at) = (0, 0);
    let end = (text.len()..text.len(), String::new());
    changes.iter().chain([&end]).all(|(range, new)| {
        let (from, start) = (done, at);
        let own = start + range.start - from;
        (done, at) = (range.end, own + new.len());
        let same = |(i, _): (usize, &str)| is_jump(text, from + i) == is_jump(&now, start + i);
        let known = |(i, _): (usize, &str)| !is_jump(&now, own + i) || jumps.contains(&jump(&now[own + i..]));
        text[from..range.start].match_indices('>').all(same) && new.match_indices('>').all(known)
    })
}

/// The jump that this begins with.
pub(super) fn jump(s: &str) -> &str {
    &s[..s[1..].find(|c: char| !letter(c)).map_or(s.len(), |i| i + 1)]
}

fn lines_with<'a>(text: &'a str, at: &Range<usize>) -> &'a str {
    let start = text[..at.start].rfind('\n').map_or(0, |i| i + 1);
    &text[start..text[at.end..].find('\n').map_or(text.len(), |i| at.end + i)]
}

/// Whether every bracket closes and no chord is in another one, whether what is in a chord can
/// be there (pitches, with a glide each or one for all of them), and whether no jump is in one:
/// it can be read, but says nothing there.
fn closes(line: &str) -> [bool; 3] {
    let (mut open, mut glides, mut before) = (Vec::new(), false, ' ');
    let [mut pairs, mut pitches, mut no_jump] = [true; 3];
    for (i, c) in line.char_indices() {
        let in_chord = open.contains(&']');
        let rest = !letter(before) && is_rest(&line[i..line.len() - line[i..].trim_start_matches(letter).len()]);
        pitches &= !(in_chord && (":@|".contains(c) || rest));
        no_jump &= !(in_chord && c == '>' && " [(".contains(before));
        match c {
            '(' => open.push(')'),
            '[' => {
                pairs &= !in_chord;
                open.push(']');
                glides = false;
            }
            ')' | ']' => {
                pitches &= !(c == ']' && glides && line[i..around(line, i..i).end].contains('>'));
                pairs &= open.pop() == Some(c);
            }
            '>' => glides |= in_chord,
            _ => {}
        }
        before = c;
    }
    [pairs && open.is_empty(), pitches, no_jump]
}
