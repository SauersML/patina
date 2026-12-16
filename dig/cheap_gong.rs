//! One plate struck hard, on one thread, in blocks of 64 samples.
//!   cheap_gong time TAKES     nanoseconds, the quickest of TAKES
//!   cheap_gong sound FILE     what 156 blows sound like, as 32-bit floats
//! Each case is struck, and struck again 53 ms later while it rings. `first`: the track's first note, which also works out where it is struck and
//! heard. `own`: the same in a song that sets its own places. `later`: a blow on a plate at rest after a note has been there. Per case:
//!   BLOCKS case ns ...   every block of 64 samples, without the blow itself (`note_on`)
//!   BLOWS case ns ns     the two blows alone
//!   BOTH case ns ns      a blow and the block after it, in one go
use patina::plate::{ritz::PLATE_MODES, Metal, PlateInstrument, PlateSpec};
use std::{hint::black_box, io::Write, time::Instant};

const STEP: usize = 64;
const STEPS: usize = 40; // from blow to blow

fn hz(key: u8) -> f64 {
    440.0 * ((key as f64 - 69.0) / 12.0).exp2()
}

fn plate(hard: f64) -> PlateInstrument {
    let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: None, modes: PLATE_MODES };
    let mut plate = PlateInstrument::new(&spec, 48_000.0);
    plate.p.hard = hard;
    plate
}

fn time(takes: usize) {
    let keys: [(&str, u8); 6] = [("A0", 21), ("A1", 33), ("A2", 45), ("C4", 60), ("A4", 69), ("A5", 81)];
    for when in ["first", "own", "later"] {
        for (name, key) in keys {
            for hard in [0.2, 0.35, 0.5] {
                let mut blocks = vec![f64::INFINITY; 2 * STEPS];
                let (mut blows, mut both) = ([f64::INFINITY; 2], [f64::INFINITY; 2]);
                let mut peak = 0.0f32;
                for _ in 0..takes {
                    let mut plate = plate(hard);
                    if when == "own" {
                        (plate.p.x, plate.p.spread) = (0.4, 0.8);
                    }
                    if when == "later" {
                        // (a note without a blow: the plate is placed, found still, and let go)
                        plate.note_on(key, hz(key) * 1.5, 0.0);
                        plate.render(0.0);
                        plate.note_off(key);
                        assert!(plate.is_silent());
                    }
                    for i in 0..2 * STEPS {
                        let start = Instant::now();
                        if i % STEPS == 0 {
                            plate.note_on(key, hz(key), 0.8);
                        }
                        let struck = Instant::now();
                        for _ in 0..STEP {
                            let (l, r) = black_box(plate.render(0.0));
                            peak = peak.max(l.abs()).max(r.abs());
                        }
                        let end = Instant::now();
                        let ns = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e9;
                        blocks[i] = blocks[i].min(ns(struck, end));
                        if i % STEPS == 0 {
                            blows[i / STEPS] = blows[i / STEPS].min(ns(start, struck));
                            both[i / STEPS] = both[i / STEPS].min(ns(start, end));
                        }
                    }
                }
                // (without the burst's repair a peak may be endless)
                assert!(peak > 1e-6, "{name}/{hard}: silent");
                let list = |v: &[f64]| v.iter().map(|ns| format!("{ns:.0}")).collect::<Vec<_>>().join(" ");
                println!("BLOCKS {when}/{name}/{hard} {}", list(&blocks));
                println!("BLOWS {when}/{name}/{hard} {}", list(&blows));
                println!("BOTH {when}/{name}/{hard} {}", list(&both));
            }
        }
    }
}

fn sound(path: &str) {
    let mut out = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    for key in (21..=93).step_by(6) {
        for hard in [0.1, 0.35, 0.5, 0.8] {
            for vel in [0.3, 0.8, 1.0] {
                let mut plate = plate(hard);
                let mut peak = 0.0f32;
                for i in 0..9600 {
                    if i == 0 || i == 2560 {
                        plate.note_on(key, hz(key), vel);
                    }
                    let (l, r) = plate.render(0.0);
                    peak = peak.max(l.abs()).max(r.abs());
                    out.write_all(&l.to_le_bytes()).unwrap();
                    out.write_all(&r.to_le_bytes()).unwrap();
                }
                assert!(peak > 1e-6, "key {key}, hard {hard}, {vel}: silent");
                println!("NOTE {key}/{hard}/{vel} {peak:e}");
            }
        }
    }
    out.flush().unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match (args.get(1).map(String::as_str), args.get(2)) {
        (Some("time"), Some(takes)) => time(takes.parse().unwrap()),
        (Some("sound"), Some(path)) => sound(path),
        _ => panic!("cheap_gong time TAKES | sound FILE"),
    }
}
