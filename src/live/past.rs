// What the file has said, to compare it with when somebody else has written it.
//
// From one save to the next nearly every line stays the same. So each line is
// kept once, and a text is the numbers of its lines: there is room for 1800
// texts as long as the longest song Patina has, and for many more of others.
// To compare them all with a file is then a matter of counting.

use super::{wish, words};
use crate::song::strip_comment;
use std::collections::HashMap;

/// About so many bytes, and then the older half goes.
const MOST: usize = 1 << 24;

/// Whoever saves so soon after a text has come into the file hasn't read it yet. (A program
/// may have. Then a line that it changed stands there twice, and everybody sees that.) In
/// nanoseconds.
const UNREAD: u64 = 2_000_000_000;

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

/// A text that stood in the file.
#[derive(Clone, Debug, Default)]
pub(super) struct Text {
    pub knew: Knew,
    /// When it was seen there, in nanoseconds since 1970 as the disk counts them. If somebody
    /// has saved it, when that was written.
    pub when: u64,
    /// How many new texts had come there by then. It made way for the next one.
    pub put: u64,
    /// Somebody has saved it, and this came of it.
    pub made: Option<usize>,
    /// They have saved it in the old file that had made way for this one.
    pub aside: Option<u64>,
    /// Its lines, by their numbers. None: nobody has asked for them yet.
    lines: Option<Vec<u32>>,
}

impl Text {
    pub fn new(knew: Knew, when: u64, put: u64) -> Self {
        Self { knew, when, put, ..Self::default() }
    }

    /// Was this saved in the song's file itself, by somebody who had nothing but that file? (Then
    /// they are one and the same here: each has read what was saved there before. What was saved
    /// in an old file after it had made way nobody else has read: whoever reads the song's file
    /// has the new text.)
    fn is_by_them(&self) -> bool {
        self.made.is_some() && self.aside.is_none()
    }
}

/// All that stood in the file, in this order: whoever had an old file open can have read what is
/// before the new one that took its place.
#[derive(Clone, Default)]
pub(super) struct Past {
    lines: Vec<String>,
    numbers: HashMap<String, u32>,
    texts: Vec<Text>,
    bytes: usize,
    /// There were more before these.
    cut: bool,
}

impl Past {
    /// One more. What it `says` can be told later (`says`).
    pub fn add(&mut self, text: Text, says: Option<&str>) {
        let lines = says.map(|says| self.numbered(says));
        let at = self.texts.partition_point(|there| there.put <= text.put);
        // (the same once more, and nobody has saved it: whoever reads it has read all that is in it)
        let same = at.checked_sub(1).filter(|_| text.made.is_none() && lines.is_some());
        if let Some(last) = same.map(|at| &mut self.texts[at]).filter(|last| last.lines == lines) {
            last.knew = text.knew;
            return;
        }
        self.bytes += lines.as_ref().map_or(0, |lines| 4 * lines.len());
        self.texts.insert(at, Text { lines, ..text });
        self.lighten();
    }

    fn numbered(&mut self, says: &str) -> Vec<u32> {
        let mut all = Vec::new();
        for line in says.split_inclusive('\n') {
            let known = self.numbers.get(line).copied();
            all.push(known.unwrap_or(self.lines.len() as u32));
            if known.is_none() {
                self.numbers.insert(line.to_string(), self.lines.len() as u32);
                self.lines.push(line.to_string());
                self.bytes += 2 * line.len();
            }
        }
        all
    }

    /// If they are too many the older half goes.
    fn lighten(&mut self) {
        if self.bytes > MOST && self.texts.len() > 1 {
            let old = std::mem::take(self);
            self.cut = true;
            for text in &old.texts[old.texts.len().div_ceil(2)..] {
                let says = text.lines.as_ref().map(|lines| old.text(lines));
                self.add(text.clone(), says.as_deref());
            }
        }
    }

    /// Those that nobody has asked for yet, and what they knew.
    pub fn unsaid(&self) -> Vec<(usize, Knew)> {
        let all = self.texts.iter().enumerate().filter(|(_, text)| text.lines.is_none());
        all.map(|(i, text)| (i, text.knew.clone())).collect()
    }

    /// This one says that.
    pub fn says(&mut self, i: usize, says: &str) {
        let lines = self.numbered(says);
        self.bytes += 4 * lines.len();
        self.texts[i].lines = Some(lines);
    }

    /// These never stood there, as far as anybody knows from now on.
    pub fn forget(&mut self, gone: impl Fn(&Knew) -> bool) {
        let bytes = &mut self.bytes;
        self.texts.retain(|text| {
            let goes = gone(&text.knew);
            if goes {
                *bytes = bytes.saturating_sub(4 * text.lines.as_ref().map_or(0, Vec::len));
            }
            !goes
        });
    }

    /// Another song begins.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// There were others before the first of these, and nobody knows them any more.
    pub fn is_cut(&mut self) {
        self.cut = true;
    }

    pub fn last(&self) -> Option<&Text> {
        self.texts.last()
    }

    /// Has this edit stood in the file, in one of these?
    pub fn has_had(&self, edit: usize) -> bool {
        self.texts.iter().any(|text| edit < text.knew.0 || text.knew.1.contains(&edit))
    }

    /// The same without those that only may have stood there, and nobody knows when.
    pub fn known_only(&self) -> Past {
        let mut known = self.clone();
        known.texts.retain(|text| text.made.is_some() || text.when != u64::MAX);
        known
    }

    /// Of these the first so many can have been read by whoever saves in the old file that had made
    /// way for this one. None: in the file itself.
    pub fn before(&self, aside: Option<u64>) -> usize {
        aside.map_or(self.texts.len(), |aside| self.texts.partition_point(|text| text.put < aside))
    }

    /// What somebody knew who has read this one, and has saved there since.
    pub fn knew(&self, i: usize, aside: Option<u64>) -> Knew {
        let (version, mut also) = self.texts[i].knew.clone();
        let later = self.texts[i + 1..self.before(aside)].iter().filter(|text| text.is_by_them());
        also.extend(later.filter_map(|text| text.made).filter(|made| *made >= version));
        also.sort();
        also.dedup();
        (version, also)
    }

    /// The last one that somebody has saved there, and those just before it, the oldest first.
    pub fn last_saved(&self, aside: Option<u64>, most: usize) -> Option<(usize, std::ops::Range<usize>)> {
        let last = self.texts[..self.before(aside)].iter().rposition(|text| text.is_by_them())?;
        Some((last, last.saturating_sub(most)..last))
    }

    fn text(&self, lines: &[u32]) -> String {
        lines.iter().map(|n| self.lines[*n as usize].as_str()).collect()
    }

    /// Whose lines are the same as those of `file`, if one is.
    pub fn same(&self, file: &str) -> Option<usize> {
        let lines: Option<Vec<u32>> =
            file.split_inclusive('\n').map(|line| self.numbers.get(line).copied()).collect();
        self.texts.iter().rposition(|text| lines.is_some() && text.lines == lines)
    }

    /// Of those with the fewest whole lines from there to `file`, the first.
    pub fn first_closest(&self, file: &str) -> Option<String> {
        let mut has = vec![0u32; self.lines.len()];
        for n in file.split_inclusive('\n').filter_map(|line| self.numbers.get(line)) {
            has[*n as usize] += 1;
        }
        let in_file = file.split_inclusive('\n').count();
        let far = |lines: &[u32]| {
            let (mut left, mut alike) = (has.clone(), 0);
            for n in lines.iter().map(|n| *n as usize) {
                if left[n] > 0 {
                    left[n] -= 1;
                    alike += 1;
                }
            }
            lines.len() + in_file - 2 * alike
        };
        let all = self.texts.iter().filter_map(|text| text.lines.as_deref());
        all.min_by_key(|lines| far(lines)).map(|lines| self.text(lines))
    }

    /// The text with the fewest changes from there to `file`, and of those the
    /// last: whoever writes in the file has usually just read it. So a change is a
    /// word, however many letters of it are others. From E4 to C4 it's no shorter
    /// way than from A3. None: the file has another song than any of them.
    pub fn closest(&self, file: &str) -> Option<(usize, String)> {
        self.closest_at(file, None, None)
    }

    /// The same for a file that was saved at this moment, in the old one that had made way for
    /// this one or in the file itself: nobody has read what came later, or had only just come.
    /// (Without a moment nobody knows, and all are alike.)
    pub fn closest_at(&self, file: &str, when: Option<u64>, aside: Option<u64>) -> Option<(usize, String)> {
        let texts = &self.texts[..self.before(aside)];
        let lines = |i: usize| texts[i].lines.as_deref().unwrap_or_default();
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
        for text in (0..texts.len()).map(lines) {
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
        let text = self.text(lines(last));
        let both = text.len() + file.len();
        let size: usize = words::differences(&text, file).iter().map(words::size).sum();
        if apart[last] * 4 > both * 3 && size * 2 > both {
            let (same, ours, theirs) = heard_in_both(&text, file);
            if same * 8 <= ours + theirs {
                return None;
            }
        }
        let differs = |text: &str| words::apart(text, file);
        let with_text = |i: usize| (i, self.text(lines(i)));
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
        let many = |i: usize, n: &u32| lines(i).iter().filter(|m| *m == n).count();
        let mut more = has.clone();
        lines(at).iter().for_each(|n| more[*n as usize] = more[*n as usize].saturating_sub(1));
        let is_one = |i: usize, n: &u32| more[*n as usize] > 0 && many(i, n) > many(at, n);
        let brings = |i: &usize| *i > at && lines(*i).iter().any(|n| is_one(*i, n));
        let (at, text) = near.clone().filter(brings).find(|i| has_read(*i)).map_or((at, text), with_text);
        // A line that came later and has been changed since is one more in the file and one
        // less, so whole lines speak for the text before it. But who has changed it has read it.
        // (Two that were put there at the same moment look just like that, and both have to
        // stay. So if nobody knows, it hasn't been read)
        let is_later = |i: &usize| far[*i] > least && *i > at;
        let is_read = |i: &usize| self.can_have_read(*i, when) == Some(true);
        let later = (0..far.len()).rev().filter(is_later).filter(is_read).map(with_text);
        let later = later.filter(|(_, there)| words::went_on(&text, there, file)).min_by_key(|(i, _)| far[*i]);
        let near = later.unwrap_or((at, text));
        // Who does a wish takes its line out, and then the file looks like a copy from
        // before it was said. It is none if it has done what it lacks, and is as close. (A wish
        // that has only just come was done by nobody)
        let nearest = differs(&near.1);
        let is_wish = |i: &usize| wished[*i] > 0 && far[*i] - wished[*i] <= least;
        let is_known = |i: &usize| self.can_have_read(*i, when) != Some(false);
        let mut done = (0..far.len()).rev().filter(is_wish).filter(is_known).map(with_text);
        let is_done = |text: &str| wish::done(text, file).is_some_and(|rest| differs(&rest) <= nearest);
        Some(done.find(|(_, text)| is_done(text)).unwrap_or(near))
    }

    /// Is this the first of all that are known, and does the file say something else? Then it may
    /// go on from one of those that are gone.
    pub fn may_be_older(&self, i: usize, is_same: bool) -> bool {
        self.cut && i == 0 && !is_same
    }

    /// Can whoever saved the file at this moment have read that one there?
    fn can_have_read(&self, i: usize, when: Option<u64>) -> Option<bool> {
        let text = &self.texts[i];
        let has_waited = |when| match text.made {
            // (it was saved over, or somebody else has saved it elsewhere)
            Some(_) => text.is_by_them() || when > text.when,
            None => when >= text.when.saturating_add(UNREAD),
        };
        when.map(has_waited)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// These stood there one after the other, and came at these moments.
    fn past(texts: &[(&str, u64)]) -> Past {
        let mut past = Past::default();
        for (n, (text, when)) in texts.iter().enumerate() {
            past.add(Text::new((n + 1, Vec::new()), *when, n as u64), Some(text));
        }
        past
    }

    const NOW: u64 = 1_766_031_532_000_000_000;

    /// A line comes into the file, and then one more is saved that is nearly the same, without
    /// the first. After a while that is the first one, changed. At the same moment it's another.
    #[test]
    fn who_saves_at_the_moment_a_line_comes_has_not_read_it() {
        let old = "bpm 120\ntrack bass\nC4:1 D4\n";
        let [there, file] = ["C5", "D5"].map(|last| format!("{old}G4:1 A4 B4 {last}\n"));
        let from = |came, when, aside| past(&[(old, 0), (&there, came)]).closest_at(&file, when, aside).unwrap().1;
        // nobody knows when it came
        assert_eq!(from(u64::MAX, Some(NOW + UNREAD * 2), None), old);
        assert_eq!(from(NOW, Some(NOW + UNREAD / 2), None), old);
        // (a copy that keeps its time)
        assert_eq!(from(NOW, Some(NOW - UNREAD), None), old);
        assert_eq!(from(NOW, Some(NOW + UNREAD * 2), None), there);
        // where the file stood before, nobody has read a later one
        assert_eq!(from(NOW, Some(NOW + UNREAD * 2), Some(1)), old);
    }

    /// Two change the same place at the same moment. The second one hasn't read what the first
    /// one wrote, even if they chose some of the same words. After a while they have.
    #[test]
    fn who_changes_the_same_place_at_once_has_not_read_the_new_one() {
        let old = "bpm 120\ntrack bass\nC4:1 D4\n# one\n";
        for (place, first, second) in [("C4", "E4", "G4"), ("# one", "# x y", "# x z")] {
            let [there, file] = [first, second].map(|new| old.replace(place, new));
            let from = |came, when| past(&[(old, 0), (&there, came)]).closest_at(&file, Some(when), None).unwrap().1;
            assert_eq!([from(u64::MAX, NOW), from(NOW, NOW + UNREAD / 2)], [old, old]);
            assert_eq!(from(NOW, NOW + UNREAD * 2), there);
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
                let past = past(&[(&texts[0], 0), (&texts[1], NOW), (&texts[2], NOW)]);
                let read = past.closest_at(&file, Some(NOW + seconds * UNREAD / 2), None).unwrap().1;
                assert_eq!(read, texts[2], "{seconds} s later: {file}");
            }
        }
        // (who has only the first one, and changes that, may have had it from there)
        let past = past(&[(&word[0], NOW), (&word[1], NOW), (&word[2], NOW)]);
        let read = past.closest_at(&word[1].replace("D4", "F4"), Some(NOW), None).unwrap().1;
        assert_eq!(read, word[1]);
    }

    /// Somebody changes a note in the same moment in which somebody else wishes something of it.
    /// They haven't done that wish.
    #[test]
    fn a_wish_that_has_only_just_come_is_not_done() {
        let old = "bpm 120\ntrack bass\nC4:1 D4\n";
        let (wished, file) = (old.replace("C4", "#? 1 higher\nC4"), old.replace("D4", "E4"));
        let past = past(&[(old, 0), (&wished, NOW)]);
        let from = |when| past.closest_at(&file, Some(when), None).unwrap().1;
        assert_eq!([from(NOW + UNREAD / 2), from(NOW + UNREAD * 2)], [old.to_string(), wished.clone()]);
    }

    /// Two who save in the same file are one and the same: the second has read what the first has
    /// saved, also if they go on from an older text. Who has the old file open that made way has
    /// not, unless that was saved before. What was saved in the old file since, nobody else there
    /// has read either.
    #[test]
    fn who_saves_there_has_read_what_was_saved_there() {
        let mut past = past(&[("a\n", 0), ("b\n", 5)]);
        let saved =
            |edit, when, put, aside| Text { made: Some(edit), aside, ..Text::new((2, vec![edit]), when, put) };
        past.add(saved(7, 9, 1, None), Some("c\n"));
        past.add(Text::new((9, Vec::new()), 12, 2), Some("d\n"));
        past.add(saved(9, 11, 1, Some(2)), Some("e\n"));
        let says: Vec<_> = past.texts.iter().map(|text| past.text(text.lines.as_ref().unwrap())).collect();
        assert_eq!(says, ["a\n", "b\n", "c\n", "e\n", "d\n"]);
        assert_eq!([past.before(None), past.before(Some(2)), past.before(Some(1))], [5, 4, 1]);
        assert_eq!([past.knew(0, None), past.knew(0, Some(2))], [(1, vec![7]), (1, vec![7])]);
        assert_eq!([past.knew(2, None), past.knew(4, None)], [(2, vec![7]), (9, vec![])]);
        assert_eq!([3, 2].map(|i| past.can_have_read(i, Some(10))), [Some(false), Some(true)]);
        assert_eq!(past.can_have_read(3, Some(12)), Some(true));
        assert_eq!([past.same("d\n"), past.same("x\n")], [Some(4), None]);
        assert_eq!(past.last_saved(None, 1), Some((2, 1..2)));
    }
}
