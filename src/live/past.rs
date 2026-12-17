// What the file has said, to compare it with when somebody else has written it.
//
// From one save to the next nearly every line stays the same. So each line is
// kept once, and a text is the numbers of its lines: there is room for 1800
// texts as long as the longest song Patina has, and for many more of others.
// To compare them all with a file is then a matter of counting.

use super::lines::hash;
use super::{wish, words};
use std::collections::HashMap;

/// About so many bytes, and then the older half goes.
const MOST: usize = 1 << 24;

/// The edits a text knew: the first so many, and these.
pub(super) type Knew = (usize, Vec<usize>);

pub(super) fn knows((version, also): &Knew, edit: usize) -> bool {
    edit < *version || also.binary_search(&edit).is_ok()
}

/// The same edits but this one.
pub(super) fn without((version, also): &Knew, edit: usize) -> Knew {
    let first = edit.min(*version);
    (first, (first..*version).chain(also.iter().copied()).filter(|i| *i != edit).collect())
}

#[derive(Clone, Default)]
pub(super) struct Past {
    lines: Vec<String>,
    numbers: HashMap<String, u32>,
    texts: Vec<(Knew, Vec<u32>)>,
    bytes: usize,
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
            for (knew, text) in &old.texts[old.texts.len().div_ceil(2)..] {
                self.add(knew.clone(), &old.text(text));
            }
        }
    }

    /// All of them, the oldest first.
    pub fn all(&self) -> impl Iterator<Item = (Knew, String)> + '_ {
        self.texts.iter().map(move |(knew, text)| (knew.clone(), self.text(text)))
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

    pub fn has(&self, stood: u64) -> bool {
        self.texts.iter().any(|(_, text)| hash(self.text(text).as_bytes()) == stood)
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
        self.closest_before(file, usize::MAX)
    }

    /// The same, but what the song has said from this version on is too new to have been
    /// read. If it's no closer than an older text, it was that one, and if all of them are
    /// too new, the oldest: then nothing is taken out that wasn't seen.
    pub fn closest_before(&self, file: &str, new: usize) -> Option<(Knew, String)> {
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
            return None;
        }
        let near = self.texts.iter().zip(&far).filter(|(_, far)| **far == least).map(|(text, _)| text);
        let (new, read): (Vec<_>, Vec<_>) = near.partition(|((version, _), _)| *version >= new);
        let near = read.into_iter().rev().chain(new);
        let differs = |text: &str| words::apart(text, file);
        // Words decide where whole lines don't
        let near = near.map(|(knew, text)| (knew.clone(), self.text(text))).min_by_key(|(_, text)| differs(text))?;
        // Who does a wish takes its line out, and then the file looks like a copy from
        // before it was said. It is none if it has done what it lacks, and is as close
        let nearest = differs(&near.1);
        let done = self.texts.iter().zip(far.iter().zip(&wished)).rev();
        let done = done.filter(|(_, (far, wished))| **wished > 0 && **far - **wished <= least);
        let mut done = done.map(|((knew, text), _)| (knew.clone(), self.text(text)));
        let is_done = |text: &str| wish::done(text, file).is_some_and(|rest| differs(&rest) <= nearest);
        Some(done.find(|(_, text)| is_done(text)).unwrap_or(near))
    }
}
