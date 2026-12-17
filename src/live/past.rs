// What the file has said, to compare it with when somebody else has written it.
//
// From one save to the next nearly every line stays the same. So each line is
// kept once, and a text is the numbers of its lines: there is room for 1800
// texts as long as the longest song Patina has, and for many more of others.
// To compare them all with a file is then a matter of counting.

use super::words;
use std::collections::HashMap;

/// About so many bytes, and then the older half goes.
const MOST: usize = 1 << 24;

/// The edits a text knew: the first so many, and these.
pub(super) type Knew = (usize, Vec<usize>);

#[derive(Default)]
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

    fn text(&self, lines: &[u32]) -> String {
        lines.iter().map(|n| self.lines[*n as usize].as_str()).collect()
    }

    /// The text with the fewest changes from there to `file`, and of those the
    /// last. None: the file has another song than any of them.
    ///
    /// Lines and words are counted, however long they are: a note that somebody
    /// tried and took back may look more like the new one than the note that
    /// stands there, and who saved the new one has never seen it.
    pub fn closest(&self, file: &str) -> Option<(Knew, String)> {
        let mut has = vec![0u32; self.lines.len()];
        for n in file.split_inclusive('\n').filter_map(|line| self.numbers.get(line)) {
            has[*n as usize] += 1;
        }
        // How many lines a text shares with the file, and how long those are
        let mut left = has.clone();
        let mut shares = |text: &[u32]| {
            let (mut same, mut long) = (0, 0);
            for n in text.iter().map(|n| *n as usize) {
                if left[n] > 0 {
                    left[n] -= 1;
                    same += 1;
                    long += self.lines[n].len();
                }
            }
            text.iter().for_each(|n| left[*n as usize] = has[*n as usize]);
            (same, long)
        };
        let lines = file.split_inclusive('\n').count();
        let far: Vec<usize> = self.texts.iter().map(|(_, text)| text.len() + lines - 2 * shares(text).0).collect();
        let least = *far.iter().min()?;
        let near = || self.texts.iter().zip(&far).rev().filter(|(_, far)| **far == least).map(|(text, _)| text);
        // With hardly anything in common, the closest would only be the shortest
        let (_, last) = near().next()?;
        let (_, same) = shares(last);
        let last = self.text(last);
        let both = last.len() + file.len();
        let differs = || words::differences(&last, file).iter().map(words::size).sum::<usize>();
        if same * 8 < both && differs() * 2 > both {
            return None;
        }
        // Words decide where whole lines don't
        near().map(|(knew, text)| (knew.clone(), self.text(text))).min_by_key(|(_, text)| words::far(text, file))
    }
}
