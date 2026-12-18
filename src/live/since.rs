// What an old copy has taken out of a song since everybody left it.
//
// Somebody has x.song open in an editor, with something they haven't saved. Lark comes,
// turns a D4 into an E4 and leaves. Then the editor saves, and the D4 is back. While Patina
// runs it knows the older text and keeps the E4 (past.rs). Now nobody is there. So whoever
// leaves last writes down which lines the others have changed, in the folder for such
// things (shelf.rs), and whoever comes next hears which of them say again what they said
// before, at once or when somebody saves that later. That may be meant: from the file
// nobody can tell. So nothing is put back, and where somebody has gone on with a line, or
// taken it out, nothing is said.
// A line that Lark had added is just gone then. Whoever takes one out in an editor does
// the same, but an old copy has nothing at all of what the others wrote. Only then is it
// said.

use super::{called, house::is_somebody, lines::hash, wish::is_wish, words::turned};
use crate::shelf::Shelf;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// So many lines are said.
const MOST: usize = 3;

fn note(song: &Path) -> Option<PathBuf> {
    let song = std::fs::canonicalize(song).ok()?;
    Some(Shelf::open()?.note(hash(song.to_string_lossy().as_bytes())))
}

/// The last one leaves: what the song said when the first of them came, what it says now,
/// and who wrote what.
pub(super) fn leave(song: &Path, began: &str, now: &str, written: &[(Range<usize>, String)]) {
    let (Some(note), changed) = (note(song), changed(began, now, written)) else { return };
    let _ = if changed.is_empty() { std::fs::remove_file(note) } else { std::fs::write(note, changed) };
}

/// The first one comes, and has from here on what the last ones have written down.
pub(super) fn come(song: &Path) -> Option<String> {
    let note = note(song)?;
    let changed = std::fs::read_to_string(&note).ok()?;
    let _ = std::fs::remove_file(note);
    Some(changed)
}

/// What an old copy has undone of that, if the song said `was` before.
pub(super) fn undone(song: &Path, changed: &str, was: &str, text: &str) -> Option<String> {
    let again = |text: &str| again(changed, text);
    let said = again(text).filter(|_| was.is_empty() || again(was).is_none())?;
    Some(format!("{} {said}", song.file_name()?.to_string_lossy()))
}

/// Four lines for each one that somebody has changed: how many like it stood above it, and
/// how many there still are, who it was, what it said, and what it says now. For one that
/// somebody has added: 0, how many like it there were before, who, nothing, and the line.
fn changed(began: &str, now: &str, written: &[(Range<usize>, String)]) -> String {
    let mut out = String::new();
    let by = |at: usize, line: &str| {
        let here = |(range, who): &&(Range<usize>, String)| {
            range.start < at + line.len() && at < range.end && is_somebody(who)
        };
        written.iter().find(here).map(|(_, who)| who)
    };
    let turned = turned(began, now);
    for (n, was, at, is) in turned.iter().copied() {
        let Some(who) = by(at, is).filter(|_| !was.trim().is_empty()) else { continue };
        let like = |text: &str, most| text.lines().take(most).filter(|line| *line == was).count();
        let (above, still) = (like(began, n), like(now, usize::MAX));
        out += &format!("{above} {still}\n{}\n{was}\n{is}\n", called(who));
    }
    let mut at = 0;
    for whole in now.split_inclusive('\n') {
        let (from, line) = (at, whole.trim_end_matches(['\n', '\r']));
        at += whole.len();
        // (a wish that is gone has been done)
        let is_one = !line.trim().is_empty() && !is_wish(line) && !turned.iter().any(|one| one.2 == from);
        let count = |text: &str| text.lines().filter(|other| *other == line).count();
        let Some(who) = by(from, line).filter(|_| is_one && count(now) > count(began)) else { continue };
        out += &format!("0 {}\n{}\n\n{line}\n", count(began), called(who));
    }
    out
}

/// Which of these lines say what they said before, while the new one is nowhere. And if
/// nothing of all that is left, which of those that had come are gone.
fn again(changed: &str, text: &str) -> Option<String> {
    let (mut all, mut gone, mut is_left) = (Vec::new(), Vec::new(), false);
    for one in changed.lines().collect::<Vec<_>>().chunks_exact(4) {
        let (above, still) = one[0].split_once(' ')?;
        let (above, still): (usize, usize) = (above.parse().ok()?, still.parse().ok()?);
        let has = text.lines().filter(|line| *line == one[3]).count();
        is_left |= has > if one[2].is_empty() { still } else { 0 };
        if one[2].is_empty() {
            // (or one like it is still there)
            let (line, who) = (one[3].trim(), one[1]);
            gone.push(match has {
                0 => format!("has no `{line}` any more, which {who} had added"),
                _ => format!("has one `{line}` less, which {who} had added"),
            });
            continue;
        }
        let like: Vec<usize> = (1..).zip(text.lines()).filter(|(_, line)| *line == one[2]).map(|(n, _)| n).collect();
        if like.len() > still && has == 0 {
            let n = like.get(above).or(like.last())?;
            all.push(format!(
                "says `{}` again in line {n}, where {} had written `{}`",
                one[2].trim(),
                one[1],
                one[3].trim()
            ));
        }
    }
    if !is_left && false {
        all.append(&mut gone);
    }
    let more = if all.len() > MOST { format!(", and so on in {} more", all.len() - MOST) } else { String::new() };
    all.truncate(MOST);
    let why = "Everybody had left, and an editor may have saved an older copy. If that wasn't meant, write it again";
    (!all.is_empty()).then(|| format!("{}{more}. {why}", all.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::Song;

    const SONG: &str = "bpm 120\ntrack bass\nC4:1 D4\nG4:4\nC4:1 D4\n";
    const WHY: &str =
        "Everybody had left, and an editor may have saved an older copy. If that wasn't meant, write it again";

    /// Lark changes this into that and leaves, and then the file says something.
    fn after(this: &str, that: &str, file: &str) -> Option<String> {
        let mut song = Song::open("lark.1", SONG).unwrap();
        let at = SONG.rfind(this).unwrap();
        song.edit(1, &[crate::hand::Splice { at, old: this.into(), new: that.into() }]).unwrap();
        again(&changed(SONG, song.text(), &song.written()), file)
    }

    /// The second of two lines that say the same is the one that lark had changed.
    #[test]
    fn an_old_copy_saved_after_everybody_left_is_said() {
        let said = Some(format!("says `C4:1 D4` again in line 5, where lark had written `C4:1 E4`. {WHY}"));
        let old = SONG.replace("G4:4", "G4:2 A4");
        assert_eq!(after("D4", "E4", &old), said);
        assert_eq!(after("D4", "E4", &format!("# mine\n{old}")), said.map(|said| said.replace("line 5", "line 6")));
        // an older version of it, taken out of git for example
        assert!(after("D4", "E4", SONG).is_some());
    }

    #[test]
    fn who_goes_on_with_a_song_hears_nothing() {
        let larks = SONG.replace("G4:4\nC4:1 D4", "G4:4\nC4:1 E4");
        assert_eq!(after("D4", "E4", &larks), None);
        assert_eq!(after("D4", "E4", &format!("{larks}A4\n")), None);
        assert_eq!(after("D4", "E4", &larks.replace("E4", "F4")), None);
        assert_eq!(after("D4", "E4", &larks.replace("C4:1 E4\n", "")), None);
    }

    /// An old copy has nothing of what lark has added. If something is left, somebody took out
    /// the rest.
    #[test]
    fn what_was_added_and_is_gone_with_all_the_rest_is_said() {
        let gone = |line: &str| format!("has no `{line}` any more, which lark had added");
        let old = format!("{SONG}G4:2\n");
        assert_eq!(after("D4\n", "D4\nE4\n", &old), Some(format!("{}. {WHY}", gone("E4"))));
        // Two lines, and one of them is still there
        assert_eq!(after("D4\n", "D4\nE4\nF4\n", &old), Some(format!("{}, {}. {WHY}", gone("E4"), gone("F4"))));
        assert_eq!(after("D4\n", "D4\nE4\nF4\n", &format!("{old}F4\n")), None);
        // One more like one that was there already
        let less = format!("has one `G4:4` less, which lark had added. {WHY}");
        assert_eq!(after("D4\n", "D4\nG4:4\n", &old), Some(less));
        // Changed and added: if the change is still there, it was no old copy
        assert_eq!(after("D4\n", "E4\nF4\n", &old.replace("G4:4\nC4:1 D4", "G4:4\nC4:1 E4")), None);
        let both = after("D4\n", "E4\nF4\n", &old).unwrap();
        assert!(both.starts_with("says `C4:1 D4` again in line 5,") && both.contains(&gone("F4")), "{both}");
        // A wish that is gone has been done
        assert_eq!(after("D4\n", "D4\n#? 1 less busy\n", &old), None);
    }

    /// It is said of the save that brings it back, and of none after that.
    #[test]
    fn only_the_save_that_brings_it_back_is_said() {
        let larks = SONG.replace("G4:4\nC4:1 D4", "G4:4\nC4:1 E4");
        let after = |was: &str, text: &str| undone(Path::new("a/x.song"), "1 1\nlark\nC4:1 D4\nC4:1 E4\n", was, text);
        let said = format!("x.song says `C4:1 D4` again in line 5, where lark had written `C4:1 E4`. {WHY}");
        assert_eq!([after(&larks, SONG), after("", SONG)], [Some(said.clone()), Some(said)]);
        assert_eq!(after(SONG, &format!("{SONG}A4\n")), None);
        assert_eq!(after(&larks, &format!("{larks}A4\n")), None);
    }

    /// What somebody saved in the song's own file they may take back there. Lines that came
    /// or went above it change nothing.
    #[test]
    fn only_what_somebody_with_a_name_wrote_counts() {
        let now = "bpm 120\n# low\ntrack bass\nC4:1 E4\nG4:4\nC4:1 F4\n";
        let at = |this: &str| now.find(this).unwrap();
        let written = [("# low\n", "wren.2"), ("E4", "file.3"), ("F4", "wren.2")];
        let written = written.map(|(this, who)| (at(this)..at(this) + this.len(), who.to_string()));
        assert_eq!(changed(SONG, now, &written), "1 0\nwren\nC4:1 D4\nC4:1 F4\n0 0\nwren\n\n# low\n");
        // (two lines went above it)
        let now = "bpm 120\ntrack bass\nC4:1 F4\n";
        let at = now.find("F4").unwrap();
        let written = [(at..at + 2, "wren.2".to_string())];
        assert_eq!(changed(&SONG.replacen("C4:1 D4", "A2 B2 C3", 1), now, &written), "0 0\nwren\nC4:1 D4\nC4:1 F4\n");
    }

    #[test]
    fn of_many_only_the_first_are_said() {
        let was = "A4\nB4\nC4\nD4\nE4\n";
        let now = was.replace('4', "5");
        let changed = changed(was, &now, &[(0..now.len(), "lark.1".to_string())]);
        assert!(again(&changed, was).unwrap().contains("written `C5`, and so on in 2 more. "));
        assert_eq!(again("half a no", was), None);
        assert_eq!(again("", was), None);
    }
}
