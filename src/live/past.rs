// What the file has said, to compare it with when somebody else has written it.
//
// From one save to the next nearly every line stays the same. So each line is
// kept once, and a text is the numbers of its lines: there is room for 1800
// texts as long as the longest song Patina has, and for many more of others.
// To compare them all with a file is then a matter of counting.

use super::lines::hash;
use super::{wish, words};
use crate::song::strip_comment;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, SystemTime};

/// About so many bytes, and then the older half goes.
const MOST: usize = 1 << 24;

/// Whoever saves so soon after a text has come into the file hasn't read it yet. (A program
/// may have. Then a line that it changed stands there twice, and everybody sees that.)
const UNREAD: Duration = Duration::from_secs(2);

/// The edits a text knew: the first so many, and these.
pub(super) type Knew = (usize, Vec<usize>);

/// How much the lines have in common that make a sound, and how long they are in each of
/// the two. All comments and wishes can be others, and it's still the same song. Where
/// nothing sounds yet, they are the song.
pub(super) fn heard_in_both(old: &str, new: &str) -> (usize, usize, usize) {
    fn lines(text: &str, all: bool) -> impl Iterator<Item = &str> {
        let line = move |line| if all { line } else { strip_comment(line) };
        text.lines().map(line).map(str::trim_end).filter(|line| !line.is_empty())
    }
    let silent = lines(old, false).next().is_none();
    let heard = |text| lines(text, silent);
    let long = |text| heard(text).map(str::len).sum();
    let mut left = HashMap::new();
    heard(new).for_each(|line| *left.entry(line).or_insert(0) += 1);
    let mut same = 0;
    for line in heard(old) {
        if let Some(n) = left.get_mut(line).filter(|n| **n > 0) {
            *n -= 1;
            same += line.len();
        }
    }
    (same, long(old), long(new))
}

#[derive(Clone, Default)]
pub(super) struct Past {
    lines: Vec<String>,
    numbers: HashMap<String, u32>,
    texts: Vec<(Knew, Vec<u32>)>,
    bytes: usize,
    /// There were others before the first of these, and they are gone.
    cut: bool,
    /// When they came into the file, as the disk says. Of one that isn't here nobody knows
    /// whether it ever stood there.
    came: BTreeMap<Knew, SystemTime>,
}

impl Past {
    pub fn add(&mut self, knew: Knew, text: &str) {
        let mut all = Vec::new();
        for line in text.split_inclusive('\n') {
            let known = self.numbers.get(line).copied();
            all.push(known.unwrap_or(self.lines.len() as u32));
            if known.is_none() {
                self.numbers.insert(line.to_string(), self.lines.len() as u32);
                self.lines.push(line.to_string());
                self.bytes += 2 * line.len();
            }
        }
        if self.texts.last().is_some_and(|(_, last)| *last == all) {
            self.texts.pop();
        } else {
            self.bytes += 4 * all.len();
        }
        self.texts.push((knew, all));
        if self.bytes > MOST && self.texts.len() > 1 {
            let old = std::mem::take(self);
            self.cut = true;
            for (knew, text) in &old.texts[old.texts.len().div_ceil(2)..] {
                self.add(knew.clone(), &old.text(text));
                old.came.get(knew).into_iter().for_each(|when| self.came(*when));
            }
        }
    }

    /// What was added last came into the file at this moment.
    pub fn came(&mut self, when: SystemTime) {
        let last = self.last().cloned();
        self.came.extend(last.map(|knew| (knew, when)));
    }

    /// All of them, the oldest first, and when they came.
    pub fn all(&self) -> impl Iterator<Item = (Knew, String, Option<SystemTime>)> + '_ {
        self.texts.iter().map(|(knew, text)| (knew.clone(), self.text(text), self.came.get(knew).copied()))
    }

    /// These, and then those.
    pub fn and(&self, later: &Past) -> Past {
        let mut all = self.clone();
        all.cut |= self.texts.is_empty() && later.cut;
        for (knew, text, came) in later.all() {
            all.add(knew, &text);
            came.into_iter().for_each(|when| all.came(when));
        }
        all
    }

    /// There were others before the first of these.
    pub fn cut(&mut self) {
        self.cut = true;
    }

    /// Can this file go on from one of those that are gone? Then nobody knows what had been read. It
    /// can if the first of these is the nearest, or if it's `as_near` as that: where one word changes
    /// all the time, every text is as far away. (What says the same as one of them brings nothing.)
    pub fn may_be_older(&self, file: &str, as_near: bool) -> bool {
        let Some((_, first)) = self.texts.first().filter(|_| self.cut) else { return false };
        let (first, Some((_, read))) = (self.text(first), self.closest(file)) else { return false };
        let far = |text: &str| (words::lines_apart(text, file), words::apart(text, file));
        read != file && (first == read || as_near && far(&first) <= far(&read))
    }

    pub fn last(&self) -> Option<&Knew> {
        self.texts.last().map(|(knew, _)| knew)
    }

    /// Take out what was added last.
    pub fn pop(&mut self) -> Option<(Knew, String)> {
        let (knew, text) = self.texts.pop()?;
        self.bytes -= 4 * text.len();
        Some((knew, self.text(&text)))
    }

    pub fn hashes(&self) -> impl Iterator<Item = u64> + '_ {
        self.texts.iter().map(|(_, text)| hash(self.text(text).as_bytes()))
    }

    /// The same without all that was added after the text with this hash. None: there is
    /// no such text.
    pub fn up_to(&self, stood: u64) -> Option<Past> {
        let is_it = |(_, text): &(Knew, Vec<u32>)| hash(self.text(text).as_bytes()) == stood;
        let at = self.texts.iter().rposition(is_it)?;
        let mut past = self.clone();
        let later = past.texts.split_off(at + 1);
        past.bytes -= later.iter().map(|(_, text)| 4 * text.len()).sum::<usize>();
        Some(past)
    }

    fn text(&self, lines: &[u32]) -> String {
        lines.iter().map(|n| self.lines[*n as usize].as_str()).collect()
    }

    /// The text with the fewest changes from there to `file`, and of those the
    /// last: whoever writes in the file has usually just read it. So a change is a
    /// word, however many letters of it are others. From E4 to C4 it's no shorter
    /// way than from A3. None: the file has another song than any of them.
    pub fn closest(&self, file: &str) -> Option<(Knew, String)> {
        self.closest_at(file, None)
    }

    /// The same for a file that was saved at this moment: whoever wrote it may have gone on
    /// from a later one that had come there before. With None they can't have.
    pub fn closest_at(&self, file: &str, when: Option<SystemTime>) -> Option<(Knew, String)> {
        let mut has = vec![0u32; self.lines.len()];
        for n in file.split_inclusive('\n').filter_map(|line| self.numbers.get(line)) {
            has[*n as usize] += 1;
        }
        // How many lines only one of the two has, and how long they are
        let in_file = file.split_inclusive('\n').count();
        let mut left = has.clone();
        let (mut far, mut apart) = (Vec::new(), Vec::new());
        // And how many of them say a wish
        let mut wished = Vec::new();
        for (_, text) in &self.texts {
            let (mut long, mut same, mut alike, mut wishes) = (0, 0, 0, 0);
            for n in text.iter().map(|n| *n as usize) {
                long += self.lines[n].len();
                if left[n] > 0 {
                    left[n] -= 1;
                    same += self.lines[n].len();
                    alike += 1;
                } else if wish::is_wish(&self.lines[n]) {
                    wishes += 1;
                }
            }
            text.iter().for_each(|n| left[*n as usize] = has[*n as usize]);
            far.push(text.len() + in_file - 2 * alike);
            apart.push(long + file.len() - 2 * same);
            wished.push(wishes);
        }
        let least = *far.iter().min()?;
        // With hardly a line in common, the closest would only be the shortest
        let last = far.iter().rposition(|far| *far == least)?;
        let text = self.text(&self.texts[last].1);
        let both = text.len() + file.len();
        let size: usize = words::differences(&text, file).iter().map(words::size).sum();
        if apart[last] * 4 > both * 3 && size * 2 > both {
            let (same, ours, theirs) = heard_in_both(&text, file);
            if same * 8 <= ours + theirs {
                return None;
            }
        }
        let differs = |text: &str| words::apart(text, file);
        let with_text = |i: usize| (i, self.text(&self.texts[i].1));
        // Words decide where whole lines don't. But nobody has read what had only just come: they
        // went on from an older one, even if this one has more of their words. (If all of them
        // are as new it was the oldest, and nothing goes that nobody saw.) Unless all that came
        // with it is still there: a program reads faster than that
        let has_read = |i: usize| i > 0 && words::has_what_came(&with_text(i - 1).1, &with_text(i).1, file);
        let near = (0..far.len()).rev().filter(|i| far[*i] == least);
        let (at, text) = near.clone().map(with_text).min_by_key(|(i, text)| {
            let is_new = self.can_have_read(*i, when) == Some(false) && !has_read(*i);
            (is_new, differs(text), if is_new { *i } else { 0 })
        })?;
        // Two lines came, and the first of them was taken out: without both it's as many lines
        // away. But who has the second one had read both, however long each of them is
        let many = |i: usize, n: &u32| self.texts[i].1.iter().filter(|m| *m == n).count();
        let mut more = has.clone();
        self.texts[at].1.iter().for_each(|n| more[*n as usize] = more[*n as usize].saturating_sub(1));
        let is_one = |i: usize, n: &u32| more[*n as usize] > 0 && many(i, n) > many(at, n);
        let brings = |i: &usize| *i > at && self.texts[*i].1.iter().any(|n| is_one(*i, n));
        let (at, text) = near.clone().filter(brings).find(|i| has_read(*i)).map_or((at, text), with_text);
        // A line that came later and has been changed since is one more in the file and one
        // less, so whole lines speak for the text before it. But who has changed it has read it.
        // (Two that were put there at the same moment look just like that, and both have to
        // stay. So if nobody knows, it hasn't been read)
        let is_later = |i: &usize| far[*i] > least && self.texts[*i].0 > self.texts[at].0;
        let is_read = |i: &usize| self.can_have_read(*i, when) == Some(true);
        let later = (0..far.len()).rev().filter(is_later).filter(is_read).map(with_text);
        let later = later.filter(|(_, there)| words::went_on(&text, there, file)).min_by_key(|(i, _)| far[*i]);
        let (at, text) = later.unwrap_or((at, text));
        let near = (self.texts[at].0.clone(), text);
        // Who does a wish takes its line out, and then the file looks like a copy from
        // before it was said. It is none if it has done what it lacks, and is as close. (A wish
        // that has only just come was done by nobody)
        let nearest = differs(&near.1);
        let is_wish = |i: &usize| wished[*i] > 0 && far[*i] - wished[*i] <= least;
        let is_known = |i: &usize| self.can_have_read(*i, when) != Some(false);
        let mut done = (0..far.len()).rev().filter(is_wish).filter(is_known).map(with_text);
        let is_done = |text: &str| wish::done(text, file).is_some_and(|rest| differs(&rest) <= nearest);
        Some(done.find(|(_, text)| is_done(text)).map_or(near, |(i, text)| (self.texts[i].0.clone(), text)))
    }

    /// Can whoever saved the file at this moment have read that one there? None: nobody knows
    /// when it came, or whether it did.
    fn can_have_read(&self, i: usize, when: Option<SystemTime>) -> Option<bool> {
        let came = self.came.get(&self.texts[i].0)?;
        when.map(|when| when >= *came + UNREAD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line comes into the file, and then one more is saved that is nearly the same, without
    /// the first. After a while that is the first one, changed. At the same moment it's another.
    #[test]
    fn who_saves_at_the_moment_a_line_comes_has_not_read_it() {
        let old = "bpm 120\ntrack bass\nC4:1 D4\n";
        let [there, file] = ["C5", "D5"].map(|last| format!("{old}G4:1 A4 B4 {last}\n"));
        let mut past = Past::default();
        past.add((1, Vec::new()), old);
        past.add((2, Vec::new()), &there);
        let when = SystemTime::now();
        let from = |past: &Past, when| past.closest_at(&file, when).unwrap().1;
        // nobody knows whether it ever stood there
        assert_eq!(from(&past, Some(when + UNREAD * 2)), old);
        past.came(when);
        assert_eq!(from(&past, Some(when + UNREAD / 2)), old);
        // (a copy that keeps its time)
        assert_eq!(from(&past, Some(when - UNREAD)), old);
        assert_eq!(from(&past, Some(when + UNREAD * 2)), there);
        // where the file stood before, nobody has read a later one
        assert_eq!(from(&past, None), old);
    }

    /// Two change the same place at the same moment. The second one hasn't read what the first
    /// one wrote, even if they chose some of the same words. After a while they have.
    #[test]
    fn who_changes_the_same_place_at_once_has_not_read_the_new_one() {
        let old = "bpm 120\ntrack bass\nC4:1 D4\n# one\n";
        for (place, first, second) in [("C4", "E4", "G4"), ("# one", "# x y", "# x z")] {
            let [there, file] = [first, second].map(|new| old.replace(place, new));
            let mut past = Past::default();
            past.add((1, Vec::new()), old);
            past.came(SystemTime::UNIX_EPOCH);
            past.add((2, Vec::new()), &there);
            let from = |past: &Past, when| past.closest_at(&file, Some(when)).unwrap().1;
            let when = SystemTime::now();
            // (nobody knows when it came, so the last one counts, as after a kill)
            assert_eq!(from(&past, when), there);
            past.came(when);
            assert_eq!([from(&past, when + UNREAD / 2), from(&past, when + UNREAD * 2)], [old.to_string(), there.clone()]);
        }
    }

    /// Two lines come, and at the same moment somebody takes out the first one, or changes another
    /// word of a line that has only just changed. They had read what came: it is in their file.
    #[test]
    fn who_has_what_has_just_come_has_read_it() {
        let song = "bpm 120\ntrack bass\nC4:1 D4 E4\n".to_string();
        let one = |line: &str| [song.clone(), format!("{song}{line}"), format!("{song}{line}# two\n")];
        let word = [song.clone(), song.replace("E4", "G4"), song.replace("E4", "G4").replace("D4", "A4")];
        for (texts, file) in [
            (one("# one\n"), format!("{song}# two\n")),
            (one("# one that is longer than the other\n"), format!("{song}# two\n")),
            (one("A4:1 B4\n"), format!("{song}# two\n")),
            (one("# one\n").map(|text| text.replace("# two", "(A4:1 B4)x2")), format!("{song}(A4:1 B4)x2\n")),
            (word.clone(), word[2].replace("C4", "B4")),
        ] {
            for seconds in [0, 1, 4] {
                let (mut past, when) = (Past::default(), SystemTime::now());
                for (n, text) in texts.iter().enumerate() {
                    past.add((n + 1, Vec::new()), text);
                    past.came(if n == 0 { SystemTime::UNIX_EPOCH } else { when });
                }
                let read = past.closest_at(&file, Some(when + Duration::from_secs(seconds))).unwrap().1;
                assert_eq!(read, texts[2], "{seconds} s later: {file}");
            }
        }
        // (who has only the first one, and changes that, may have had it from there)
        let mut past = Past::default();
        let when = SystemTime::now();
        for (n, text) in word.iter().enumerate() {
            past.add((n + 1, Vec::new()), text);
            past.came(when);
        }
        let read = past.closest_at(&word[1].replace("D4", "F4"), Some(when)).unwrap().1;
        assert_eq!(read, word[1]);
    }

    /// Somebody changes a note in the same moment in which somebody else wishes something of it.
    /// They haven't done that wish.
    #[test]
    fn a_wish_that_has_only_just_come_is_not_done() {
        let old = "bpm 120\ntrack bass\nC4:1 D4\n";
        let (wished, file) = (old.replace("C4", "#? 1 higher\nC4"), old.replace("D4", "E4"));
        let mut past = Past::default();
        past.add((1, Vec::new()), old);
        past.add((2, Vec::new()), &wished);
        let when = SystemTime::now();
        past.came(when);
        let from = |when| past.closest_at(&file, Some(when)).unwrap().1;
        assert_eq!([from(when + UNREAD / 2), from(when + UNREAD * 2)], [old.to_string(), wished.clone()]);
    }
}
