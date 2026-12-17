//! Somebody who has only the app plays songs from a folder of their own, where
//! nothing of this repo is. The folder a program stands in is one for all its
//! threads, so these tests have a program to themselves.

use std::path::{Path, PathBuf};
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

/// `frames` of a 220 Hz tone, mono, 48 kHz, 32-bit float.
fn write_tone(path: &Path, frames: u32) {
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + 4 * frames).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x03\0\x01\0");
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(192_000u32.to_le_bytes());
    wav.extend(b"\x04\0\x20\0data");
    wav.extend((4 * frames).to_le_bytes());
    let tone = |i: u32| (i as f32 * 220.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
    wav.extend((0..frames).flat_map(|i| tone(i).to_le_bytes()));
    std::fs::write(path, wav).unwrap();
}

#[test]
fn a_song_finds_the_files_next_to_it() {
    let folder = NOWHERE.join("my songs");
    std::fs::create_dir_all(folder.join("takes")).unwrap();
    let load = |text: &str| {
        std::fs::write(folder.join("it.song"), text).unwrap();
        patina::song::load_song("my songs/it.song")
    };
    let sampled = |line: &str| {
        let song = load(&format!("track a {line} root=C3 # the \"break\"\nC3\n")).unwrap_or_else(|e| panic!("{line}: {e}"));
        assert_eq!(song.warnings, Vec::<String>::new(), "{line}");
        song.samplers[0].data.left.len()
    };
    // Where Patina was started, as ever; next to the song it comes first
    write_tone(Path::new("tone.wav"), 1000);
    assert_eq!(sampled("sample=tone.wav"), 1000);
    write_tone(&folder.join("tone.wav"), 2000);
    assert_eq!(sampled("sample=tone.wav"), 2000);
    assert_eq!(sampled("sample=\"tone.wav\""), 2000);
    let whole = NOWHERE.join("tone.wav");
    assert_eq!(sampled(&format!("sample=\"{}\"", whole.display())), 1000);
    // Spaces, and a `#` after one
    write_tone(&folder.join("takes/my break #3.wav"), 48_000);
    assert_eq!(sampled("sample=\"takes/my break #3.wav\""), 48_000);
    let e = load("track a sample=\"takes/my break #3.wav root=C3\nC3\n").err().unwrap();
    assert!(e.contains("line 1") && e.contains("no closing quote"), "{e}");
    // Every other file a song names
    std::fs::write(folder.join("my scale.scl"), "a scale\n2\n3/2\n2/1\n").unwrap();
    for text in [
        "track a vocal=\"takes/my break #3.wav\" at=0\n",
        "track a chords=\"takes/my break #3.wav\" at=0\n",
        "track a vox wav=\"takes/my break #3.wav\" wav_at=0\nA3:2\n",
        "track a vox wav=tone.wav pitch=\"takes/my break #3.wav\" wav_at=0\nA3:2\n",
        "tuning mine scl=\"my scale.scl\"\ntrack a tuning=mine\nC4\n",
    ] {
        load(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    }
}
