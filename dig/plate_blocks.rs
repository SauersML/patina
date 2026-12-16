//! What 64 samples cost while eight plates are struck hard at once, on one thread:
//! cargo run --release --no-default-features --example plate_blocks -- TAKES
//! Eight plates at rest are struck together, and struck again 53 ms later while they ring. Per 64 samples it prints the quickest of
//! TAKES, in nanoseconds: `BLOCKS case ns ns ns ...`. The blows themselves (`note_on`) aren't timed.
use patina::plate::{ritz::PLATE_MODES, Metal, PlateInstrument, PlateSpec};
use std::{hint::black_box, time::Instant};

const STEP: usize = 64;
const STEPS: usize = 40; // from blow to blow

fn main() {
    let takes: usize = std::env::args().nth(1).and_then(|t| t.parse().ok()).expect("plate_blocks TAKES");
    let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: None, modes: PLATE_MODES };
    // the lowest key, and the mallet: the softer, the longer its blow
    let cases: [(&str, u8, f64); 5] = [("A0-E1/0.35", 21, 0.35), ("A1-E2/0.2", 33, 0.2), ("A1-E2/0.35", 33, 0.35), ("A1-E2/0.5", 33, 0.5), ("A3-E4/0.35", 57, 0.35)];
    for (name, low, hard) in cases {
        let mut quickest = vec![f64::INFINITY; 2 * STEPS];
        let mut peak = 0.0f32;
        for _ in 0..takes {
            let mut plates = PlateInstrument::new(&spec, 48_000.0);
            plates.p.hard = hard;
            for (i, best) in quickest.iter_mut().enumerate() {
                if i % STEPS == 0 {
                    for key in low..low + 8 {
                        plates.note_on(key, 440.0 * ((key as f64 - 69.0) / 12.0).exp2(), 0.8);
                    }
                }
                let start = Instant::now();
                for _ in 0..STEP {
                    let (l, r) = black_box(plates.render(0.0));
                    peak = peak.max(l.abs()).max(r.abs());
                }
                *best = best.min(start.elapsed().as_secs_f64() * 1e9);
            }
        }
        assert!(peak.is_finite() && peak > 1e-3, "{name}: silent or broken");
        let list: Vec<String> = quickest.iter().map(|ns| format!("{ns:.0}")).collect();
        println!("BLOCKS {name} {}", list.join(" "));
    }
}
