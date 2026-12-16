//! Lab only: how long it takes from the key to the sound when the window sends a
//! song to another place (`Line::play`), as Space on the note page will.
//!
//!   cargo run --release --no-default-features --example space_wait -- songs/*.song
//!
//! The song plays on one thread, block by block, no faster than a sound card
//! asks for it, and the engine for the new place is made on another, as in the
//! window. `heard` is the time from the call to its answer, less the 30 ms of the
//! fade: what the player waits. Beside it the parts, each timed alone: cutting the
//! song, making the engine (a long take's tape is run to the place there), and one
//! second of the song, of which there are three before the place.
//!
//! Last comes a take of three minutes, sent to its end: what a long take costs.
use patina::audition::Audition;
use patina::song::{load_song, parse_song_text, Player, Song};
use patina::voice_manager::VoiceManager;
use patina::watch;
use std::hint::black_box;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const RATE: f64 = 48_000.0;
const BLOCK: usize = 256;
const BEFORE: f64 = 3.0;
const FADE: f64 = 0.03;

struct Wait {
    name: String,
    place: f64,
    /// All ms.
    heard: f64,
    cut: f64,
    make: f64,
    second: f64,
    /// Blocks that came later than a sound card would have had to wait, in the
    /// song that played on meanwhile.
    late: usize,
}

fn ms(since: Instant) -> f64 {
    1000.0 * since.elapsed().as_secs_f64()
}

/// The parts, each alone.
fn parts(mut song: Song, place: f64) -> Result<(f64, f64, f64), String> {
    let begun = Instant::now();
    let range = Some(format!("{place}s.."));
    let done = Audition { range, preroll: BEFORE, ..Audition::default() }.cut(&mut song)?;
    let cut = ms(begun);
    let begun = Instant::now();
    let mut vm = VoiceManager::new(RATE as f32, 10);
    let mut player = Player::new(&mut vm, song);
    let make = ms(begun);
    player.cue().store(true, Ordering::Relaxed);
    // (the silence before a song in the window: not counted)
    for _ in 0..(0.4 * RATE) as usize {
        player.step(&mut vm);
    }
    let begun = Instant::now();
    let n = ((done.preroll_s + FADE) * RATE) as usize;
    for _ in 0..n {
        player.step(&mut vm);
        black_box(vm.render_next());
    }
    Ok((cut, make, ms(begun) * RATE / n as f64))
}

/// The whole way, with the song playing. Also how many of its blocks were late.
fn key(song: &Song, place: f64) -> Result<(f64, usize), String> {
    let mut relay = watch::follow("", None, None, song, &[], RATE as f32, 10);
    let line = relay.line();
    let mut vm = VoiceManager::new(RATE as f32, 10);
    let mut player = Player::new(&mut vm, song.clone());
    player.cue().store(true, Ordering::Relaxed);
    let block_s = BLOCK as f64 / RATE;
    let mut block = || {
        for _ in 0..BLOCK {
            player.step(&mut vm);
            let out = vm.render_next();
            black_box(relay.cross(&mut player, &mut vm, out));
        }
    };
    // (half a second of it first; the copy for the window is made before the key)
    for _ in 0..(0.5 / block_s) as usize {
        block();
    }
    let copy = song.clone();
    let begun = Instant::now();
    line.play(copy, Some(place));
    let (mut n, mut late) = (0, 0);
    loop {
        block();
        n += 1;
        if let Some(answer) = line.answer() {
            return answer.map(|()| (ms(begun) - 1000.0 * FADE, late));
        }
        let due = Duration::from_secs_f64(n as f64 * block_s);
        match due.checked_sub(begun.elapsed()) {
            Some(rest) => std::thread::sleep(rest),
            None => late += 1,
        }
        if begun.elapsed() > Duration::from_secs(120) {
            return Err("no answer in two minutes".into());
        }
    }
}

fn wait(name: &str, song: &Song, place: f64) -> Result<Wait, String> {
    let (cut, make, second) = parts(song.clone(), place)?;
    let (heard, late) = key(song, place)?;
    Ok(Wait { name: name.to_string(), place, heard, cut, make, second, late })
}

/// Three minutes that a voice might sing: notes of a second on four pitches,
/// each with its overtones and a rest after it.
fn long_take() -> Result<Song, String> {
    let rate = 44_100.0;
    let mut x = Vec::new();
    for i in 0..(180.0 * rate) as usize {
        let t = i as f64 / rate;
        let f = [220.0, 246.9, 261.6, 196.0][(t as usize) % 4];
        let within = t.fract();
        let loud = (within / 0.03).min((0.8 - within) / 0.05).clamp(0.0, 1.0);
        let sum: f64 = (1..=8).map(|h| (std::f64::consts::TAU * f * h as f64 * t).sin() / h as f64).sum();
        x.push((0.15 * loud * sum) as f32);
    }
    let path = std::env::temp_dir().join(format!("patina-space-wait-{}.wav", std::process::id()));
    let name = path.to_str().ok_or("a folder with a strange name")?;
    patina::tune::cli::write_wav(name, &x, &x, rate as u32)?;
    let song = parse_song_text(&format!("bpm 60\nset reverb_wet=0\ntrack lead vocal={name} at=0\n"));
    let _ = std::fs::remove_file(&path);
    song
}

fn main() {
    let mut all: Vec<Wait> = Vec::new();
    for path in std::env::args().skip(1) {
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        let song = match catch_unwind(|| load_song(&path)) {
            Ok(Ok(song)) => song,
            Ok(Err(e)) => {
                println!("left out: {name}: {}", e.lines().next().unwrap_or(""));
                continue;
            }
            Err(_) => {
                println!("left out: {name}: it panicked");
                continue;
            }
        };
        let last = song.events.iter().map(|e| e.time).fold(0.0, f64::max);
        for part in [0.25, 0.5, 0.75] {
            match catch_unwind(AssertUnwindSafe(|| wait(&name, &song, part * last))) {
                Ok(Ok(w)) => all.push(w),
                Ok(Err(e)) => println!("left out: {name} at {part}: {}", e.lines().next().unwrap_or("")),
                Err(_) => println!("left out: {name} at {part}: it panicked"),
            }
        }
    }
    all.sort_by(|a, b| b.heard.total_cmp(&a.heard));
    let head = || {
        println!(
            "{:<30} {:>8} {:>8} {:>8} {:>8} {:>10} {:>12}",
            "ms", "from s", "heard", "cut", "engine", "1 s of it", "late blocks"
        )
    };
    let show = |w: &Wait| {
        println!(
            "{:<30} {:>8.1} {:>8.0} {:>8.1} {:>8.1} {:>10.1} {:>12}",
            w.name, w.place, w.heard, w.cut, w.make, w.second, w.late
        )
    };
    head();
    all.iter().for_each(show);
    let line = |what: &str, mut waits: Vec<f64>| {
        waits.sort_by(f64::total_cmp);
        let at = |q: f64| waits.get(((waits.len().max(1) - 1) as f64 * q) as usize).copied().unwrap_or(f64::NAN);
        let under = waits.iter().filter(|&&w| w < 500.0).count();
        println!(
            "{what}: middle {:.0} ms, one in ten over {:.0} ms, longest {:.0} ms; {under} of {} under half a second",
            at(0.5),
            at(0.9),
            at(1.0),
            waits.len()
        );
    };
    println!("{} places", all.len());
    line("heard, 3 s before the place", all.iter().map(|w| w.heard).collect());
    for less in [1.0f64, 2.0, 2.5] {
        // (worked out: the same way with so many seconds fewer to play)
        let waits = all.iter().map(|w| w.heard - less.min(w.place) * w.second).collect();
        line(&format!("worked out for {} s before it", BEFORE - less), waits);
    }

    println!("\nA take of three minutes:");
    match long_take() {
        Ok(song) => {
            head();
            for place in [5.0, 60.0, 120.0, 175.0] {
                match wait("take", &song, place) {
                    Ok(w) => show(&w),
                    Err(e) => println!("at {place} s: {e}"),
                }
            }
        }
        Err(e) => println!("none: {e}"),
    }
}
