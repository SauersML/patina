//! What 64 samples cost while ONE plate is struck hard, on one thread:
//! cargo run --release --no-default-features --example one_plate -- TAKES
//! The plate is at rest, and is struck again 53 ms later while it rings. Per 64 samples it prints the quickest of TAKES, in nanoseconds:
//! `BLOCKS case ns ns ns ...`. The blows themselves (`note_on`) aren't timed.
use patina::plate::{ritz::PLATE_MODES, Metal, PlateInstrument, PlateSpec};
use std::{hint::black_box, time::Instant};

const STEP: usize = 64;
const STEPS: usize = 40; // from blow to blow

fn main() {
    let takes: usize = std::env::args().nth(1).and_then(|t| t.parse().ok()).expect("one_plate TAKES");
    let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: None, modes: PLATE_MODES };
    let keys: [(&str, u8); 6] = [("A0", 21), ("A1", 33), ("A2", 45), ("C4", 60), ("A4", 69), ("A5", 81)];
    for (name, key) in keys {
        for hard in [0.2, 0.35, 0.5] {
            let mut quickest = vec![f64::INFINITY; 2 * STEPS];
            let mut peak = 0.0f32;
            for _ in 0..takes {
                let mut plate = PlateInstrument::new(&spec, 48_000.0);
                plate.p.hard = hard;
                for (i, best) in quickest.iter_mut().enumerate() {
                    if i % STEPS == 0 {
                        plate.note_on(key, 440.0 * ((key as f64 - 69.0) / 12.0).exp2(), 0.8);
                    }
                    let start = Instant::now();
                    for _ in 0..STEP {
                        let (l, r) = black_box(plate.render(0.0));
                        peak = peak.max(l.abs()).max(r.abs());
                    }
                    *best = best.min(start.elapsed().as_secs_f64() * 1e9);
                }
            }
            assert!(peak.is_finite() && peak > 1e-6, "{name}/{hard}: silent or broken");
            let list: Vec<String> = quickest.iter().map(|ns| format!("{ns:.0}")).collect();
            println!("BLOCKS {name}/{hard} {}", list.join(" "));
        }
    }
}
