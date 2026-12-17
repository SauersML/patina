// What somebody had not heard of when they wrote their file and their program was killed.
//
// Everybody hears the edits in an order of their own. So they may have had some that come
// later in everyone's order than others they hadn't, and then their file says what the song
// has never said. Only the text tells: if the song without somebody's last edits is as close
// to it, those hadn't come there. (Or they were changed there just now, or taken out. Then
// they stay, and what was to come instead is set aside: better that than the other way.) But
// they had read what they have changed themselves, and all that this rests on.
//
// The song's own file is nobody's. It may have lain on another computer since last week, and
// what was saved in a file like it here never came there. So nothing in it was read for sure.
// And if it's older than the last edits, the whole song is gone through from its beginning.

use super::page::Page;
use super::past::{Knew, Past};
use super::{called, lines_beyond, Song, LATELY};
use std::collections::HashMap;

/// This goes back so many edits that they may not have heard of.
const FAR: usize = 4 * LATELY;
/// Whether they had heard of what is older is seen from one of so many.
const OLDER: usize = 8;
/// An old file is compared with so many versions of the song, and then with all around the
/// closest.
const LOOKS: usize = 256;

pub(super) struct Unheard<'a> {
    song: &'a Song,
    /// For each edit, whether they may not have heard of it.
    open: Vec<bool>,
    /// And whether it's older than this goes back to.
    early: Vec<bool>,
    /// So many of the song's `order` are, and the page after them.
    base: (usize, Page),
    /// The edits of whoever is called this only go if the text is closer without them.
    stays: Option<&'a str>,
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
        let is_known = |i: usize| read[i] || called(&edits[i].who) == name;
        Self::new(song, |i| !is_known(i), None)
    }

    /// By whoever wrote the song's file, if that knew no more than these. (What was saved in
    /// this file itself is there for sure, if it's the same one.)
    fn in_the_file(song: &'a Song, (version, also): &Knew) -> Self {
        Self::new(song, |i| i < *version || also.binary_search(&i).is_ok(), Some(called(&song.me)))
    }

    fn new(song: &'a Song, is_unsure: impl Fn(usize) -> bool, stays: Option<&'a str>) -> Self {
        let edits = &song.edits;
        // (what was only asked does nothing in the song, so nobody can miss it)
        let is_open = |i: usize| i > 0 && is_unsure(i) && !edits[i].asks;
        let open: Vec<bool> = (0..edits.len()).map(is_open).collect();
        let far = song.order.iter().enumerate().rev().filter(|(_, i)| open[**i]).nth(FAR - 1);
        let first = far.map_or(1, |(at, _)| at);
        let (done, mut page) = if song.early.0 <= first { song.early.clone() } else { (0, Page::default()) };
        song.order[done..first].iter().for_each(|i| page.apply(*i, edits));
        let mut early = vec![false; edits.len()];
        song.order[..first].iter().for_each(|i| early[*i] = true);
        Self { song, open, early, base: (first, page), stays }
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
            // (of several that are as close it takes the last, which has the fewest edits)
            let mut all = Past::default();
            let stays = |who: &str| self.stays == Some(called(who));
            self.try_without(&mut all, (&best, &text), stays);
            all.add(best.clone(), &text);
            self.try_without(&mut all, (&best, &text), |who| !stays(who));
            match all.closest(file).filter(|(knew, _)| *knew != best) {
                Some((knew, text)) => past.add(knew, &text),
                None => break,
            }
        }
        past
    }

    /// Add this text without the last edits of each of these makers: the last one, two and so on.
    fn try_without(&self, all: &mut Past, (knew, text): (&Knew, &str), is_one: impl Fn(&str) -> bool) {
        let page = self.page(knew);
        for (_, own) in self.song.makers.iter().filter(|(who, _)| is_one(who)) {
            let is_late = |i: &usize| self.open[*i] && !self.early[*i] && knows(knew, *i);
            let own: Vec<usize> = own.iter().copied().filter(is_late).collect();
            for n in (0..own.len()).rev() {
                let less = self.without(knew, &own[n..]);
                let next = self.page(&less);
                let without = next.text(&self.song.edits);
                // (what was set aside goes too: if two have taken the same line out, it only
                // stands again without both)
                if without != text || next.is_like(&page) {
                    all.add(less, &without);
                }
            }
        }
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

/// The text from which somebody has made what the song's file says, as the closest in here, and
/// whether that is sure.
pub(super) fn read_in_the_file(song: &Song, file: &str) -> (Past, bool) {
    let look = |knew: Knew| {
        let unheard = Unheard::in_the_file(song, &knew);
        let (mut past, text) = (Past::default(), unheard.says(&knew));
        past.add(knew, &text);
        let past = unheard.less(past, file);
        let is_sure = unheard.is_sure(&past, file);
        (past, is_sure)
    };
    let (past, is_sure) = look((song.version(), Vec::new()));
    if is_sure {
        return (past, true);
    }
    let (past, is_sure) = look(closest_of_all(song, file));
    // (if it has a line that came later, it knew more than that. Then nobody can tell what)
    let knew_more = |text: &str| {
        let since = lines_beyond(&song.text, text);
        lines_beyond(file, text).iter().any(|(_, line)| since.iter().any(|(_, later)| later == line))
    };
    let is_it = is_sure && past.closest(file).is_some_and(|(_, text)| !knew_more(&text));
    (past, is_it)
}

/// What the song knew when it was closest to this text, going by whole lines. If that was
/// several times, the first.
fn closest_of_all(song: &Song, file: &str) -> Knew {
    let (mut numbers, mut has) = (HashMap::new(), Vec::new());
    for line in file.split_inclusive('\n') {
        let n = *numbers.entry(line).or_insert(has.len());
        has.resize(has.len().max(n + 1), 0usize);
        has[n] += 1;
    }
    let long = file.split_inclusive('\n').count();
    let far = |page: &Page| {
        let (mut left, mut far) = (has.clone(), long);
        for line in page.text(&song.edits).split_inclusive('\n') {
            match numbers.get(line).filter(|n| left[**n] > 0) {
                Some(n) => (left[*n], far) = (left[*n] - 1, far - 1),
                None => far += 1,
            }
        }
        far
    };
    let look = |from: usize, to: usize, step: usize| {
        let (mut page, mut best) = (Page::default(), (usize::MAX, 0));
        for (n, i) in song.order[..to].iter().enumerate() {
            page.apply(*i, &song.edits);
            // (one that says just this isn't missed: it's as long)
            if n >= from && ((n - from) % step == 0 || page.size() == file.len()) {
                best = best.min((far(&page), n + 1));
            }
        }
        best
    };
    let all = song.order.len();
    let step = all.div_ceil(LOOKS);
    let (least, mut count) = look(0, all, step);
    if least > 0 && step > 1 {
        (_, count) = look(count.saturating_sub(step), all.min(count + step), 1);
    }
    let mut knew = vec![false; song.edits.len()];
    song.order[..count].iter().for_each(|i| knew[*i] = true);
    let version = knew.iter().take_while(|knew| **knew).count();
    (version, (version..knew.len()).filter(|i| knew[*i]).collect())
}
