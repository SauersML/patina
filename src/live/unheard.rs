// What somebody had not heard of when they wrote their file and their program was killed.
//
// Everybody hears the edits in an order of their own. So they may have had some that come
// later in everyone's order than others they hadn't, and then their file says what the song
// has never said. Only the text tells: if the song without somebody's last edits is as close
// to it, those hadn't come there. (Or they were changed there just now, or taken out. Then
// they stay, and what was to come instead is set aside: better that than the other way.) But
// they had read what they have changed themselves, and all that this rests on.

use super::page::Page;
use super::past::{Knew, Past};
use super::{called, Song, LATELY};

/// This goes back so many edits that they may not have heard of.
const FAR: usize = 4 * LATELY;
/// Whether they had heard of what is older is seen from one of so many.
const OLDER: usize = 8;

pub(super) struct Unheard<'a> {
    song: &'a Song,
    /// For each edit, whether they may not have heard of it.
    open: Vec<bool>,
    /// And whether it's older than this goes back to.
    early: Vec<bool>,
    /// So many of the song's `order` are, and the page after them.
    base: (usize, Page),
}

fn knows((version, also): &Knew, edit: usize) -> bool {
    edit < *version || also.binary_search(&edit).is_ok()
}

impl<'a> Unheard<'a> {
    /// By somebody called this. There is a song.
    pub fn by(song: &'a Song, name: &str) -> Self {
        let edits = &song.edits;
        let mut read = vec![false; edits.len()];
        for (i, edit) in edits.iter().enumerate().rev() {
            // (what I have made of another file of theirs may be newer than this one)
            read[i] |= called(&edit.who) == name && edit.who != song.me;
            if read[i] {
                let before = song.makers[&edit.who][..edit.n - 1].last().copied();
                before.into_iter().chain(edit.rests_on()).for_each(|before| read[before] = true);
            }
        }
        // (what was only asked does nothing in the song, so nobody can miss it)
        let is_open = |i: usize| i > 0 && !read[i] && !edits[i].asks && called(&edits[i].who) != name;
        let open: Vec<bool> = (0..edits.len()).map(is_open).collect();
        let far = song.order.iter().enumerate().rev().filter(|(_, i)| open[**i]).nth(FAR - 1);
        let first = far.map_or(1, |(at, _)| at);
        let (done, mut page) = if song.early.0 <= first { song.early.clone() } else { (0, Page::default()) };
        song.order[done..first].iter().for_each(|i| page.apply(*i, edits));
        let mut early = vec![false; edits.len()];
        song.order[..first].iter().for_each(|i| early[*i] = true);
        Self { song, open, early, base: (first, page) }
    }

    fn page(&self, knew: &Knew) -> Page {
        self.song.page_from(&self.base, |i| knows(knew, i), |_| true)
    }

    fn says(&self, knew: &Knew) -> String {
        self.page(knew).text(&self.song.edits)
    }

    /// What they knew, without these. (Nor what was only asked: if that came last, it would
    /// look as if the file said it.)
    fn without(&self, knew: &Knew, these: &[usize]) -> Knew {
        let version = these.iter().fold(knew.0, |first, i| first.min(*i));
        let stays = |i: &usize| knows(knew, *i) && !these.contains(i) && !self.song.edits[*i].asks;
        (version, (version..self.song.version()).filter(stays).collect())
    }

    /// The same texts, and those without what they hadn't heard of, each closer to the file
    /// than the one before, or as close.
    pub fn less(&self, mut past: Past, file: &str) -> Past {
        for _ in 0..LATELY {
            let Some((best, text)) = past.closest(file).filter(|(_, text)| text != file) else { break };
            let (mut all, page) = (Past::default(), self.page(&best));
            all.add(best.clone(), &text);
            for own in self.song.makers.values() {
                let is_late = |i: &usize| self.open[*i] && !self.early[*i] && knows(&best, *i);
                let own: Vec<usize> = own.iter().copied().filter(is_late).collect();
                // (of several that are as close it takes the last, which has the fewest edits)
                for n in (0..own.len()).rev() {
                    let less = self.without(&best, &own[n..]);
                    let next = self.page(&less);
                    let without = next.text(&self.song.edits);
                    // (what was set aside goes too: if two have taken the same line out, it
                    // only stands again without both)
                    if without != text || next.is_like(&page) {
                        all.add(less, &without);
                    }
                }
            }
            match all.closest(file).filter(|(knew, _)| *knew != best) {
                Some((knew, text)) => past.add(knew, &text),
                None => break,
            }
        }
        past
    }

    /// Had they heard of all that is older than this goes back to? They had, if the file
    /// shows something later by the same one. And if it lacks nothing of theirs, something
    /// later by anybody will do.
    pub fn is_sure(&self, past: &Past, file: &str) -> bool {
        let Some((knew, text)) = past.closest(file) else { return false };
        let is_open = |i: &usize| self.open[*i];
        let own = self.song.makers.values().map(|own| own.iter().copied().filter(is_open));
        let own: Vec<(Vec<usize>, Vec<usize>)> = own.map(|own| own.partition(|i| self.early[*i])).collect();
        if text == file || own.iter().all(|(older, _)| older.is_empty()) {
            return true;
        }
        let shows = |(_, later): &(Vec<usize>, Vec<usize>)| {
            let there: Vec<usize> = later.iter().copied().filter(|i| knows(&knew, *i)).collect();
            !there.is_empty() && self.says(&self.without(&knew, &there)) != text
        };
        let shown: Vec<bool> = own.iter().map(shows).collect();
        own.iter().zip(&shown).all(|((older, later), is_shown)| {
            let more = (knew.0..self.song.version()).filter(|i| knows(&knew, *i) || later.contains(i));
            let is_whole = self.says(&(knew.0, more.collect())) == text;
            let is_later = *is_shown || is_whole && shown.contains(&true);
            older.is_empty() || is_later || self.had_heard(older, (&knew, &text), file)
        })
    }

    /// Would the file be further from this text without the last of these that shows there?
    fn had_heard(&self, older: &[usize], (knew, text): (&Knew, &str), file: &str) -> bool {
        let mut less = knew.clone();
        for i in older.iter().rev().take(OLDER) {
            less = self.without(&less, &[*i]);
            let without = self.says(&less);
            if without != text {
                // (of two that are as close it takes the last)
                let mut both = Past::default();
                both.add(knew.clone(), text);
                both.add(less, &without);
                return both.closest(file).is_some_and(|(closest, _)| closest == *knew);
            }
        }
        // (nothing of theirs is in the song any more)
        older.len() <= OLDER
    }
}
