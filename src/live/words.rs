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
use std::ops::Range;

/// A stretch of the text, and what stands there instead.
pub(super) type Change = (Range<usize>, String);

/// Two texts with more changes than this between them are not compared any
/// closer: the whole stretch counts as new.
const MOST: usize = 400;

/// Part of a number or a name. `C4:1@0.5` is three of them.
fn letter(c: char) -> bool {
    !c.is_whitespace() && !"()[]{}<>|:=,@".contains(c)
}

/// Part of a note with all that belongs to it, as in `C4>G3:1@0.5`, or of another word.
pub(super) fn in_word(c: char) -> bool {
    !c.is_whitespace() && !"()[]{}|,".contains(c)
}

/// The word at this place, if it is none that a song can have. It comes with what it
/// leans on: the bracket or bar before it, the space where a length has no note, and
/// what is behind a glide to nowhere.
pub(super) fn broken(text: &str, at: usize) -> Option<Range<usize>> {
    let from = text[..at].trim_end_matches(in_word).len();
    let to = text.len() - text[at..].trim_start_matches(in_word).len();
    let word = &text[from..to];
    if word.is_empty() {
        return None;
    }
    let before = text[..from].chars().next_back();
    let leans = before.filter(|c| ")]}|".contains(*c) || word.starts_with([':', '@']));
    let behind = text[to..].chars().next().filter(|_| word.len() > 1 && word.ends_with('>'));
    let len = |c: Option<char>| c.map_or(0, char::len_utf8);
    let meet = text[..at].ends_with(letter) && text[at..].starts_with(letter) && !steps(text, &(at..at), "");
    (meet || behind.is_some() || !whole(leans, word)).then(|| from - len(leans)..to + len(behind))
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

/// Where to put this once more, now that others have changed the text beside it, and how:
/// my length in the place of theirs, and my note beside theirs with a space between.
pub(super) fn beside(text: &str, mut at: Range<usize>, new: &str) -> (Range<usize>, String) {
    let marks = [':', '@', '>'];
    let mut new = new.to_string();
    let then = |at: &Range<usize>, new: &str| [&text[..at.start], new, &text[at.end..]].concat();
    let word = text[..at.start].trim_end_matches(in_word).len();
    if word < at.start && broken(&then(&at, &new), at.start).is_some() {
        let theirs = text[word..at.start].find(marks);
        match theirs.filter(|_| new.starts_with(marks)) {
            Some(theirs) => at.start = word + theirs,
            None => new.insert(0, ' '),
        }
    }
    let rest = &text[at.end..];
    let joins = new.ends_with(in_word) && rest.starts_with(in_word);
    if joins && broken(&then(&at, &new), at.start + new.len()).is_some() {
        if rest.starts_with(marks) {
            at.end += rest.find(|c: char| !in_word(c)).unwrap_or(rest.len());
        } else {
            new.push(' ');
        }
    }
    (at, new)
}

/// Can this be a word of a song, behind this bracket, bar or space? A note has one
/// length, one velocity and one glide, a rest has no glide and a jump none of them.
fn whole(before: Option<char>, word: &str) -> bool {
    let marks = [':', '@', '>'];
    let suffix = matches!(before, Some(']' | '}'));
    if before == Some(')') {
        return !word.contains(marks);
    }
    if !suffix && word.starts_with(marks) {
        return word.len() == 1 || word.starts_with('>') && !word[1..].contains(marks);
    }
    let rest = !suffix && matches!(word.split(marks).next(), Some("R" | "r" | "."));
    let late = word.find('@').zip(word.find(':')).is_some_and(|(at, colon)| at < colon);
    marks.iter().all(|c| word.matches(*c).count() < 2) && !late && !(rest && word.contains('>'))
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
        // A broken word is all mine, or belongs to one change with the next
        let start = all[..i].iter().fold(all[i].0.start, |at, (range, new)| at + new.len() - range.len());
        let (over, under) = overhang(&then, start..start + all[i].1.len());
        let last = i.checked_sub(1).map_or(0, |i| all[i].0.end);
        let next = all.get(i + 1).map_or(text.len(), |(range, _)| range.start);
        let from = all[i].0.start - left.max(over.min(all[i].0.start - last));
        let to = all[i].0.end + right.max(under.min(next - all[i].0.end));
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
fn put(text: &str, all: &[Change]) -> String {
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
    let comes_or_goes = old.is_empty() || new.is_empty();
    let sides = (before.bytes().next_back(), after.bytes().next());
    if left + right > 0 || !comes_or_goes || whole_lines(if old.is_empty() { new } else { old }, sides) {
        return (left, right);
    }
    match (last(""), first("")) {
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

/// The words of a line, sorted.
fn in_order(line: &str) -> Vec<&str> {
    let mut all: Vec<&str> = words(line).into_iter().filter(|word| word.starts_with(letter)).collect();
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
/// any more, this is only near it.
pub(super) fn became(old: &str, new: &str, at: usize) -> (Range<usize>, bool) {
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
    let (word, sure) = word_became(a[i], b[j], at);
    (start + word.start..start + word.end, sure)
}

/// The same inside a line.
fn word_became(old: &str, new: &str, at: usize) -> (Range<usize>, bool) {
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
        Some((x, y)) if x.len() == y.len() => y.start + i - x.start,
        Some((_, y)) => return (length(&b[..y.start])..length(&b[..y.end]), false),
    };
    let from = length(&b[..j]);
    // Now it's in a chord: then that is what came
    if open_chords(&b[..j].concat()) > open_chords(&a[..i].concat()) {
        let open = b[..j].iter().rposition(|word| *word == "[").unwrap_or(j);
        let close = b[j..].iter().position(|word| *word == "]").map_or(j, |n| j + n);
        return (length(&b[..open])..length(&b[..=close]), a[i].starts_with(letter));
    }
    let row = start..start + a[i].len();
    if steps(old, &row, a[i]) {
        let step = from + at - start;
        return if steps(old, &row, b[j]) { (step..step + 1, true) } else { (from..from + b[j].len(), false) };
    }
    (from..from + b[j].len(), true)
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

/// How much a change changes.
pub(super) fn size((range, new): &Change) -> usize {
    range.len() + new.len()
}

/// How many words are others in the second text, however many letters of them. (In
/// a drum row it's the steps that count.)
pub(super) fn apart(old: &str, new: &str) -> usize {
    let (a, b) = (lines(old), lines(new));
    let many = |s: &str| words(s).iter().filter(|word| word.starts_with(letter)).count();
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

/// Words, and each character between them by itself.
fn words(line: &str) -> Vec<&str> {
    let mut all = Vec::new();
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        let end = if letter(c) { rest.find(|c: char| !letter(c)).unwrap_or(rest.len()) } else { c.len_utf8() };
        all.push(&rest[..end]);
        rest = &rest[end..];
    }
    all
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
