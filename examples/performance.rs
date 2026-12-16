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
    (
        "init-32",
        "track t\n[C2 C#2 D2 D#2 E2 F2 F#2 G2 G#2 A2 A#2 B2 C3 C#3 D3 D#3 E3 F3 F#3 G3 G#3 A3 A#3 B3 \
         C4 C#4 D4 D#4 E4 F4 F#4 G4]:4",
    ),
    // (a track plays on its own knobs, so these lanes are the track's)
    ("arp-8", "track t\n[C2 G2 C3 E3 G3 B3 D4 G4]:4\nautomate t.circuit\n1"),
    ("digital-8", "track t\n[C2 G2 C3 E3 G3 B3 D4 G4]:4\nautomate t.circuit\n2"),
    ("hot-8", "track t\n[C2 G2 C3 E3 G3 B3 D4 G4]:4\nautomate t.resonance\n3.6\nautomate t.drive\n5"),
    ("supersaw", "track t patch=superwall\n[C3 G3 C4 E4]:4"),
    ("vocoder", "track t vox\n[A2 E3 A3 C4]:4=AA"),
    ("violin", "track t violin\nA4:4"),
    ("section", "track t violin players=10\nA4:4"),
    ("guitar", "track t guitar=steel\nC:4=d.du.udu"),
    ("piano", "track t piano\n[C2 C3 G3 E4]:1 [G2 B3 D4 G4]:1 [A2 C4 E4 A4]:1 [F2 A3 C4 F4]:1"),
    ("piano-10", "track t piano\n[C2 G2 C3 E3 G3 C4 E4 G4 C5 E5]:1 [F2 C3 F3 A3 C4 F4 A4 C5 F5 A5]:1 [C2 G2 C3 E3 G3 C4 E4 G4 C5 E5]:1"),
    ("piano-pedal", "track t piano\n([C3 G3 E4]:0.25)x12\nautomate t.pno_pedal\n(1 R:0.2 0 R:0.05)x12"),
    // ten keys struck again while they ring, a quarter of a block later each time
    ("again-10", "track t piano\n([C2 G2 C3 E3 G3 C4 E4 G4 C5 E5]:0.503)x6\nautomate t.pno_pedal\n1"),
    ("piano-knobs", "track t piano\n([C2 C3 G3 E4]:0.5)x6\nautomate t.pno_detune\n1 8:3"),
    ("knobs-10", "track t piano\n([C2 G2 C3 E3 G3 C4 E4 G4 C5 E5]:0.5)x6\nautomate t.pno_detune\n1 8:3"),
    ("knobs-tune", "track t piano\n([C2 C3 G3 E4]:0.5)x6\nautomate t.pno_stretch\n0 2:3"),
    ("knobs-tune10", "track t piano\n([C2 G2 C3 E3 G3 C4 E4 G4 C5 E5]:0.5)x6\nautomate t.pno_stretch\n0 2:3"),
    ("knobs-ring", "track t piano\n([C2 C3 G3 E4]:0.5)x6\nautomate t.pno_decay\n1 2:3"),
    ("knobs-corda", "track t piano\n([C2 C3 G3 E4]:0.5)x6\nautomate t.pno_corda\n0 1:3"),
    ("drums", "track t kit=909 len=0.125\n([BD CH] CH [SD OH] CH [BD CP] CH [SD RS] CH)x4"),
    (
        "effects",
        "automate fuzz\n0.3\nautomate spring\n0.3\nautomate echo\n0.3\nautomate reverb_wet\n0.4\n\
         automate chorus_mode\n4\nautomate comp_in\n1\nautomate tape_wow\n0.3\nautomate tape_drive\n0.5\n\
         automate tape_age\n0.3\ntrack t\nC3:4",
    ),
    ("tape", "automate tape_drive\n0.5\ntrack t\nC3:4"),
    // the deck switched on, and its drive moving, while it plays
    ("tape-on", "automate tape_drive\n0 R:1.02 0.5:0.01@step\ntrack t\nC3:4"),
    ("tape-knob", "automate tape_drive\n0.2 0.6:4\ntrack t\nC3:4"),
    ("spectral", "track t spec_blur=0.6\nC3:4"),
    ("song", "songs/strobe-engine.song 174..184"),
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
