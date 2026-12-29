// What is said between those who have a song open: lines are read here, and
// written. They may come from strangers, so whatever one says about the song
// is looked up, and what isn't so is refused.

use super::page::{Chars, Edit, Old, Piece, What};
use super::{called, Refused, Song, LATER, LONGEST_LINE};
use std::collections::{BTreeMap, HashMap};

/// Nobody is reached over more than so many others: what is told in a circle
/// about somebody who has left ends there.
const FAR: u32 = 8;
/// And of more than so many nothing is told.
const CROWD: usize = 64;

fn is_name(who: &str) -> bool {
    (1..=48).contains(&who.chars().count()) && who.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c))
}

/// Does this line say an edit?
pub(super) fn is_edit(line: &str) -> bool {
    line.starts_with("edit ") || line.starts_with("back ")
}

/// FNV-1a, to tell two songs apart.
pub fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The rules that everybody puts the edits together by. Each works out alone what fits, so
/// two with different rules would end with two songs, and nobody would hear of it. Whoever
/// changes what fits, or where it goes, raises this number: then the two don't meet, and
/// both are told why.
const RULES: &str = "4";

/// `otter.k3x9/12 lark.9q2a/4`
fn numbered(mut words: Words) -> Result<BTreeMap<String, usize>, Refused> {
    let mut all = BTreeMap::new();
    while let Some(word) = words.word() {
        let (who, n) = word.rsplit_once('/').filter(|(who, _)| is_name(who)).ok_or(Refused::Unclear)?;
        all.insert(who.to_string(), n.parse().map_err(|_| Refused::Unclear)?);
    }
    Ok(all)
}

impl Song {
    /// Who I am, and what I have.
    pub(super) fn hello(&self) -> String {
        let mut hello = format!("patina {RULES} {} has", self.me);
        match self.edits.first() {
            None => hello.push_str(" nothing"),
            Some(start) => {
                hello.push_str(&format!(" {} {:016x}", start.brings.len(), hash(start.brings.as_bytes())));
                for (who, own) in self.makers.iter().filter(|(who, _)| !who.is_empty()) {
                    match own.iter().filter(|i| self.edits[**i].count < LATER).count() {
                        0 => {}
                        n => hello.push_str(&format!(" {who}/{n}")),
                    }
                }
            }
        }
        hello
    }

    /// One line from somebody.
    pub(super) fn take(&mut self, link: usize, line: &str) -> Result<(), Refused> {
        if line.len() > LONGEST_LINE {
            return Err(Refused::TooLong);
        }
        let mut words = Words(line);
        let first = words.word().unwrap_or("");
        if first == "patina" {
            return self.greet(link, words);
        }
        let Some(from) = self.links.get_mut(&link).filter(|l| l.open) else { return Err(Refused::Unclear) };
        match first {
            "ready" => from.ready = true,
            "keep" => from.keeps = Some(self.edits.len()),
            "kept" => from.kept = true,
            "shown" => self.has_shown(link, numbered(words)?),
            "unseen" => self.unseen = numbered(words)?,
            "here" => {
                let mut all = BTreeMap::new();
                while let Some(word) = words.word() {
                    let (who, over) = word.rsplit_once('/').filter(|(who, _)| is_name(who)).ok_or(Refused::Unclear)?;
                    all.insert(who.to_string(), over.parse().map_err(|_| Refused::Unclear)?);
                }
                if all.len() > CROWD {
                    return Err(Refused::TooLong);
                }
                from.beyond = all;
            }
            "bye" => drop(self.links.remove(&link)),
            "song" => {
                let text = words.quoted().ok_or(Refused::Unclear)?;
                match self.edits.first() {
                    Some(start) if start.brings != text => return Err(Refused::OtherSong),
                    Some(_) => {}
                    None => {
                        self.begin(&text)?;
                        self.tell(line, link);
                    }
                }
            }
            _ if is_edit(line) => return self.hear_edit(line, link),
            _ => return Err(Refused::Unclear),
        }
        Ok(())
    }

    /// They have shown these to whoever sits there, and all that the same makers had made before.
    fn has_shown(&mut self, link: usize, new: BTreeMap<String, usize>) {
        let Some(link) = self.links.get_mut(&link) else { return };
        for (who, n) in new {
            let seen = link.seen.entry(who).or_default();
            *seen = n.max(*seen);
        }
        let name = called(&link.who);
        let mut all = self.told.get(name).copied().unwrap_or(1);
        while self.edits.get(all).is_some_and(|edit| link.seen.get(&edit.who).is_some_and(|n| *n >= edit.n)) {
            all += 1;
        }
        self.told.insert(name.to_string(), all);
    }

    /// An edit, as somebody said it on this link.
    pub(super) fn hear_edit(&mut self, line: &str, link: usize) -> Result<(), Refused> {
        if self.edits.is_empty() {
            return Err(Refused::NoSong);
        }
        let edit = self.read(line)?;
        // (only a journal writes down an edit that has no count yet: on a link every edit has one)
        if edit.count == LATER {
            return Err(Refused::Unclear);
        }
        let own = self.makers.get(&edit.who).map_or(&[][..], Vec::as_slice);
        let known = own.get(edit.n - 1).map(|i| &self.edits[*i]);
        if known == Some(&edit) {
            return Ok(());
        }
        if edit.who == self.me {
            return Err(Refused::SameName);
        }
        if known.is_some() {
            return Err(Refused::Twice);
        }
        let before = own.last().map_or(0, |i| self.edits[*i].count);
        if edit.n > own.len() + 1 {
            return Err(Refused::Missing);
        }
        if edit.count <= before || edit.count > self.highest + 1 {
            return Err(Refused::Untrue);
        }
        self.keep(edit, line.len())?;
        self.tell(line, link);
        Ok(())
    }

    /// An edit that was written down in the order in which it came. Nobody may have heard it yet, and
    /// then a second line gives it its count.
    pub(super) fn recall(&mut self, line: &str) -> Result<usize, Refused> {
        let edit = self.read(line)?;
        let own = self.makers.get(&edit.who).map_or(&[][..], Vec::as_slice);
        let Some(i) = own.get(edit.n - 1).copied() else {
            if edit.n > own.len() + 1 {
                return Err(Refused::Missing);
            }
            self.keep(edit, line.len())?;
            return Ok(self.edits.len() - 1);
        };
        if self.edits[i].count == LATER && edit.count < LATER {
            self.order.retain(|there| *there != i);
            self.highest = self.highest.max(edit.count);
            let place = |edit: &Edit| (edit.count, edit.who.clone(), edit.n);
            let at = self.order.partition_point(|there| place(&self.edits[*there]) < place(&edit));
            self.order.insert(at, i);
            self.edits[i].count = edit.count;
        }
        Ok(i)
    }

    /// Those who made these are gone and nobody has heard of them. They get their count now.
    pub(super) fn count_all(&mut self) -> Vec<usize> {
        let from = self.order.partition_point(|i| self.edits[*i].count < LATER);
        for i in &self.order[from..] {
            self.highest += 1;
            self.edits[*i].count = self.highest;
        }
        self.order[from..].to_vec()
    }

    /// Whom I can reach without this link, and over how many.
    pub(super) fn reach(&self, without: usize) -> BTreeMap<String, u32> {
        let mut all = BTreeMap::new();
        for link in self.links.iter().filter(|(id, link)| **id != without && link.open).map(|(_, link)| link) {
            let further = link.beyond.iter().map(|(who, over)| (who, over.saturating_add(1)));
            for (who, over) in std::iter::once((&link.who, 1)).chain(further) {
                if *who != self.me && over <= FAR {
                    let known = all.entry(who.clone()).or_insert(over);
                    *known = over.min(*known);
                }
            }
        }
        all
    }

    /// If somebody came or went, say so to those who didn't see it.
    pub(super) fn tell_who_is_here(&mut self) {
        let ids: Vec<usize> = self.links.iter().filter(|(_, link)| link.open).map(|(id, _)| *id).collect();
        for id in ids {
            let mut reach = self.reach(id);
            let Some(link) = self.links.get_mut(&id) else { continue };
            reach.remove(&link.who);
            if reach != link.told && reach.len() <= CROWD {
                let names: Vec<String> = reach.iter().map(|(who, over)| format!(" {who}/{over}")).collect();
                link.lines.push(format!("here{}", names.concat()));
                link.told = reach;
            }
        }
    }

    /// They say who they are and what they have, and hear what they lack.
    fn greet(&mut self, link: usize, mut words: Words) -> Result<(), Refused> {
        if words.word() != Some(RULES) {
            return Err(Refused::OtherVersion);
        }
        if self.links.get(&link).ok_or(Refused::Unclear)?.open {
            return Ok(());
        }
        let who = words.word().filter(|who| is_name(who)).ok_or(Refused::Unclear)?;
        if who == self.me {
            return Err(Refused::SameName);
        }
        let (Some("has"), Some(size)) = (words.word(), words.word()) else { return Err(Refused::Unclear) };
        let mut lines = Vec::new();
        let mut has: HashMap<&str, usize> = HashMap::new();
        if size != "nothing" {
            let same = |start: &Edit| {
                size.parse::<usize>() == Ok(start.brings.len())
                    && words.word() == Some(format!("{:016x}", hash(start.brings.as_bytes())).as_str())
            };
            if !self.edits.first().map_or(true, same) {
                return Err(Refused::OtherSong);
            }
            while let Some(word) = words.word().filter(|_| !self.edits.is_empty()) {
                let (who, n) = word.rsplit_once('/').ok_or(Refused::Unclear)?;
                has.insert(who, n.parse().map_err(|_| Refused::Unclear)?);
            }
        } else if let Some(start) = self.edits.first() {
            lines.push(format!("song {:?}", start.brings));
        }
        for i in self.order.iter().skip(1) {
            let edit = &self.edits[*i];
            if edit.count < LATER && edit.n > has.get(&*edit.who).map_or(0, |n| *n) {
                lines.push(self.line(edit));
            }
        }
        // (what no program of theirs has shown them yet)
        let mut new: BTreeMap<&str, usize> = BTreeMap::new();
        for edit in self.told.get(called(who)).map_or(&[][..], |n| &self.edits[*n.min(&self.edits.len())..]) {
            let n = new.entry(&edit.who).or_insert(edit.n);
            *n = edit.n.min(*n);
        }
        if !new.is_empty() {
            lines.push(new.iter().fold("unseen".to_string(), |line, (who, n)| format!("{line} {who}/{n}")));
        }
        lines.push("ready".to_string());
        let link = self.links.get_mut(&link).ok_or(Refused::Unclear)?;
        link.who = who.to_string();
        link.open = true;
        link.lines.append(&mut lines);
        Ok(())
    }

    /// The edit on a line. What it says about the song has to be true.
    fn read(&self, line: &str) -> Result<Edit, Refused> {
        let mut words = Words(line);
        let mut next = || words.word().ok_or(Refused::Unclear);
        let back = next()? == "back";
        let count: u64 = next()?.parse().map_err(|_| Refused::Unclear)?;
        let (who, n) = next()?.rsplit_once('/').ok_or(Refused::Unclear)?;
        let n: usize = n.parse().map_err(|_| Refused::Unclear)?;
        if !is_name(who) || n == 0 {
            return Err(Refused::Unclear);
        }
        let asks = !back && words.0.starts_with(" asks ");
        if asks {
            words.word();
        }
        let mut brings = String::new();
        let what = if back {
            let (Some("of"), Some(name), None) = (words.word(), words.word(), words.word()) else {
                return Err(Refused::Unclear);
            };
            What::Back(self.find(name, count)?)
        } else {
            let mut pieces = Vec::new();
            while let Some(bar) = words.word() {
                let mut old = Vec::new();
                let mut word = words.word();
                if bar != "|" || pieces.last().is_some_and(|p: &Piece| matches!(p.old, Old::Between(_, None))) {
                    return Err(Refused::Unclear);
                }
                let old = if word == Some("after") {
                    let left = self.beside("top", &mut words, count)?;
                    if words.word() != Some("before") || left.is_none() && !pieces.is_empty() {
                        return Err(Refused::Unclear);
                    }
                    let right = self.beside("end", &mut words, count)?;
                    word = words.word();
                    Old::Between(left, right)
                } else {
                    loop {
                        old.push(self.chars(word, &mut words, count)?);
                        word = words.word();
                        if word != Some("+") {
                            break Old::These(old);
                        }
                        word = words.word();
                    }
                };
                let new = words.quoted().filter(|_| word == Some("=>")).ok_or(Refused::Unclear)?;
                if new.is_empty() && matches!(old, Old::Between(..)) {
                    return Err(Refused::Unclear);
                }
                let from = brings.len();
                brings.push_str(&new);
                pieces.push(Piece { old, new: from..brings.len() });
            }
            if pieces.is_empty() {
                return Err(Refused::Unclear);
            }
            What::Pieces(pieces)
        };
        Ok(Edit { count, who: who.to_string(), n, what, brings, asks })
    }

    /// `otter.k3x9/12`: an edit that came before the one with this count.
    fn find(&self, name: &str, count: u64) -> Result<usize, Refused> {
        let (who, n) = name.rsplit_once('/').ok_or(Refused::Unclear)?;
        let n = n.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or(Refused::Unclear)?;
        let own = self.makers.get(who).filter(|_| !who.is_empty());
        let i = *own.and_then(|own| own.get(n)).ok_or(Refused::Missing)?;
        // (what has no count yet comes last, in the order in which it was made)
        if self.edits[i].count < count || count == LATER { Ok(i) } else { Err(Refused::Untrue) }
    }

    /// `otter.k3x9/12@0 "E4"`, its first word already read.
    fn chars(&self, word: Option<&str>, words: &mut Words, count: u64) -> Result<Chars, Refused> {
        let (name, from) = word.and_then(|w| w.rsplit_once('@')).ok_or(Refused::Unclear)?;
        let from: usize = from.parse().map_err(|_| Refused::Unclear)?;
        let says = words.quoted().filter(|s| !s.is_empty()).ok_or(Refused::Unclear)?;
        let by = if name == "start" { 0 } else { self.find(name, count)? };
        let to = from.checked_add(says.len()).ok_or(Refused::Untrue)?;
        match self.edits[by].brings.get(from..to) {
            Some(there) if there == says => Ok(Chars { by, from, to }),
            _ => Err(Refused::Untrue),
        }
    }

    /// One character that something new stands beside, or an end of the text.
    fn beside(&self, edge: &str, words: &mut Words, count: u64) -> Result<Option<Chars>, Refused> {
        let word = words.word();
        if word == Some(edge) {
            return Ok(None);
        }
        let c = self.chars(word, words, count)?;
        let one = self.edits[c.by].brings[c.from..c.to].chars().nth(1).is_none();
        if one { Ok(Some(c)) } else { Err(Refused::Unclear) }
    }

    /// The line that says an edit.
    pub(super) fn line(&self, edit: &Edit) -> String {
        let named = |i: usize| if i == 0 { "start".to_string() } else { self.edits[i].name() };
        let quoted = |c: &Chars| format!("{}@{} {:?}", named(c.by), c.from, &self.edits[c.by].brings[c.from..c.to]);
        let beside = |c: &Option<Chars>, edge: &str| c.as_ref().map_or(edge.to_string(), quoted);
        let pieces = match &edit.what {
            What::Back(of) => return format!("back {} {} of {}", edit.count, edit.name(), named(*of)),
            What::Pieces(pieces) => pieces,
        };
        let asks = if edit.asks { " asks" } else { "" };
        let mut line = format!("edit {} {}{asks}", edit.count, edit.name());
        for piece in pieces {
            let old = match &piece.old {
                Old::These(chars) => chars.iter().map(quoted).collect::<Vec<_>>().join(" + "),
                Old::Between(l, r) => format!("after {} before {}", beside(l, "top"), beside(r, "end")),
            };
            line.push_str(&format!(" | {old} => {:?}", &edit.brings[piece.new.clone()]));
        }
        line
    }
}

/// A line, word by word.
pub(super) struct Words<'a>(pub &'a str);

impl<'a> Words<'a> {
    pub fn word(&mut self) -> Option<&'a str> {
        let rest = self.0.trim_start_matches(' ');
        let (word, rest) = rest.split_at(rest.find(' ').unwrap_or(rest.len()));
        self.0 = rest;
        (!word.is_empty()).then_some(word)
    }

    /// `"C4\n"`, as `{:?}` writes it.
    pub fn quoted(&mut self) -> Option<String> {
        let mut rest = self.0.trim_start_matches(' ').strip_prefix('"')?.chars();
        let mut text = String::new();
        loop {
            let c = match rest.next()? {
                '"' => break,
                '\\' => match rest.next()? {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '0' => '\0',
                    'u' => {
                        let (hex, after) = rest.as_str().strip_prefix('{')?.split_once('}')?;
                        rest = after.chars();
                        char::from_u32(u32::from_str_radix(hex, 16).ok()?)?
                    }
                    c @ ('"' | '\\' | '\'') => c,
                    _ => return None,
                },
                c => c,
            };
            text.push(c);
        }
        self.0 = rest.as_str();
        Some(text)
    }
}
