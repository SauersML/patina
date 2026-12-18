//! Every song there is can be read.

use patina::song::{read_song, EventKind, Song};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The song files, by name.
fn files() -> Vec<String> {
    let inside = |dir: &str| {
        let all = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path().to_str().unwrap().replace('\\', "/"));
        all.collect::<BTreeSet<_>>()
    };
    let films = inside("films").into_iter().filter(|film| Path::new(film).is_dir());
    let folders = ["songs".to_string(), "bench".to_string()].into_iter().chain(films);
    folders.flat_map(|folder| inside(&folder)).filter(|file| file.ends_with(".song")).collect()
}

/// `what` of every number below `n`, on all processors.
fn each<T: Send>(n: usize, what: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let (next, done) = (AtomicUsize::new(0), Mutex::new(BTreeMap::new()));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, usize::from) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let it = what(i);
                done.lock().unwrap().insert(i, it);
            });
        }
    });
    done.into_inner().unwrap().into_values().collect()
}

/// The recordings that songs name aren't in the repo. A made-up voice stands in for them.
struct StandIns(PathBuf);

impl StandIns {
    fn new(what_for: &str) -> Self {
        let here = StandIns(std::env::temp_dir().join(format!("patina-{what_for}-{}", std::process::id())));
        std::fs::create_dir_all(&here.0).unwrap();
        for (name, seconds) in [("note", 3), ("take", 60), ("voice", 330), ("pitch", 330)] {
            let sound = if name == "pitch" { vec![57.0; seconds * 24_000] } else { voice(seconds) };
            patina::tune::cli::write_wav(&here.named(name), &sound, &sound, 24_000).unwrap();
        }
        here
    }

    fn named(&self, name: &str) -> String {
        self.0.join(name).with_extension("wav").to_str().unwrap().to_string()
    }

    fn read(&self, path: &str) -> Result<Song, String> {
        let written = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut text = written.clone();
        for word in written.split_whitespace().filter(|word| word.ends_with(".wav")) {
            let Some((key, _)) = word.split_once('=') else { continue };
            let name = match key {
                "wav" => "voice",
                "pitch" => "pitch",
                _ => "take",
            };
            text = text.replace(word, &format!("{key}=\"{}\"", self.named(name)));
        }
        read_song(path, &text)
    }
}

impl Drop for StandIns {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two notes a second, each a buzz that begins with an s.
fn voice(seconds: usize) -> Vec<f32> {
    let (mut phase, mut noise) = (0.0f32, 1u32);
    let sample = |i: usize| {
        let (note, at) = (i / 12_000, (i % 12_000) as f32 / 12_000.0);
        let hz = [220.0, 261.6, 329.6, 293.7, 196.0, 246.9, 164.8, 349.2][note % 8];
        phase = (phase + hz / 24_000.0).fract();
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let hiss = (noise as f32 / u32::MAX as f32 - 0.5) * if at < 0.1 { 0.4 } else { 0.01 };
        let loud = (at * 40.0).min(1.0) * ((1.0 - at) * 6.0).min(1.0);
        loud * (hiss + 0.5 * (1.0 - phase).powi(6) - 0.07)
    };
    (0..seconds * 24_000).map(sample).collect()
}

/// Also those whose recordings nobody else has: a setting or a word that goes takes no song with it.
#[test]
fn every_song_can_be_read() {
    let (songs, stand_ins) = (files(), StandIns::new("read"));
    assert!(songs.len() > 100, "only {} songs", songs.len());
    let wrong = each(songs.len(), |i| {
        let song = match stand_ins.read(&songs[i]) {
            Ok(song) => song,
            Err(e) => return Some(format!("{}: {e}", songs[i])),
        };
        let plays = |kind: &EventKind| {
            use EventKind::*;
            matches!(kind, NoteOn { .. } | SliceOn { .. } | Guitar { .. } | Violin { .. })
        };
        let in_order = song.events.windows(2).all(|two| two[0].time <= two[1].time);
        (!in_order || !song.events.iter().any(|e| plays(&e.kind))).then(|| format!("{}: no notes in order", songs[i]))
    });
    let wrong: Vec<String> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{} of {} songs:\n{}", wrong.len(), songs.len(), wrong.join("\n"));
}
