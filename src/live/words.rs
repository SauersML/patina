// What an edit replaces, word by word.
//
// If one hand makes 1 into 12 and another makes the same 1 into 2, letter by
// letter both would fit, and the note would be 22 long. So an edit always
// takes whole numbers and names, and where something only comes or goes, it
// takes the space beside it too. Whole lines may come and go by themselves:
// two new tracks at the end of a song are no quarrel. Nor are two steps of
// one drum row.
//
// One hand may give a note its pitch and another its length. But if both give
// it a length, or one puts a note where the other took the space away, then
// both changes fit and nobody can read what comes out. So a word that several
// edits have put together has to be a whole one (`broken` says if it isn't), or
// the later edit is set aside. What somebody mistypes alone is no such case:
// all of a broken word is their own change.

use crate::hand::Splice;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Range;

/// A stretch of the text, and what stands there instead.
pub(super) type Change = (Range<usize>, String);

/// Two texts with more changes than this between them are not compared any
/// closer: the whole stretch counts as new.
const MOST: usize = 400;

/// Part of a number or a name. `C4:1@0.5` is three of them.
pub(super) fn letter(c: char) -> bool {
    !c.is_whitespace() && !"()[]{}<>|:=,@".contains(c)
}

/// Part of a note with all that belongs to it, as in `C4>G3:1@0.5` or `E4]:2`, or of another word.
pub(super) fn in_word(c: char) -> bool {
    !c.is_whitespace() && !"(){},".contains(c)
}

/// What comes before a note's length, its velocity and where it glides to.
pub(super) const MARKS: [char; 3] = [':', '@', '>'];

/// Whether this is a rest, whatever is behind it.
pub(super) fn is_rest(note: &str) -> bool {
    matches!(note.split(MARKS).next(), Some("R" | "r" | "."))
}

/// This part of the text with the rest of the words it begins and ends in.
pub(super) fn around(text: &str, at: Range<usize>) -> Range<usize> {
    let behind = &text[at.end..];
    text[..at.start].trim_end_matches(in_word).len()..text.len() - behind.trim_start_matches(in_word).len()
}

/// The word at this place, if it is none that a song can have. It comes with what it
/// leans on: the bracket before it, the space where a length or a glide has no note, what is
/// behind a mark that says nothing, and the rest of its chord.
pub(super) fn broken(text: &str, at: usize) -> Option<Range<usize>> {
    let place = around(text, at..at);
    let word = &text[place.clone()];
    if word.is_empty() {
        return odd_chord(text, place);
    }
    let before = text[..place.start].chars().next_back();
    let leans = before.filter(|c| ")}".contains(*c) || word.starts_with(MARKS));
    let behind = text[place.end..].chars().next().filter(|_| word.ends_with(MARKS));
    let len = |c: Option<char>| c.map_or(0, char::len_utf8);
    let meet = text[..at].ends_with(letter) && text[at..].starts_with(letter) && !steps(text, &(at..at), "");
    if meet || !whole(before, word) {
        return Some(place.start - len(leans)..place.end + len(behind));
    }
    odd_chord(text, place)
}

/// The chord that this place belongs to, if it can't be one: something in it glides and all of it
/// does too, there are only jumps in it, or nothing that could have a length or a glide.
fn odd_chord(text: &str, word: Range<usize>) -> Option<Range<usize>> {
    let top = text[..word.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[word.end..].find('\n').map_or(text.len(), |i| word.end + i);
    let mut opens = text[top..end].match_indices('[').map(|(i, _)| top + i).take_while(|open| *open < word.end);
    opens.find_map(|open| {
        let close = open + 1 + text[open + 1..end].find(['[', ']'])?;
        let to = around(text, close..close).end;
        let (inner, end) = (&text[open + 1..close], text[close..to].strip_prefix(']')?);
        let odd = inner.contains('>') && (end.contains('>') || !notes(inner))
            || inner.trim().is_empty() && end.starts_with(MARKS);
        (word.start < to && odd).then_some(open..to)
    })
}

/// What stands there now instead of `old`, without the space around it if that had none.
pub(super) fn inside(text: &str, at: Range<usize>, old: &str) -> Range<usize> {
    let now = &text[at.clone()];
    if now.trim().is_empty() {
        return at;
    }
    let left = if old.starts_with(char::is_whitespace) { 0 } else { now.len() - now.trim_start().len() };
    let right = if old.ends_with(char::is_whitespace) { 0 } else { now.len() - now.trim_end().len() };
    at.start + left..at.end - right
}

/// Can this be a word of a song, behind this bracket or space? A note has one length, one
/// velocity and one glide, a rest has no glide, a jump none of them, and in a chord there
/// are only pitches and jumps. A bar line stands alone. (What follows a `=` is no note.)
fn whole(before: Option<char>, word: &str) -> bool {
    let mut word = word.split('=').next().unwrap_or("");
    if before == Some(')') {
        let times = word.strip_prefix('x').map(|n| n.trim_start_matches(|c: char| c.is_ascii_digit()));
        word = times.filter(|rest| rest.len() + 1 < word.len()).unwrap_or(word);
        if word.starts_with(MARKS) {
            return false;
        }
    }
    if word.is_empty() || word == "|" {
        return true;
    }
    if word.contains('|') {
        return false;
    }
    if word.contains(['[', ']']) {
        let (note, end) = word.split_once(']').unwrap_or((word, ""));
        let note = note.strip_prefix('[').unwrap_or(note);
        return !(note.contains(['[', ':', '@']) || note.starts_with(">+") || note.starts_with(">-") || is_rest(note))
            && once(note)
            && (end.is_empty() || end.starts_with(MARKS) && !end.contains(['[', ']']) && once(end));
    }
    let jump = word.starts_with('>') && (word.contains([':', '@']) || word[1..].starts_with(['+', '-']));
    let note = !word.starts_with([':', '@']) && !jump && !(is_rest(word) && word.contains('>'));
    once(word) && (note || before == Some('}'))
}

/// Whether there is at most one of each mark, in their order, and something behind each.
fn once(word: &str) -> bool {
    let nothing = word.ends_with(MARKS) || word.as_bytes().windows(2).any(|two| two.iter().all(|b| b":@>".contains(b)));
    let late = word.find('@').zip(word.find(':')).is_some_and(|(at, colon)| at < colon);
    let to_rest = word.split_once('>').is_some_and(|(_, to)| is_rest(to));
    MARKS.iter().all(|c| word.matches(*c).count() < 2) && !late && !to_rest && !nothing
}

/// How many round and square brackets more this opens than what stood there.
pub(super) fn turns(old: &str, new: &str) -> [isize; 2] {
    let open = |s: &str, a: char, b: char| s.matches(a).count() as isize - s.matches(b).count() as isize;
    [open(new, '(', ')') - open(old, '(', ')'), open(new, '[', ']') - open(old, '[', ']')]
}

/// Of some pieces a few are there already. A bracket is only if those that belong to it are
/// too: one end of a group is no use.
pub(super) fn whole_groups(there: &mut [bool], turns: &[[isize; 2]]) {
    let open = |k: usize| there.iter().zip(turns).filter(|(is, _)| **is).map(|(_, turn)| turn[k]).sum::<isize>();
    if open(0) != 0 || open(1) != 0 {
        there.iter_mut().zip(turns).filter(|(_, turn)| **turn != [0, 0]).for_each(|(is, _)| *is = false);
    }
}

/// What the splices change, or None if the text says something else there.
pub(super) fn changes(text: &str, splices: &[Splice]) -> Option<Vec<Change>> {
    let mut all: Vec<Change> = Vec::new();
    let mut done = 0;
    for s in splices {
        let end = s.at.checked_add(s.old.len())?;
        if s.at < done || text.get(s.at..end)? != s.old {
            return None;
        }
        done = end;
        all.extend(differences(&s.old, &s.new).into_iter().map(|(r, new)| (s.at + r.start..s.at + r.end, new)));
    }
    let then = put(text, &all);
    let mut i = 0;
    while i < all.len() {
        let (left, right) = growth(text, &all[i].0, &all[i].1);
        let last = i.checked_sub(1).map_or(0, |i| all[i].0.end);
        let next = all.get(i + 1).map_or(text.len(), |(range, _)| range.start);
        let (mut from, mut to) = (all[i].0.start - left, all[i].0.end + right);
        if from >= last && to <= next && broken(text, from).or(broken(text, to)).is_none() {
            // A word I have broken is all mine, or belongs to one change with the next
            let start = all[..i].iter().fold(from, |at, (range, new)| at + new.len() - range.len());
            let (over, under) = overhang(&then, start..start + left + all[i].1.len() + right);
            let under = under.max(glide(text, from..to, &all[i]));
            from -= over.min(from - last);
            to += under.min(next - to);
        }
        let (left, right) = (all[i].0.start - from, to - all[i].0.end);
        // Two that meet are one, but not a line that goes and a word of the next line
        let meet = |at: usize, other: &Change| !text[..at].ends_with('\n') || other.0.is_empty() || from == to;
        if i > 0 && (from < last || from == last && meet(last, &all[i - 1])) {
            i -= 1;
            join(text, &mut all, i);
        } else if i + 1 < all.len()
            && (to > next || to == next && meet(next, &all[i + 1]) || half_a_chord(text, &all[i], next))
        {
            join(text, &mut all, i);
        } else if left + right > 0 {
            let (range, new) = &all[i];
            all[i] = (from..to, [&text[from..range.start], new.as_str(), &text[range.end..to]].concat());
        } else {
            i += 1;
        }
    }
    all.retain(|(range, new)| text[range.clone()] != **new);
    Some(all)
}

/// The text with these changes.
pub(super) fn put(text: &str, all: &[Change]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (range, new) in all {
        out.push_str(&text[done..range.start]);
        out.push_str(new);
        done = range.end;
    }
    out + &text[done..]
}

/// How far the broken words that a change has a part in reach beyond it.
fn overhang(text: &str, own: Range<usize>) -> (usize, usize) {
    let (mut over, mut under) = (0, 0);
    for word in [own.start, own.end].into_iter().filter_map(|at| broken(text, at)) {
        if word.start < own.end && own.start < word.end {
            over = over.max(own.start.saturating_sub(word.start));
            under = under.max(word.end.saturating_sub(own.end));
        }
    }
    (over, under)
}

/// So much behind a change says something else now, and belongs to it: a note has become what
/// another one glides to, or the other way round, a glide has lost its note and is a jump, or
/// a jump has got one.
/// (`at` is the change as far as it has grown.)
fn glide(text: &str, at: Range<usize>, (range, new): &Change) -> usize {
    let (old, rest) = (&text[at.clone()], &text[at.end..]);
    let new = [&text[at.start..range.start], new.as_str(), &text[range.end..at.end]].concat();
    let goes_to = rest.len() - rest.trim_start_matches(letter).len();
    if goes_to > 0 && old.ends_with('>') != new.ends_with('>') {
        return goes_to;
    }
    let behind = |s: &str| if s.is_empty() { text[..at.start].ends_with(in_word) } else { s.ends_with(in_word) };
    if rest.starts_with('>') && behind(old) != behind(&new) {
        return rest.len() - rest.trim_start_matches(in_word).len();
    }
    0
}

/// Whether this makes or undoes one end of a chord, and the other end is on the same
/// line. Whoever does that claims all the chord: a rest or a jump can't be in one.
fn half_a_chord(text: &str, (range, new): &Change, next: usize) -> bool {
    open_chords(new) != open_chords(&text[range.clone()]) && !text[range.end..next].contains('\n')
}

fn open_chords(s: &str) -> isize {
    s.matches('[').count() as isize - s.matches(']').count() as isize
}

/// Make one change of `i` and the next, with what stands between them.
fn join(text: &str, all: &mut Vec<Change>, i: usize) {
    let (next, new) = all.remove(i + 1);
    let (range, first) = &mut all[i];
    first.push_str(&text[range.end..next.start]);
    first.push_str(&new);
    range.end = next.end;
}

/// How many bytes before and behind belong to a change as well.
fn growth(text: &str, range: &Range<usize>, new: &str) -> (usize, usize) {
    let (before, old, after) = (&text[..range.start], &text[range.clone()], &text[range.end..]);
    if steps(text, range, new) {
        return (0, 0);
    }
    let is_letter = |c: Option<char>| c.is_some_and(letter);
    let first = |s: &str| s.chars().next().or(after.chars().next());
    let last = |s: &str| s.chars().next_back().or(before.chars().next_back());
    // A word is cut where two letters meet, in the old text or in the new
    let mut left = 0;
    if is_letter(last("")) && (is_letter(first(old)) || is_letter(first(new))) {
        left = before.len() - before.trim_end_matches(letter).len();
    }
    let mut right = 0;
    if is_letter(first("")) && (is_letter(last(old)) || is_letter(last(new))) {
        right = after.len() - after.trim_start_matches(letter).len();
    }
    if left == 0 && new.starts_with(MARKS) && before.ends_with(in_word) {
        // A length, or where it glides: that goes behind its note, or is one change with it
        if old.is_empty() && right == 0 {
            return (0, 0);
        }
        if !old.starts_with(MARKS) {
            return (before.len() - before.trim_end_matches(in_word).len(), right);
        }
    }
    let comes_or_goes = old.is_empty() || new.is_empty();
    let sides = (before.bytes().next_back(), after.bytes().next());
    if left + right > 0 || !comes_or_goes || whole_lines(if old.is_empty() { new } else { old }, sides) {
        return (left, right);
    }
    let blank = |c: char| c == ' ' || c == '\t';
    match (last(""), first("")) {
        // (the space that keeps it from others says more than what others are)
        (Some(l), f) if blank(l) && !f.is_some_and(blank) => (1, 0),
        (_, Some(c)) if !letter(c) => (0, c.len_utf8()),
        (Some(c), _) if !letter(c) => (c.len_utf8(), 0),
        (_, Some(c)) => (0, c.len_utf8()),
        (Some(c), None) => (c.len_utf8(), 0),
        (None, None) => (0, 0),
    }
}

/// Whether `s` can come or go between these two bytes (None is an end of the
/// text) and leaves whole lines behind.
pub(super) fn whole_lines(s: &str, (before, after): (Option<u8>, Option<u8>)) -> bool {
    let line_break = |b: Option<u8>| b.map_or(true, |b| b == b'\n');
    line_break(before) && s.ends_with('\n') || line_break(after) && s.starts_with('\n') || before.or(after).is_none()
}

/// Whether this changes only steps of a drum row, `BD=x..x5.o.`, and not how
/// many it has: there every character stands for itself.
fn steps(text: &str, range: &Range<usize>, new: &str) -> bool {
    let before = text[..range.start].trim_end_matches(letter);
    let after = text[range.end..].trim_start_matches(letter);
    let row = &text[before.len()..text.len() - after.len()];
    let step = |c: char| "xXoO.'123456789".contains(c);
    range.len() == new.len()
        && before.ends_with('=')
        && (row.contains(['x', 'X', 'o', 'O']) || row.contains(".."))
        && row.chars().chain(new.chars()).all(step)
}

/// From one text to another: line by line, and inside a line word by word.
pub(super) fn differences(old: &str, new: &str) -> Vec<Change> {
    let (a, b) = (lines(old), lines(new));
    let mut all = Vec::new();
    let (mut at, mut line) = (0, 0);
    for (x, y) in compare(&a, &b) {
        at += length(&a[line..x.start]);
        line = x.end;
        let (mut i, mut j) = (x.start, y.start);
        let same = paired(&a[x.clone()], &b[y.clone()]).into_iter().map(|(p, q)| (x.start + p, y.start + q, true));
        for (p, q, both) in same.chain([(x.end, y.end, false)]) {
            if i < p || j < q {
                let gone = a[i..p].concat();
                all.push(trimmed(at, &gone, &b[j..q].concat()));
                at += gone.len();
            }
            if both {
                in_a_line(at, a[p], b[q], &mut all);
                at += a[p].len();
            }
            (i, j) = (p + 1, q + 1);
        }
    }
    all
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// Which lines of a text became which others: the how-manieth it was and what it said, where the
/// new one begins, and what that says.
pub(super) fn turned<'a>(old: &'a str, new: &'a str) -> Vec<(usize, &'a str, usize, &'a str)> {
    let (a, b) = (lines(old), lines(new));
    let mut all = Vec::new();
    for (x, y) in compare(&a, &b) {
        for (p, q) in paired(&a[x.clone()], &b[y.clone()]) {
            let (p, q) = (x.start + p, y.start + q);
            all.push((p, a[p].trim_end_matches(['\n', '\r']), length(&b[..q]), b[q].trim_end_matches(['\n', '\r'])));
        }
    }
    all
}

/// Which of these lines became which, in their order, so that they have the most words in
/// common. A line that has less than a third in common with another isn't that one, unless
/// there are as many as before.
fn paired(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    if a.len() == b.len() {
        return (0..a.len()).map(|i| (i, i)).collect();
    }
    if a.len() * b.len() > MOST * MOST {
        return Vec::new();
    }
    let (p, q): (Vec<_>, Vec<_>) = (a.iter().map(|s| in_order(s)).collect(), b.iter().map(|s| in_order(s)).collect());
    let alike = |i: usize, j: usize| {
        let (common, both) = (in_common(&p[i], &q[j]), p[i].len() + q[j].len());
        if common > 0 && 6 * common >= both { 2000 * common / both } else { 0 }
    };
    // The most from these two lines on
    let mut most = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let here = alike(i, j);
            let both = if here > 0 { here + most[i + 1][j + 1] } else { 0 };
            most[i][j] = both.max(most[i + 1][j]).max(most[i][j + 1]);
        }
    }
    let (mut i, mut j, mut all) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        let here = alike(i, j);
        if here > 0 && most[i][j] == here + most[i + 1][j + 1] {
            all.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if most[i][j] == most[i + 1][j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    all
}

/// Does `file` go on from `there`, which has lines that `before` hasn't? Each of those is
/// still in it or has become another, and that one is new: no line of `before` has become
/// it. And all that `file` has of `before` is in `there` too.
pub(super) fn went_on(before: &str, there: &str, file: &str) -> bool {
    let mut many: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    for (i, text) in [before, there, file].into_iter().enumerate() {
        lines(text).into_iter().for_each(|line| many.entry(line).or_default()[i] += 1);
    }
    if many.values().any(|[a, b, c]| a.min(c) > b) {
        return false;
    }
    let (mut came, mut new) = (Vec::new(), Vec::new());
    for (line, [a, b, c]) in many {
        came.extend(std::iter::repeat(line).take(b.saturating_sub(a.max(c))));
        new.extend(std::iter::repeat(line).take(c.saturating_sub(a.max(b))));
    }
    let (a, c) = (lines(before), lines(file));
    for (x, y) in compare(&a, &c) {
        for (p, q) in paired(&a[x.clone()], &c[y.clone()]) {
            let (old, line) = (a[x.start + p], c[y.start + q]);
            if let Some(i) = new.iter().position(|new| *new == line).filter(|_| is_still(old, line)) {
                new.remove(i);
            }
        }
    }
    let mut became = |old: &&str| new.iter().position(|line| is_still(old, line)).map(|i| new.remove(i)).is_some();
    !came.is_empty() && came.iter().all(&mut became)
}

/// Does `file` still have all that `there` brought where `before` had something else or nothing,
/// in the same place? Whoever wrote it had read that. (What was only taken out doesn't show.)
pub(super) fn has_what_came(before: &str, there: &str, file: &str) -> bool {
    let came = differences(there, before);
    let kept = Kept::new(there, file);
    let stands = |at: &Range<usize>| {
        // (with the rest of a word, but not with the first one of the next line)
        let (said, whole) = (&there[at.clone()], around(there, at.clone()));
        let from = if said.starts_with(in_word) { whole.start } else { at.start };
        let to = if said.ends_with(in_word) { whole.end } else { at.end };
        kept.to(from..to).is_some()
    };
    came.iter().any(|(at, _)| there[at.clone()].contains(letter)) && came.iter().all(|(at, _)| stands(at))
}

/// Whether a line is still that one, with something put behind it or less than half of its
/// words changed: of two new lines in one place neither is the other.
fn is_still(old: &str, new: &str) -> bool {
    let [old, new] = [old, new].map(|line| line.trim_end_matches(['\n', '\r']));
    if old.is_empty() {
        return false;
    }
    let many = |s: &str| words(s).iter().filter(|word| says(word)).count();
    // (a row is one word, whichever of its steps are others)
    let others = by_words(0, old, new).into_iter().filter(|(range, new)| !steps(old, range, new));
    let others: usize = others.map(|(range, new)| many(&old[range]).max(many(&new))).sum();
    new.strip_prefix(old).is_some_and(|more| !more.starts_with(letter)) || 2 * others < many(old).max(many(new))
}

/// The words of a line, sorted.
fn in_order(line: &str) -> Vec<&str> {
    let mut all: Vec<&str> = words(line).into_iter().filter(|word| says(word)).collect();
    all.sort_unstable();
    all
}

fn in_common(a: &[&str], b: &[&str]) -> usize {
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => (i, j, n) = (i + 1, j + 1, n + 1),
        }
    }
    n
}

/// `old` was replaced by `new`: what the word at this byte is there, and whether that is
/// sure. If the word or its whole line went, or it is a step of a row that isn't as long
/// any more, this is only near it. A note may be in a chord now, and then this is all of the
/// chord, or its `own` place in it, if others are in there that weren't new.
pub(super) fn became(old: &str, new: &str, at: usize, own: bool) -> (Range<usize>, bool) {
    let (a, b) = (lines(old), lines(new));
    let i = old.bytes().take(at).filter(|b| *b == b'\n').count();
    let hunks = compare(&a, &b);
    let j = match hunks.iter().find(|(x, _)| i < x.end) {
        None => b.len() - (a.len() - i),
        Some((x, y)) if i < x.start => y.start - (x.start - i),
        Some((x, y)) => {
            let pairs = paired(&a[x.clone()], &b[y.clone()]);
            let Some((p, q)) = pairs.iter().find(|(p, _)| x.start + p >= i) else {
                let end = length(&b[..y.end]);
                return (end..end, false);
            };
            if x.start + p > i {
                let next = length(&b[..y.start + q]);
                return (next..next, false);
            }
            y.start + q
        }
    };
    let (at, start) = (at - length(&a[..i]), length(&b[..j]));
    let (word, sure) = word_became(a[i], b[j], at, own);
    (start + word.start..start + word.end, sure)
}

/// The same inside a line.
fn word_became(old: &str, new: &str, at: usize, own: bool) -> (Range<usize>, bool) {
    let (a, b) = (words(old), words(new));
    let (mut i, mut start) = (0, 0);
    while start + a[i].len() <= at {
        start += a[i].len();
        i += 1;
    }
    let hunks = compare(&a, &b);
    let j = match hunks.iter().find(|(x, _)| i < x.end) {
        None => b.len() - (a.len() - i),
        Some((x, y)) if i < x.start => y.start - (x.start - i),
        Some((x, y)) if x.len() == y.len() && alike(&a, i, &b, y.start + i - x.start) => y.start + i - x.start,
        Some((_, y)) => {
            let near = (length(&b[..y.start])..length(&b[..y.end]), false);
            return note_became(old, new, start).unwrap_or(near);
        }
    };
    let from = length(&b[..j]);
    // Now it's in a chord: then that is what came
    if open_chords(&b[..j].concat()) > open_chords(&a[..i].concat()) {
        let open = b[..j].iter().rposition(|word| *word == "[").unwrap_or(j);
        let close = b[j..].iter().position(|word| *word == "]").map_or(j, |n| j + n);
        let came = |k: usize| hunks.iter().any(|(_, y)| y.contains(&k));
        let others = close == j || (open..close).any(|k| k != j && b[k].starts_with(letter) && !came(k));
        if !own || !others {
            return (length(&b[..open])..length(&b[..=close]), a[i].starts_with(letter));
        }
    }
    let row = start..start + a[i].len();
    if steps(old, &row, a[i]) {
        let step = from + at - start;
        return if steps(old, &row, b[j]) { (step..step + 1, true) } else { (from..from + b[j].len(), false) };
    }
    (from..from + b[j].len(), true)
}

/// Whether one of these may have become the other: both are the same kind of word, a pitch
/// or what is behind the same mark.
fn alike(a: &[&str], i: usize, b: &[&str], j: usize) -> bool {
    let role = |all: &[&str], i: usize| {
        i.checked_sub(1).and_then(|i| all[i].chars().next()).filter(|c| MARKS.contains(c) || *c == ')')
    };
    a[i] == b[j] || a[i].starts_with(letter) && b[j].starts_with(letter) && role(a, i) == role(b, j)
}

/// The same for a word that belongs to a note, if as many notes and other things came as
/// went: the pitch, or the end of the same kind.
fn note_became(old: &str, new: &str, at: usize) -> Option<(Range<usize>, bool)> {
    let (a, b) = (parts(old), parts(new));
    let i = a.iter().position(|part| part.contains(&at))?;
    let x: Vec<&str> = a.iter().map(|part| &old[part.clone()]).collect();
    let y: Vec<&str> = b.iter().map(|part| &new[part.clone()]).collect();
    let (p, q) = compare(&x, &y).into_iter().find(|(p, q)| p.contains(&i) && p.len() == q.len())?;
    let j = q.start + i - p.start;
    if !is_note(x[i]) || !is_note(y[j]) {
        return None;
    }
    let ((head, was), (to, now)) = (ends(x[i]), ends(y[j]));
    let start = b[j].start;
    if at - a[i].start < head {
        return Some((start..start + to, true));
    }
    let k = was.iter().position(|end| end.as_ref().is_some_and(|end| end.contains(&(at - a[i].start))))?;
    let Some(end) = &now[k] else { return Some((b[j].end..b[j].end, false)) };
    let mark = start + end.start;
    Some((if old[at..].starts_with(MARKS) { mark..mark + 1 } else { mark + 1..start + end.end }, true))
}

/// The words of a line with all that belongs to each. (How often a group is played is none.)
fn parts(line: &str) -> Vec<Range<usize>> {
    let mut all = Vec::new();
    let mut at = 0;
    while let Some(start) = line[at..].find(in_word).map(|i| at + i) {
        at = around(line, start..start).end;
        if !line[..start].ends_with(')') {
            all.push(start..at);
        }
    }
    all
}

/// Whether this is a note, a rest or one end of a chord.
pub(super) fn is_note(word: &str) -> bool {
    word.starts_with(|c: char| letter(c) || "[]".contains(c)) && !word.contains('=') && whole(None, word)
}

pub(super) fn notes(s: &str) -> bool {
    parts(s).into_iter().any(|part| is_note(&s[part]))
}

/// Where the pitch of a note ends, and where its glide, its length and its velocity are.
pub(super) fn ends(note: &str) -> (usize, [Option<Range<usize>>; 3]) {
    let end = |mark: char| {
        let start = note.find(mark)?;
        Some(start..note[start + 1..].find(MARKS).map_or(note.len(), |i| start + 1 + i))
    };
    (note.find(MARKS).unwrap_or(note.len()), ['>', ':', '@'].map(end))
}

/// The same for what is behind a chord, if this is the end of one: a glide before the bracket
/// belongs to the last note in it.
pub(super) fn ends_behind(note: &str) -> (usize, [Option<Range<usize>>; 3]) {
    let start = note.rfind(']').map_or(0, |i| i + 1);
    let (head, all) = ends(&note[start..]);
    (start + head, all.map(|end| end.map(|end| start + end.start..start + end.end)))
}

/// The words of a line that changed. If most of it did, it's one change.
fn in_a_line(at: usize, old: &str, new: &str, all: &mut Vec<Change>) {
    let mut found = by_words(at, old, new);
    let changed: usize = found.iter().map(size).sum();
    if changed * 2 > old.len() + new.len() {
        found = vec![trimmed(at, old, new)];
    }
    all.append(&mut found);
}

fn by_words(at: usize, old: &str, new: &str) -> Vec<Change> {
    let (a, b) = (words(old), words(new));
    let mut found: Vec<Change> = Vec::new();
    for (x, y) in compare(&a, &b) {
        let start = at + length(&a[..x.start]);
        let (was, is) = (a[x].concat(), b[y].concat());
        let place = start - at..start - at + was.len();
        if steps(old, &place, &is) {
            let differs = was.char_indices().zip(is.chars()).filter(|((_, a), b)| a != b);
            found.extend(differs.map(|((i, _), b)| (start + i..start + i + 1, b.to_string())));
        } else {
            found.push(trimmed(start, &was, &is));
        }
    }
    found
}

/// Where the characters of one text stand in another, if they still do.
pub(crate) struct Kept {
    /// What was changed, and by how much all behind it has moved.
    changes: Vec<(Range<usize>, isize)>,
}

impl Kept {
    pub fn new(old: &str, new: &str) -> Kept {
        let mut by = 0;
        let changes = differences(old, new).into_iter().map(|(range, new)| {
            by += new.len() as isize - range.len() as isize;
            (range, by)
        });
        Kept { changes: changes.collect() }
    }

    pub fn to(&self, at: Range<usize>) -> Option<Range<usize>> {
        let next = self.changes.partition_point(|(range, _)| range.end <= at.start);
        if self.changes.get(next).is_some_and(|(range, _)| range.start < at.end) {
            return None;
        }
        let by = next.checked_sub(1).map_or(0, |last| self.changes[last].1);
        Some(at.start.checked_add_signed(by)?..at.end.checked_add_signed(by)?)
    }
}

/// How much a change changes.
pub(super) fn size((range, new): &Change) -> usize {
    range.len() + new.len()
}

/// How many words are others in the second text, however many letters of them. (In
/// a drum row it's the steps that count.)
pub(super) fn apart(old: &str, new: &str) -> usize {
    let (a, b) = (lines(old), lines(new));
    let many = |s: &str| words(s).iter().filter(|word| says(word)).count();
    let within = |old: &str, new: &str| -> usize {
        by_words(0, old, new).iter().map(|(range, new)| many(&old[range.clone()]).max(many(new)).max(1)).sum()
    };
    let between = |(x, y): (Range<usize>, Range<usize>)| -> usize {
        if x.len() == y.len() {
            a[x].iter().zip(&b[y]).map(|(old, new)| within(old, new)).sum()
        } else {
            within(&a[x].concat(), &b[y].concat())
        }
    };
    compare(&a, &b).into_iter().map(between).sum()
}

fn length(parts: &[&str]) -> usize {
    parts.iter().map(|s| s.len()).sum()
}

/// `old` at `at` becomes `new`, without what both begin and end with.
fn trimmed(at: usize, old: &str, new: &str) -> Change {
    let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b);
    let top: usize = same.map(|(c, _)| c.len_utf8()).sum();
    let (old, new) = (&old[top..], &new[top..]);
    let same = old.chars().rev().zip(new.chars().rev()).take_while(|(a, b)| a == b);
    let tail: usize = same.map(|(c, _)| c.len_utf8()).sum();
    (at + top..at + top + old.len() - tail, new[..new.len() - tail].to_string())
}

/// Words, and each character between them by itself. A jump, `>8`, is one word; in a glide
/// the mark is one of its own.
pub(super) fn words(line: &str) -> Vec<&str> {
    let mut all = Vec::new();
    let mut at = 0;
    while let Some(c) = line[at..].chars().next() {
        let mut end = at + c.len_utf8();
        if letter(c) || c == '>' && !line[..at].ends_with(in_word) {
            end = line.len() - line[end..].trim_start_matches(letter).len();
        }
        all.push(&line[at..end]);
        at = end;
    }
    all
}

/// Whether a word is more than what stands between others.
fn says(word: &str) -> bool {
    word.starts_with(letter) || word.len() > 1 && word.starts_with('>')
}

/// Where two lists differ, with the fewest changes (Myers, 1986).
fn compare(a: &[&str], b: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    let top = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[top..].iter().rev().zip(b[top..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a_end, b_end) = (a.len() - tail, b.len() - tail);
    if top == a_end || top == b_end {
        return if a_end == b_end { Vec::new() } else { vec![(top..a_end, top..b_end)] };
    }
    let (a, b) = (&a[top..a_end], &b[top..b_end]);
    let (n, m) = (a.len() as isize, b.len() as isize);
    // How far into `a` one gets on each diagonal, after 0, 1, 2 ... changes
    let mut far = vec![0isize; 2 * MOST + 3];
    let on = |k: isize| (k + MOST as isize + 1) as usize;
    let down = |far: &[isize], d: isize, k: isize| k == -d || k != d && far[on(k - 1)] < far[on(k + 1)];
    let mut rounds: Vec<Vec<isize>> = Vec::new();
    let mut found = false;
    'search: for d in 0..=MOST as isize {
        rounds.push(far.clone());
        for k in (-d..=d).step_by(2) {
            let mut x = if down(&far, d, k) { far[on(k + 1)] } else { far[on(k - 1)] + 1 };
            while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            far[on(k)] = x;
            if x >= n && x - k >= m {
                found = true;
                break 'search;
            }
        }
    }
    if !found {
        return vec![(top..a_end, top..b_end)];
    }
    let mut all: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..rounds.len() as isize).rev() {
        let (far, k) = (&rounds[d as usize], x - y);
        let new = down(far, d, k);
        x = if new { far[on(k + 1)] } else { far[on(k - 1)] };
        y = if new { x - k - 1 } else { x - k + 1 };
        let (from_a, from_b) = (top + x as usize, top + y as usize);
        let (to_a, to_b) = (from_a + !new as usize, from_b + new as usize);
        match all.last_mut() {
            Some((p, q)) if (p.start, q.start) == (to_a, to_b) => (p.start, q.start) = (from_a, from_b),
            _ => all.push((from_a..to_a, from_b..to_b)),
        }
    }
    all.reverse();
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody looks after a word that counts as broken already, so none may count that a song
    /// can have. What the song reader says decides.
    #[test]
    fn only_what_no_song_can_have_is_broken() {
        let can_be_read = |line: &str| crate::hand::Hand::read(&format!("bpm 120\ntrack a\n{line}\n"), None).is_ok();
        let is_broken = |line: &str| {
            let inside = |at: usize| line[..at].ends_with(letter) && line[at..].starts_with(letter);
            (0..=line.len()).any(|at| !inside(at) && broken(line, at).is_some())
        };
        for line in
            ["C4>G2:1@0.5 >8 R:2 |", "[C4 >4]", "[C4 >4]:2 E4", "[>8 C4 E2>7]@0.6", "[ C4 >4 ] >8", "[C4 E4]>G2:1"]
        {
            assert_eq!((can_be_read(line), is_broken(line)), (true, false), "{line}");
        }
        assert_eq!((can_be_read("[A2>7 ( >4)x2]"), is_broken("[A2>7 ( >4)x2]")), (true, false));
        for line in ["[ >8]", "[>8   >8]", "[( >8)x2]", "[C4 >4]>G2", "[C4>E4 G4]>G2", "[ ]:1", "C4:1:2", "R>C4"] {
            assert_eq!((can_be_read(line), is_broken(line)), (false, true), "{line}");
        }
    }

    /// Characters that nobody has changed are found again, each at its own place.
    #[test]
    fn what_was_kept_is_found_again() {
        let (old, new) = ("(C4)x4 D5:1 D5:1\nE4\nF4\n", "(C4)x12 D5:1 D5:2\nE4\n# low\nF4\n");
        let kept = Kept::new(old, new);
        let to = |at: Range<usize>| kept.to(at).map(|at| (at.start, &new[at]));
        assert_eq!([to(1..3), to(7..11)], [Some((1, "C4")), Some((8, "D5:1"))]);
        assert_eq!([to(17..19), to(20..22)], [Some((18, "E4")), Some((27, "F4"))]);
        assert_eq!([to(4..6), to(12..16)], [None, None]);
        assert_eq!(Kept::new(old, old).to(12..16), Some(12..16));
    }
}
