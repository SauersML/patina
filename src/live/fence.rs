// The fence around a song that somebody elsewhere has open too. What they write
// is played here, so it may only name files in the song's own folder, and
// nothing that goes there says where on this disk something lies.
//
// It stands in two places. A cable passes no text on that names something
// outside (house.rs), in either direction. And once there is a cable, this
// program opens nothing outside, whatever a song says: song.rs and patch.rs ask
// here. (The player's own patches, by name, still count as theirs.)

use crate::song::{strip_comment, words};
use std::path::{Component, Path};
use std::sync::atomic::{AtomicBool, Ordering};

static UP: AtomicBool = AtomicBool::new(false);

pub(super) fn put_up() {
    UP.store(true, Ordering::Relaxed);
}

/// Whether a song may name this file now.
pub(crate) fn lets(name: &str) -> Result<(), String> {
    let inside = |part| matches!(part, Component::Normal(_) | Component::CurDir);
    if is_up() && !Path::new(name).components().all(inside) { Err(outside(name)) } else { Ok(()) }
}

pub(crate) fn is_up() -> bool {
    UP.load(Ordering::Relaxed)
}

fn outside(name: &str) -> String {
    format!("{name} is not in the song's folder, and somebody elsewhere has the song open: they get no other files")
}

/// The first line that names something outside, and why that can't be. On any
/// system: `C:\` is outside for a Mac as well.
pub(super) fn check(text: &str) -> Result<(), String> {
    for (i, line) in text.lines().enumerate() {
        if let Some(word) = words(strip_comment(line)).find(|word| leads_out(word)) {
            let name = word.split_once('=').map_or(word, |(_, name)| name).trim_matches('"');
            return Err(format!("line {}: {}", i + 1, outside(name)));
        }
    }
    Ok(())
}

/// A path in this word begins at the top of a disk, or goes up.
fn leads_out(word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '.';
    word.match_indices(['/', '\\']).any(|(i, _)| {
        let (before, after) = (&word[..i], &word[i + 1..]);
        let top = !before.ends_with(|c: char| part(c) || "_-)]}/\\ ".contains(c)) && !after.is_empty();
        let up = before.strip_suffix("..").is_some_and(|before| !before.ends_with(part))
            || after.strip_prefix("..").is_some_and(|after| !after.starts_with(part));
        top || up
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_leads_out_is_seen_and_nothing_else() {
        for word in [
            "sample=/etc/x.wav",
            "sample=\"/my music/x.wav\"",
            "sample=\"/ x.wav\"",
            "wav=../x.wav",
            "wav=renders/../../x.wav",
            "pitch=renders/..",
            "scl=..\\x.scl",
            "sample=C:\\x.wav",
            "sample=C:/x.wav",
            "sample=\\\\there\\x.wav",
            "scl=//there/x.scl",
            "../../secret",
            "warm,/secret",
            "sample=~/x.wav",
        ] {
            let why = check(&format!("bpm 120\ntrack bass {word}\n")).unwrap_err();
            assert!(why.starts_with("line 2: "), "{why}");
        }
        for line in [
            "track bass sample=renders/x.wav",
            "track bass sample=./x.wav wav=\"my takes/one / two.wav\"",
            "duck_at=0.5,1.5,4..8/0.25",
            "time 4/4 # a vocoded /z/, from ../old",
            "sample=x../y.wav sample=a/..b.wav",
            "C4 / D4 | (E4 F4)/2 [A4]/3",
        ] {
            assert_eq!(check(line), Ok(()), "{line}");
        }
    }

    /// Nobody's song gets stuck at the fence.
    #[test]
    fn the_songs_here_name_nothing_outside() {
        let mut seen = 0;
        for entry in std::fs::read_dir("songs").unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "song") {
                let text = std::fs::read_to_string(&path).unwrap();
                assert_eq!(check(&text), Ok(()), "{}", path.display());
                seen += 1;
            }
        }
        assert!(seen > 10, "only {seen} songs");
    }
}
