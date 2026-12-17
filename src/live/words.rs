// What an edit replaces, word by word.
//
// If one hand makes 1 into 12 and another makes the same 1 into 2, letter by
// letter both would fit, and the note would be 22 long. So an edit always
// takes whole numbers and names, and where something only comes or goes, it
// takes the space beside it too. Whole lines may come and go by themselves:
// two new tracks at the end of a song are no quarrel. Nor are two steps of
// one drum row.

use crate::hand::Splice;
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
    let mut i = 0;
    while i < all.len() {
        let (left, right) = growth(text, &all[i].0, &all[i].1);
        let (from, to) = (all[i].0.start - left, all[i].0.end + right);
        if i > 0 && from <= all[i - 1].0.end {
            i -= 1;
            join(text, &mut all, i);
        } else if i + 1 < all.len() && to >= all[i + 1].0.start {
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
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
    let mut all = Vec::new();
    let (mut at, mut line) = (0, 0);
    for (x, y) in compare(&a, &b) {
        at += length(&a[line..x.start]);
        line = x.end;
        if x.len() == y.len() {
            for (old, new) in a[x].iter().zip(&b[y]) {
                in_a_line(at, old, new, &mut all);
                at += old.len();
            }
        } else {
            let (a, b) = (&a[x], &b[y]);
            for (x, y) in pairs(a, b) {
                let old = a[x].concat();
                in_a_line(at, &old, &b[y].concat(), &mut all);
                at += old.len();
            }
        }
    }
    all
}

/// Which line has become which, if there are more of them now, or fewer: in the same order,
/// and so that the least changes. The others come or go as whole lines. So what somebody
/// puts between two lines isn't in the way of who writes both of them anew.
fn pairs(a: &[&str], b: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    let (n, m) = (a.len(), b.len());
    // How much changes from line `i` of the one and `j` of the other to their ends
    let mut rest = vec![vec![0; m + 1]; n + 1];
    (0..n).rev().for_each(|i| rest[i][m] = rest[i + 1][m] + a[i].len());
    (0..m).rev().for_each(|j| rest[n][j] = rest[n][j + 1] + b[j].len());
    let near = |i: usize, j: usize| match n * m > MOST * MOST / 16 {
        true => a[i].len() + b[j].len(),
        false => by_words(0, a[i], b[j]).iter().map(size).sum(),
    };
    let mut is_pair = vec![vec![false; m]; n];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let alone = (rest[i + 1][j] + a[i].len()).min(rest[i][j + 1] + b[j].len());
            let both = rest[i + 1][j + 1] + near(i, j);
            is_pair[i][j] = both <= alone;
            rest[i][j] = both.min(alone);
        }
    }
    let mut all: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        let (x, y) = if i < n && j < m && is_pair[i][j] {
            (i..i + 1, j..j + 1)
        } else if j == m || i < n && rest[i][j] == rest[i + 1][j] + a[i].len() {
            (i..i + 1, j..j)
        } else {
            (i..i, j..j + 1)
        };
        (i, j) = (x.end, y.end);
        match all.last_mut() {
            Some((p, q)) if p.is_empty() && x.is_empty() || q.is_empty() && y.is_empty() => (p.end, q.end) = (i, j),
            _ => all.push((x, y)),
        }
    }
    all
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
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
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
