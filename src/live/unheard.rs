// What somebody had not heard of when they wrote their file and their program was killed.
//
// Everybody hears the edits in an order of their own. So they may have had some that come
// later in everyone's order than others they hadn't, and then their file says what the song
// has never said. Only the text tells: if the song without somebody's last edits is as close
// to it, those hadn't come there. (Or they were changed there just now, or taken out. Then
// they stay, and what was to come instead is set aside: better that than the other way.) But
// they had read what they have changed themselves, and all that this rests on.
//
// If it's in their file, that is. A program hears its owner's save, tells the others, and only
// then writes the song down again. If it's killed in between, the file is older than that save,
// or it was saved once more from an older text. So their own last edits aren't sure either, and
// if the file is closer without one of them, nobody has taken it out.
//
// Two may change the same place and choose some of the same words for it. So words alone don't
// tell that somebody had read the other's, unless all of those are still there (`surely`).
//
// The song's own file is nobody's. It may have lain on another computer since last week, and
// what was saved in a file like it here never came there. So nothing in it was read for sure.
// And if it's older than the last edits, the whole song is gone through from its beginning.

use super::page::{Fate, Page};
use super::past::{Knew, Past};
use super::{called, hash, lines_beyond, words, Song, LATELY};
use std::collections::{HashMap, HashSet};

/// This goes back so many edits that they may not have heard of.
const FAR: usize = 4 * LATELY;
/// Whether they had heard of what is older is seen from one of so many.
const OLDER: usize = 8;
/// So many of their own last edits may not be in the file that they left.
const OWN: usize = 8;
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
    /// Whoever is called this may have saved something without what they had saved before it.
    apart: Option<&'a str>,
}

fn knows((version, also): &Knew, edit: usize) -> bool {
    edit < *version || also.binary_search(&edit).is_ok()
}

/// Whoever has heard of this edit had heard of these: what its maker did before it, and what
/// it changes or stands beside. (Not the first of these if its maker's are `apart`.)
fn needs(song: &Song, i: usize, apart: Option<&str>) -> Vec<usize> {
    let edit = &song.edits[i];
    let before = song.makers[&edit.who][..edit.n - 1].last().copied();
    let before = before.filter(|_| apart != Some(called(&edit.who)));
    before.into_iter().chain(edit.rests_on()).collect()
}

/// Is the file closer to the first of these than to the other? Not if it's as close to both.
fn is_closer(file: &str, (knew, text): (&Knew, &str), (other, instead): (&Knew, &str)) -> bool {
    // (of two that are as close it takes the last)
    let mut both = Past::default();
    both.add(knew.clone(), text);
    both.add(other.clone(), instead);
    both.closest(file).is_some_and(|(closest, _)| closest == *knew)
}

impl<'a> Unheard<'a> {
    /// By somebody called this. All that they have changed themselves was in their file, or
    /// perhaps not the last of it. There is a song.
    pub fn by(song: &'a Song, name: &'a str, had_all: bool) -> Self {
        let edits = &song.edits;
        let apart = (!had_all).then_some(name);
        let is_own = |i: usize| called(&edits[i].who) == name;
        // (what I have made of another file of theirs may be newer than this one)
        let was_theirs = |i: &usize| is_own(*i) && edits[*i].who != song.me;
        let mut unsure = vec![false; edits.len()];
        let last = (0..edits.len()).rev().filter(was_theirs).take(if had_all { 0 } else { OWN });
        last.for_each(|i| unsure[i] = true);
        let mut read = vec![false; edits.len()];
        for i in (0..edits.len()).rev() {
            read[i] |= was_theirs(&i) && !unsure[i];
            if read[i] {
                needs(song, i, apart).into_iter().for_each(|before| read[before] = true);
            }
        }
        Self::new(song, |i| !read[i] && (unsure[i] || !is_own(i)), apart, apart)
    }

    /// By whoever wrote the song's file, if that knew no more than these. (What was saved in
    /// this file itself is there for sure, if it's the same one.)
    fn in_the_file(song: &'a Song, (version, also): &Knew) -> Self {
        Self::new(song, |i| i < *version || also.binary_search(&i).is_ok(), Some(called(&song.me)), None)
    }

    fn new(
        song: &'a Song,
        is_unsure: impl Fn(usize) -> bool,
        stays: Option<&'a str>,
        apart: Option<&'a str>,
    ) -> Self {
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
        Self { song, open, early, base: (first, page), stays, apart }
    }

    fn page(&self, knew: &Knew) -> Page {
        self.song.page_from(&self.base, |i| knows(knew, i), |_| true)
    }

    fn says(&self, knew: &Knew) -> String {
        self.page(knew).text(&self.song.edits)
    }

    /// What they knew, without these and all that needs them. (Nor what was only asked: if that
    /// came last, it would look as if the file said it.)
    fn without(&self, knew: &Knew, these: &[usize]) -> Knew {
        let version = these.iter().fold(knew.0, |first, i| first.min(*i));
        let mut gone = vec![false; self.song.edits.len()];
        these.iter().for_each(|i| gone[*i] = true);
        for i in version..gone.len() {
            gone[i] |= needs(self.song, i, self.apart).iter().any(|before| gone[*before]);
        }
        let stays = |i: &usize| knows(knew, *i) && !gone[*i] && !self.song.edits[*i].asks;
        (version, (version..gone.len()).filter(stays).collect())
    }

    /// What they knew, and these with all that they need.
    fn with(&self, knew: &Knew, these: &[usize]) -> Knew {
        let mut there: Vec<bool> = (0..self.song.edits.len()).map(|i| knows(knew, i)).collect();
        let mut more = these.to_vec();
        while let Some(i) = more.pop() {
            if !there[i] {
                there[i] = true;
                more.extend(needs(self.song, i, self.apart));
            }
        }
        let is_there = |i: &usize| there[*i] && !self.song.edits[*i].asks;
        (knew.0, (knew.0..there.len()).filter(is_there).collect())
    }

    /// The same with one more, and with what others in the `whole` have changed of that since,
    /// where the text is closer then. (What that one needs may have been taken out again.)
    fn with_since(&self, knew: &Knew, this: usize, whole: &Knew, file: &str) -> (Knew, String) {
        let mut more = self.with(knew, &[this]);
        let mut text = self.says(&more);
        for i in (knew.0..self.song.edits.len()).filter(|i| knows(whole, *i)) {
            let came = |i: usize| knows(&more, i) && !knows(knew, i);
            if knows(&more, i) || !self.song.edits[i].rests_on().into_iter().any(came) {
                continue;
            }
            let next = self.with(&more, &[i]);
            let with = self.says(&next);
            if is_closer(file, (&next, &with), (&more, &text)) {
                (more, text) = (next, with);
            }
        }
        (more, text)
    }

    /// The same texts, and those without what they hadn't heard of, each closer to the file
    /// than the one before, or as close.
    pub fn less(&self, mut past: Past, file: &str) -> Past {
        let mut first = None;
        for _ in 0..LATELY {
            let Some((best, text)) = past.closest(file).filter(|(_, text)| text != file) else { break };
            // (of several that are as close it takes the last, which has the fewest edits)
            let (mut all, mut seen) = (Past::default(), HashSet::from([hash(text.as_bytes())]));
            let stays = |who: &str| self.stays == Some(called(who));
            self.try_without((&mut all, &mut seen), &best, stays);
            all.add(best.clone(), &text);
            self.try_without((&mut all, &mut seen), &best, |who| !stays(who));
            let whole = first.get_or_insert_with(|| best.clone());
            let other = |all: &Past| all.closest(file).filter(|(knew, _)| *knew != best);
            let next = other(&all).or_else(|| {
                let mut all = Past::default();
                self.try_with(&mut all, (&best, whole), file);
                all.add(best.clone(), &text);
                other(&all)
            });
            match next {
                Some((knew, text)) => past.add(knew, &text),
                None => break,
            }
        }
        past
    }

    /// The same texts. But if the closest has something they may not have heard of, and the file
    /// says that otherwise, only whole lines can tell that it was read, or something of their own
    /// that rests on it. If they don't, this is only the text without it. (What is added beside
    /// it leaves it as it is.)
    pub fn surely(&self, mut past: Past, file: &str) -> Past {
        // (how many of its lines the file hasn't got, and how many the file has beyond it)
        let beyond = |text: &str| (lines_beyond(text, file).len(), lines_beyond(file, text).len());
        let is_as_close = |before: &str, text: &str| {
            let ((less, more), (now_less, now_more)) = (beyond(before), beyond(text));
            more <= now_more && less + more <= now_less + now_more
        };
        for _ in 0..LATELY {
            let Some((knew, text)) = past.closest(file).filter(|(_, text)| text != file) else { break };
            let without = |i: usize| {
                let less = self.without(&knew, &[i]);
                let text = self.says(&less);
                (less, text)
            };
            let is_read = |less: &Knew| self.own_that_went(&knew, less).any(|i| self.shows(&knew, &text, i, file));
            let mut before = self.said_otherwise(&knew, &text, file).into_iter().rev().map(without);
            let unread = |(less, before): &(Knew, String)| is_as_close(before, &text) && !is_read(less);
            let Some((less, before)) = before.find(unread) else { break };
            past = Past::default();
            past.add(less, &before);
        }
        past
    }

    /// Their own edits that went with something else.
    fn own_that_went<'b>(&'b self, knew: &'b Knew, less: &'b Knew) -> impl Iterator<Item = usize> + 'b {
        let edits = &self.song.edits;
        let is_own = move |i: &usize| self.stays == Some(called(&edits[*i].who));
        (less.0..edits.len()).filter(move |i| knows(knew, *i) && !knows(less, *i)).filter(is_own)
    }

    /// Would the file be further from this text without that edit?
    fn shows(&self, knew: &Knew, text: &str, edit: usize, file: &str) -> bool {
        let less = self.without(knew, &[edit]);
        let without = self.says(&less);
        without != text && is_closer(file, (knew, text), (&less, &without))
    }

    /// Those that they may not have heard of and that brought a word here which the file hasn't
    /// got there, or has otherwise.
    fn said_otherwise(&self, knew: &Knew, text: &str, file: &str) -> Vec<usize> {
        let page = self.page(knew);
        let stays = |i: usize| self.stays == Some(called(&self.song.edits[i].who));
        let changed = words::changed(text, file).into_iter().flat_map(|range| page.standing(range));
        let mut all: Vec<usize> = changed.map(|(_, chars)| chars.by).collect();
        all.retain(|i| self.open[*i] && !self.early[*i] && !stays(*i));
        all.sort();
        all.dedup();
        all
    }

    /// Those of a maker's own edits that they may not have heard of, as far as this goes back.
    fn late(&self, own: &[usize], knew: &Knew) -> Vec<usize> {
        own.iter().copied().filter(|i| self.open[*i] && !self.early[*i] && knows(knew, *i)).collect()
    }

    /// What was set aside before and is in the song now, and all that the same ones did later.
    fn came_instead(&self, knew: &Knew, before: &Page, now: &Page) -> Vec<usize> {
        let is_in = |page: &Page, i: usize| matches!(page.fate.get(i), Some(Some(Fate::Stands { .. })));
        let mut all = Vec::new();
        for own in self.song.makers.values() {
            let own = self.late(own, knew);
            let first = own.iter().position(|i| !is_in(before, *i) && is_in(now, *i));
            all.extend_from_slice(&own[first.unwrap_or(own.len())..]);
        }
        all
    }

    /// Add this text with the first edits of each maker that have gone from the whole: the first
    /// one, two and so on. (Without all that lark did, what wren has changed there is gone too,
    /// and that may be as close as without wren's alone. So some of lark's come in again.)
    fn try_with(&self, all: &mut Past, (knew, whole): (&Knew, &Knew), file: &str) {
        for own in self.song.makers.values() {
            let own: Vec<usize> = self.late(own, whole).into_iter().filter(|i| !knows(knew, *i)).collect();
            let mut more = knew.clone();
            for this in own {
                let (next, text) = self.with_since(&more, this, whole, file);
                all.add(next.clone(), &text);
                more = next;
            }
        }
    }

    /// Add this text without the last edits of each of these makers: the last one, two and so on.
    /// And without each of those that are `apart`.
    /// (Without a line that somebody else has taken out since, the song says the same. But they
    /// may have had it, so of those the first counts, which has the most edits.)
    fn try_without(
        &self,
        (all, seen): (&mut Past, &mut HashSet<u64>),
        knew: &Knew,
        is_one: impl Fn(&str) -> bool,
    ) {
        let page = self.page(knew);
        for (_, own) in self.song.makers.iter().filter(|(who, _)| is_one(who)) {
            let own = self.late(own, knew);
            let alone = own.iter().filter(|i| self.apart == Some(called(&self.song.edits[**i].who)));
            for these in (0..own.len()).rev().map(|n| &own[n..]).chain(alone.map(std::slice::from_ref)) {
                let mut less = self.without(knew, these);
                loop {
                    let next = self.page(&less);
                    let without = next.text(&self.song.edits);
                    if seen.insert(hash(without.as_bytes())) {
                        all.add(less.clone(), &without);
                    }
                    // (if two have taken the same line out, it's only there without both)
                    let instead = self.came_instead(&less, &page, &next);
                    if instead.is_empty() {
                        break;
                    }
                    less = self.without(&less, &instead);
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
            let is_whole = later.iter().all(|i| knows(&knew, *i));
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
                return is_closer(file, (knew, text), (&less, &without));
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
        let past = unheard.surely(unheard.less(past, file), file);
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
