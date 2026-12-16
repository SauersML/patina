//! Somebody who has only the app plays songs from a folder of their own, where
//! nothing of this repo is. The folder a program stands in is one for all its
//! threads, so these tests have a program to themselves.

use std::path::PathBuf;
use std::sync::LazyLock;

/// An empty folder, and this program stands in it.
static NOWHERE: LazyLock<PathBuf> = LazyLock::new(|| {
    let dir = std::env::temp_dir().join(format!("patina-from-anywhere-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_current_dir(&dir).unwrap();
    dir
});

#[test]
fn the_first_song_of_the_readme_plays_with_nothing_but_the_app() {
    let readme = include_str!("../README.md");
    let inside = readme.lines().skip_while(|l| *l != "```song").skip(1).take_while(|l| *l != "```");
    let song = inside.collect::<Vec<_>>().join("\n");
    assert!(song.contains("patch="), "it no longer shows what this is about");
    let file = NOWHERE.join("first.song");
    std::fs::write(&file, song).unwrap();
    let song = patina::song::load_song(file.to_str().unwrap()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(song.warnings, Vec::<String>::new());
}
