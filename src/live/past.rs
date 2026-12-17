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
    pub fn closest(&self, file: &str) -> Option<(Knew, String)> {
        let mut has = vec![0u32; self.lines.len()];
        for n in file.split_inclusive('\n').filter_map(|line| self.numbers.get(line)) {
            has[*n as usize] += 1;
        }
        // How long the lines are that only one of the two has
        let mut left = has.clone();
        let mut far = Vec::new();
        for (_, text) in &self.texts {
            let (mut long, mut same) = (0, 0);
            for n in text.iter().map(|n| *n as usize) {
                long += self.lines[n].len();
                if left[n] > 0 {
                    left[n] -= 1;
                    same += self.lines[n].len();
                }
            }
            text.iter().for_each(|n| left[*n as usize] = has[*n as usize]);
            far.push(long + file.len() - 2 * same);
        }
        let least = *far.iter().min()?;
        let near = || self.texts.iter().zip(&far).rev().filter(|(_, far)| **far == least).map(|(text, _)| text);
        let differs = |text: &str| words::differences(text, file).iter().map(words::size).sum::<usize>();
        // With hardly a line in common, the closest would only be the shortest
        let last = self.text(&near().next()?.1);
        let both = last.len() + file.len();
        if least * 4 > both * 3 && differs(&last) * 2 > both {
            return None;
        }
        // Words decide where whole lines don't
        near().map(|(knew, text)| (knew.clone(), self.text(text))).min_by_key(|(_, text)| differs(text))
    }
}
