// What a Patina from before there were journals left beside a song when it was stopped, until December
// 2026. Once nobody has such a song any more this file can go.
//
// `.x.song.1000-HAD-NEW.was` said HAD, and had given its place to a text with the hash NEW.
// `.x.song.1-NEW.tmp` was to come.

use super::{hash, sheet::put_away};
use crate::aside::{self, end_of};
use std::path::{Path, PathBuf};

struct Left {
    /// The one that was to come is later than all that had given their place.
    order: (bool, u64),
    path: PathBuf,
    says: Vec<u8>,
    /// It says something that the song's file may never have said.
    is_new: bool,
    is_whole: bool,
}

fn all(song: &Path) -> Vec<Left> {
    let start = format!(".{}.", song.file_name().unwrap_or_default().to_string_lossy());
    let read = |file: std::fs::DirEntry| {
        let name = file.file_name().into_string().ok()?;
        let what = name.strip_prefix(&start)?;
        let (what, is_coming) = what
            .strip_suffix(".was")
            .map(|what| (what, false))
            .or(what.strip_suffix(".tmp").map(|what| (what, true)))?;
        let mut parts = what.split('-');
        let number = parts.next()?.parse().ok()?;
        let hashes = parts.map(|part| u64::from_str_radix(part, 16).ok().filter(|_| part.len() == 16));
        let hashes = hashes.collect::<Option<Vec<_>>>()?;
        if hashes.len() != if is_coming { 1 } else { 2 } {
            return None;
        }
        let says = std::fs::read(file.path()).ok()?;
        let is_first = hash(&says) == hashes[0];
        let (is_new, is_whole) = (is_first == is_coming, is_first || !is_coming);
        Some(Left { order: (is_coming, number), path: file.path(), says, is_new, is_whole })
    };
    let files = song.parent().and_then(|folder| std::fs::read_dir(folder).ok());
    let mut all: Vec<_> = files.into_iter().flatten().flatten().filter_map(read).collect();
    all.sort_by_key(|left| left.order);
    all
}

/// Is there one that can take the place of a song that is missing?
pub(super) fn is_there(song: &Path) -> bool {
    all(&end_of(song)).iter().any(|left| left.is_whole)
}

/// What the song hasn't got gets a name that everybody sees, and the rest goes. If there is no song the
/// last of them is it, and this is what is said about that.
pub(super) fn clear_up(song: &Path) -> Option<String> {
    let song = &end_of(song);
    let (mut all, mut said) = (all(song), None);
    if let Some(last) = all.iter().rposition(|left| left.is_whole).filter(|_| !song.exists()) {
        if aside::place(&all.remove(last).path, song).is_ok() {
            let name = song.file_name().unwrap_or_default().to_string_lossy();
            said = Some(format!("{name} wasn't there: Patina was stopped while it wrote it. It's back"));
        }
    }
    let there = std::fs::read(song).ok()?;
    for left in all {
        if left.is_new && left.says != there {
            let _ = put_away(&left.path, song);
        } else {
            aside::remove(&left.path);
        }
    }
    said
}
