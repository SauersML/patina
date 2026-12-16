//! What the live engine costs, case by case, in 64-frame buffers.
//!
//!     cargo run --release --no-default-features --example performance [case ... | --list]
//!
//! Every case is a short song played one sample at a time by one thread, as
//! the audio callback plays it, so every run does exactly the same work. (It
//! has a bounce's 64 voice cards, where the app has 10 and a plugin 8: `idle`
//! counts more sleeping cards than anyone has live.) Each
//! is played `--runs` times (default 5) and each buffer keeps its fastest
//! time: what is left is the engine's own cost, spikes included, without the
//! machine's. The last column is a fingerprint of the sound: equal when every
//! sample is. bench/live.py compares two builds with it and counts
//! instructions.
use patina::{audition::Audition, song};
use std::{hint::black_box, time::Instant};

const RATE: usize = 48_000;
const BLOCK: usize = 64;

/// A case: its name and its song, or `FILE from..to` in beats. Measured from
/// one second in, for one second.
const CASES: &[(&str, &str)] = &[
    ("idle", "track t\nC3:0.1"),
    ("init-1", "track t\nC3:4"),
    ("init-8", "track t\n[C2 G2 C3 E3 G3 B3 D4 G4]:4"),
    ("hollowpad-1", "track t patch=hollowpad\nC3:4"),
    ("hollowpad-8", "track t patch=hollowpad\n[C2 G2 C3 E3 G3 B3 D4 G4]:4"),
    ("nc-bass-1", "track t patch=nc-bass\nC3:4"),
    ("nc-bass-8", "track t patch=nc-bass\n[C2 G2 C3 E3 G3 B3 D4 G4]:4"),
    ("glasslead-1", "track t patch=glasslead\nC3:4"),
    ("glasslead-8", "track t patch=glasslead\n[C2 G2 C3 E3 G3 B3 D4 G4]:4"),
    ("aurora-1", "track t patch=aurora\nC3:4"),
    ("aurora-8", "track t patch=aurora\n[C2 G2 C3 E3 G3 B3 D4 G4]:4"),
    ("storylead-1", "track t patch=storylead\nC3:4"),
    ("storylead-8", "track t patch=storylead\n[C2 G2 C3 E3 G3 B3 D4 G4]:4"),
    ("heliograph-1", "track t patch=heliograph\nC3:4"),
    ("heliograph-8", "track t patch=heliograph\n[C2 G2 C3 E3 G3 B3 D4 G4]:4"),
];

fn load(source: &str) -> song::Song {
    match source.split_once(".song ") {
        Some((file, range)) => {
            let mut song = song::load_song(&format!("{file}.song")).expect("song file");
            let cut = Audition { range: Some(range.into()), preroll: 0.0, ..Default::default() };
            cut.cut(&mut song).expect("range");
            song
        }
        // (a bounce leaves out a voice box the song never uses; naming its
        // mode keeps it in, as it always is when played live)
        None => song::parse_song_text(&format!("bpm 60\nautomate vox_mode\n0\n{source}\n")).expect("case"),
    }
}

fn main() {
    let mut wanted: Vec<String> = std::env::args().skip(1).collect();
    if wanted == ["--list"] {
        CASES.iter().for_each(|(name, _)| println!("{name}"));
        return;
    }
    let mut number = |flag: &str, default: usize| match wanted.iter().position(|a| a == flag) {
        Some(i) => {
            wanted.remove(i);
            wanted.remove(i).parse().expect("a number")
        }
        None => default,
    };
    let (runs, frames) = (number("--runs", 5), number("--frames", RATE));
    println!("{:<10} {:>9} {:>9} {:>9} sound", "case", "ns/frame", "worst 64", "worst 128");
    for (name, source) in CASES {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let song = load(source);
        let mut best = vec![f64::MAX; frames / BLOCK];
        let mut sound = 0u64;
        for _ in 0..runs {
            let mut engine = song::render_offline(&song, RATE as f32);
            for frame in engine.by_ref().take(RATE) {
                black_box(frame);
            }
            sound = 0;
            for b in &mut best {
                let start = Instant::now();
                for _ in 0..BLOCK {
                    let (l, r) = engine.next().unwrap_or_default();
                    let bits = (l.to_bits() as u64) << 32 | r.to_bits() as u64;
                    sound = (sound ^ bits).wrapping_mul(0x100_0000_01b3);
                }
                *b = b.min(start.elapsed().as_nanos() as f64);
            }
        }
        // The worst buffers in microseconds: a 64-frame one lasts 1333
        let worst = |n: usize| best.windows(n).map(|w| w.iter().sum::<f64>()).fold(0.0, f64::max) / 1e3;
        let mean = best.iter().sum::<f64>() / (best.len() * BLOCK) as f64;
        println!("{name:<10} {mean:>9.0} {:>9.1} {:>9.1} {sound:016x}", worst(1), worst(2));
    }
}
