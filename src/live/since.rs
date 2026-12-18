// What an old copy has taken out of a song since everybody left it.
//
// Somebody has x.song open in an editor, with something they haven't saved. Lark comes,
// turns a D4 into an E4, puts a line in and leaves. Then the editor saves: the D4 is back
// and the line is gone. While Patina runs it knows from which text of the file somebody has
// written, and what came later stays (past.rs). Now nobody is there. So whoever leaves last
// writes down all that the file has said, in the folder for such things (shelf.rs). Whoever
// comes next looks by the same rule for the text that a save was written from. If it isn't
// the last one, they hear what is missing of all that came after it, at once or when
// somebody saves that later. It may be meant: from the file nobody can tell. So nothing is
// put back. And if somebody has gone on from the last text, nothing is said, whatever they
// took out.

use super::{called, house::is_somebody, lines::hash, past::Past, wish::is_wish, words::turned, Song};
use crate::shelf::Shelf;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// So many lines are said.
const MOST: usize = 3;
/// So many texts are kept: the first, and then the last ones.
const TEXTS: usize = 500;

/// What the last ones have left behind.
pub(super) struct Left {
    /// All that the file has said, and what it says now.
    past: Past,
    now: String,
    /// Which lines of that are new, by their number, and who wrote them.
    by: BTreeMap<usize, String>,
}

fn note(song: &Path) -> Option<PathBuf> {
    let song = std::fs::canonicalize(song).ok()?;
    Some(Shelf::open()?.note(hash(song.to_string_lossy().as_bytes())))
}

/// The last one leaves. `before`: what those before had left, if no old copy has come since.
pub(super) fn leave(path: &Path, song: &Song, before: Option<Left>) {
    let (Some(note), left) = (note(path), Left::of(song, before)) else { return };
    let _ = if left.by.is_empty() { std::fs::remove_file(note) } else { std::fs::write(note, left.note()) };
}

/// The first one comes, and has from here on what the last ones have written down.
pub(super) fn come(song: &Path) -> Option<Left> {
    let note = note(song)?;
    let left = Left::read(&std::fs::read_to_string(&note).ok()?);
    let _ = std::fs::remove_file(note);
    left
}

fn count(text: &str, line: &str) -> usize {
    text.lines().filter(|other| *other == line).count()
}

/// With a line break at the end.
fn whole(text: &str) -> String {
    let end = if text.ends_with('\n') { "" } else { "\n" };
    format!("{text}{end}")
}

impl Left {
    fn of(song: &Song, before: Option<Left>) -> Self {
        let began = std::iter::once(song.began().to_string());
        let texts = began.chain(song.past.all().map(|(_, text, _)| text)).chain([song.text().to_string()]);
        Self::new(before, texts, &song.written())
    }

    fn new(before: Option<Left>, texts: impl Iterator<Item = String>, written: &[(Range<usize>, String)]) -> Self {
        let old = before.iter().flat_map(|left| left.past.all()).map(|(_, text, _)| text);
        let mut all: Vec<String> = old.chain(texts.map(|text| whole(&text))).collect();
        all.dedup();
        if all.len() > TEXTS {
            all.drain(1..all.len() - TEXTS);
        }
        let now = all.last().cloned().unwrap_or_default();
        let theirs = before.iter().flat_map(|left| left.by.iter().map(|(n, who)| (left.now.lines().nth(*n), who)));
        let theirs: HashMap<Option<&str>, &String> = theirs.collect();
        let (mut by, mut at) = (BTreeMap::new(), 0);
        for (n, line) in now.lines().enumerate() {
            let here = at..at + line.len();
            at = now[here.end..].find('\n').map_or(now.len(), |end| here.end + end + 1);
            let is_here = |(range, who): &&(Range<usize>, String)| {
                range.start < here.end && here.start < range.end && is_somebody(who)
            };
            let who = written.iter().find(is_here).map(|(_, who)| called(who));
            let who = who.or_else(|| theirs.get(&Some(line)).map(|who| who.as_str()));
            // (a wish that is gone has been done)
            let is_one = !line.trim().is_empty() && !is_wish(line);
            if let Some(who) = who.filter(|_| is_one && count(&now, line) > count(&all[0], line)) {
                by.insert(n, who.to_string());
            }
        }
        let mut past = Past::default();
        all.iter().for_each(|text| Self::add(&mut past, text));
        Self { past, now, by }
    }

    /// (Whoever saves when everybody has left has had time to read any of them)
    fn add(past: &mut Past, text: &str) {
        let n = past.last().map_or(1, |(n, _)| n + 1);
        past.add((n, Vec::new()), text);
        past.came(SystemTime::UNIX_EPOCH);
    }

    /// How many lines there are, each of them once, then each text as the numbers of its
    /// lines, and after an empty line who wrote which one of the last text.
    fn note(&self) -> String {
        let all: Vec<String> = self.past.all().map(|(_, text, _)| text).collect();
        let (mut numbers, mut lines, mut texts) = (HashMap::new(), String::new(), String::new());
        for text in &all {
            for (i, line) in text.split_terminator('\n').enumerate() {
                let next = numbers.len();
                let n = *numbers.entry(line).or_insert(next);
                if n == next {
                    lines += &format!("{line}\n");
                }
                texts += &format!("{}{n}", if i > 0 { " " } else { "" });
            }
            texts.push('\n');
        }
        let by: String = self.by.iter().map(|(n, who)| format!("{n} {who}\n")).collect();
        format!("{}\n{lines}{texts}\n{by}", numbers.len())
    }

    fn read(note: &str) -> Option<Self> {
        let mut rest = note.split('\n');
        let many = rest.next()?.parse().ok()?;
        let lines: Vec<&str> = rest.by_ref().take(many).collect();
        let (mut past, mut now) = (Past::default(), String::new());
        for text in rest.by_ref().take_while(|text| !text.is_empty()) {
            let line = |n: &str| Some(format!("{}\n", lines.get(n.parse::<usize>().ok()?)?));
            now = text.split(' ').map(line).collect::<Option<String>>()?;
            Self::add(&mut past, &now);
        }
        let by = |one: &str| one.split_once(' ').and_then(|(n, who)| Some((n.parse().ok()?, who.to_string())));
        let by = rest.filter_map(by).collect();
        (!now.is_empty()).then_some(Self { past, now, by })
    }

    /// What an old copy has undone of that, now that the song says `text` and said `before`.
    pub fn undone(&self, song: &Path, before: &str, text: &str) -> Option<String> {
        Some(format!("{} {}", song.file_name()?.to_string_lossy(), self.gone(before, text)?))
    }

    fn gone(&self, before: &str, text: &str) -> Option<String> {
        let any = SystemTime::UNIX_EPOCH + Duration::from_secs(3600);
        let (knew, read) = self.past.closest_at(&whole(text), Some(any))?;
        if self.past.last() == Some(&knew) {
            return None;
        }
        let turned = turned(&read, &self.now);
        let (mut all, mut told, mut at) = (Vec::new(), HashMap::new(), 0);
        for (n, line) in self.now.split_inclusive('\n').enumerate() {
            let (from, line) = (at, line.trim_end_matches(['\n', '\r']));
            at = from + self.now[from..].find('\n').map_or(0, |end| end + 1);
            let Some(who) = self.by.get(&n) else { continue };
            let (has, had) = (count(text, line), count(&self.now, line));
            // (they had read it, or it was gone before)
            if has >= had || count(&read, line) >= had || !before.is_empty() && count(before, line) <= has {
                continue;
            }
            let told: &mut usize = told.entry(line).or_default();
            if *told == had - has {
                continue;
            }
            *told += 1;
            let was = turned.iter().find(|(_, was, at, _)| *at == from && !was.trim().is_empty());
            let again = was.and_then(|(n, was, ..)| {
                // As many like it stood above it, unless some of those are gone
                let like: Vec<usize> =
                    (1..).zip(text.lines()).filter(|(_, line)| line == was).map(|(n, _)| n).collect();
                let above = read.lines().take(*n).filter(|line| line == was).count();
                let line = like.get(above).or(like.last()).filter(|_| like.len() > count(&self.now, was))?;
                Some((was.trim(), *line))
            });
            let line = line.trim();
            all.push(match again {
                Some((was, n)) => format!("says `{was}` again in line {n}, where {who} had written `{line}`"),
                None if has == 0 => format!("has no `{line}` any more, which {who} had written"),
                // (one like it is still there)
                None => format!("has one `{line}` less, which {who} had written"),
            });
        }
        let more = if all.len() > MOST { format!(", and so on in {} more", all.len() - MOST) } else { String::new() };
        all.truncate(MOST);
        let why =
            "Everybody had left, and an editor may have saved an older copy. If that wasn't meant, write it again";
        (!all.is_empty()).then(|| format!("{}{more}. {why}", all.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = "bpm 120\ntrack bass\nC4:1 D4\nG4:4\nC4:1 D4\n";
    const WHY: &str =
        "Everybody had left, and an editor may have saved an older copy. If that wasn't meant, write it again";

    /// In a song that says this somebody turns one thing into another, where it stands last, and
    /// saves, and so on. Then they leave, and what they have left is written down and read again.
    fn left(who: &str, begins: &str, saves: &[(&str, &str)], before: Option<Left>) -> Left {
        let (mut file, mut song) = (Song::open("file.1", begins).unwrap(), Song::join(who));
        let ends = [file.connect(), song.connect()];
        let talk = |file: &mut Song, song: &mut Song| loop {
            let (there, back) = (file.lines(ends[0]), song.lines(ends[1]));
            if there.is_empty() && back.is_empty() {
                break;
            }
            there.iter().for_each(|line| song.hear(ends[1], line).unwrap());
            back.iter().for_each(|line| file.hear(ends[0], line).unwrap());
        };
        talk(&mut file, &mut song);
        for (this, that) in saves {
            let at = song.text().rfind(this).unwrap();
            let splice = crate::hand::Splice { at, old: this.to_string(), new: that.to_string() };
            song.edit(song.version(), &[splice]).unwrap();
            talk(&mut file, &mut song);
            assert_eq!(file.save(), Some(song.text()));
        }
        Left::read(&Left::of(&file, before).note()).unwrap()
    }

    /// Lark does that, and then the file says something.
    fn after(saves: &[(&str, &str)], file: &str) -> Option<String> {
        left("lark.1", SONG, saves, None).gone("", file)
    }

    fn no(line: &str) -> String {
        format!("has no `{line}` any more, which lark had written")
    }

    /// The second of two lines that say the same is the one that lark had changed.
    #[test]
    fn an_old_copy_saved_after_everybody_left_is_said() {
        let saves = [("D4", "E4")];
        let said = Some(format!("says `C4:1 D4` again in line 5, where lark had written `C4:1 E4`. {WHY}"));
        let old = SONG.replace("G4:4", "G4:2 A4");
        assert_eq!(after(&saves, &old), said);
        assert_eq!(after(&saves, &format!("# mine\n{old}")), said.map(|said| said.replace("line 5", "line 6")));
        // an older version of it, taken out of git for example
        assert!(after(&saves, SONG).is_some());
        // a line that lark had put in
        assert_eq!(after(&[("D4\n", "D4\nA2 B2\n")], &old), Some(format!("{}. {WHY}", no("A2 B2"))));
        // and one of which there was one already
        let less = after(&[("D4\n", "D4\nG4:4\n")], &format!("# mine\n{SONG}"));
        assert_eq!(less, Some(format!("has one `G4:4` less, which lark had written. {WHY}")));
    }

    /// Whoever has the file open reads it again now and then. So an old copy may well have
    /// something of what lark did, and only what came later is missing.
    #[test]
    fn a_copy_from_the_middle_is_an_old_one_too() {
        let saves = [("D4\n", "D4\nA2 B2\n"), ("B2\n", "B2\nC2 D2 E2\n")];
        let read = format!("# mine\n{SONG}A2 B2\n");
        assert_eq!(after(&saves, &read), Some(format!("{}. {WHY}", no("C2 D2 E2"))));
        let read = format!("# mine\n{}", SONG.replace("G4:4\nC4:1 D4", "G4:4\nC4:1 E4"));
        let said = format!("says `C4:1 E4` again in line 6, where lark had written `C4:1 F4`. {WHY}");
        assert_eq!(after(&[("D4", "E4"), ("E4", "F4")], &read), Some(said));
    }

    #[test]
    fn who_goes_on_with_a_song_hears_nothing() {
        let larks = SONG.replace("G4:4\nC4:1 D4", "G4:4\nC4:1 E4");
        let after_one = |file: &str| after(&[("D4", "E4")], file);
        assert_eq!(after_one(&larks), None);
        assert_eq!(after_one(&format!("{larks}A4\n")), None);
        assert_eq!(after_one(&larks.replace("E4", "F4")), None);
        assert_eq!(after_one(&larks.replace("C4:1 E4\n", "")), None);
        // Three lines came one after the other, and one of them goes, or is changed
        let saves = [("D4\n", "D4\nA2 B2\n"), ("B2\n", "B2\nC2 D2 E2\n"), ("E2\n", "E2\nF2:3 A2:1\n")];
        let larks = format!("{SONG}A2 B2\nC2 D2 E2\nF2:3 A2:1\n");
        for (this, that) in [("A2 B2\n", ""), ("C2 D2 E2\n", ""), ("A2 B2", "A2 C3"), ("F2:3", "G2:3")] {
            assert_eq!(after(&saves, &larks.replace(this, that)), None, "{this:?} is {that:?}");
        }
        // Half of a line with a single note is little to know it by. Two who each put one in
        // the same place look just like that, and keep both while Patina runs
        let one = after(&[("D4\n", "D4\nF2:4\n")], &format!("{SONG}G2:4\n"));
        assert_eq!(one, Some(format!("{}. {WHY}", no("F2:4"))));
        // A wish that is gone has been done
        assert_eq!(after(&[("D4\n", "D4\n#? 1 less busy\n")], &format!("# mine\n{SONG}")), None);
    }

    /// It is said of the save that brings it back, and of none after that.
    #[test]
    fn only_the_save_that_brings_it_back_is_said() {
        let larks = SONG.replace("G4:4\nC4:1 D4", "G4:4\nC4:1 E4");
        let left = left("lark.1", SONG, &[("D4", "E4")], None);
        let after = |before: &str, text: &str| left.undone(Path::new("a/x.song"), before, text);
        let said = format!("x.song says `C4:1 D4` again in line 5, where lark had written `C4:1 E4`. {WHY}");
        assert_eq!([after(&larks, SONG), after("", SONG)], [Some(said.clone()), Some(said)]);
        assert_eq!(after(SONG, &format!("{SONG}A4\n")), None);
        assert_eq!(after(&larks, &format!("{larks}A4\n")), None);
    }

    /// Somebody comes and goes before the editor saves. What lark had left isn't forgotten.
    #[test]
    fn who_comes_and_goes_leaves_what_was_left() {
        let larks = left("lark.1", SONG, &[("D4\n", "D4\nA2 B2\n")], None);
        let both = left("robin.1", &format!("{SONG}A2 B2\n"), &[("B2\n", "B2\nC2 D2 E2\n")], Some(larks));
        let robins = no("C2 D2 E2").replace("lark", "robin");
        assert_eq!(both.gone("", SONG), Some(format!("{}, {robins}. {WHY}", no("A2 B2"))));
        assert_eq!(both.gone("", &format!("{SONG}A2 B2\n")), Some(format!("{robins}. {WHY}")));
    }

    /// What somebody saved in the song's own file they may take back there.
    #[test]
    fn only_what_somebody_with_a_name_wrote_counts() {
        let now = "bpm 120\n# low\ntrack bass\nC4:1 E4\nG4:4\nC4:1 F4\n";
        let written = [("# low\n", "wren.2"), ("E4", "file.3"), ("F4", "wren.2")];
        let written = written.map(|(this, who)| {
            let at = now.find(this).unwrap();
            (at..at + this.len(), who.to_string())
        });
        let left = Left::new(None, [SONG, now].map(String::from).into_iter(), &written);
        assert_eq!(left.by, BTreeMap::from([1, 5].map(|n| (n, "wren".to_string()))));
    }

    #[test]
    fn of_many_only_the_first_are_said() {
        let was = "A4\nB4\nC4\nD4\nE4\n";
        let now = was.replace('4', "5");
        let left = Left::new(None, [was.to_string(), now.clone()].into_iter(), &[(0..now.len(), "lark.1".to_string())]);
        assert!(left.gone("", was).unwrap().contains("written `C5`, and so on in 2 more. "));
        for note in ["", "half a no", "1 0\nwren\nC4:1 D4\nC4:1 F4\n", "2\nA4\nB4\n0 1 2\n\n"] {
            assert!(Left::read(note).is_none(), "{note:?}");
        }
    }
}
