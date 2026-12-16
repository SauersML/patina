//! The slowest 64-frame block with six drums ringing: the 909 and the break
//! kit with room and dust all the way up. Every block's time is its fastest
//! of 25 equal rounds, so what is left is the engine's and not the machine's.
use patina::drums::{DrumMachine, DrumVoice, DrumVoice::*};
use std::time::Instant;

fn main() {
    let own: [DrumVoice; 6] = [Kick, Snare, Rim, Clap, ClosedHat, OpenHat];
    let breaks: [DrumVoice; 6] = [Kick, Snare, ClosedHat, OpenHat, Ride, Crash];
    for rate in [48_000.0f32, 96_000.0] {
        let budget = 64.0 / rate as f64 * 1e6;
        for (name, kit, pads) in [("909", 0.0, own), ("break kit", 1.0, breaks)] {
            // one second, all six struck again every tenth of it
            let blocks = (rate / 64.0) as usize;
            let mut fastest = vec![f64::MAX; blocks];
            for _ in 0..25 {
                let mut board = DrumMachine::new(rate);
                board.set_kit(kit);
                board.set_br_room(1.0);
                board.set_br_dust(1.0);
                for (n, best) in fastest.iter_mut().enumerate() {
                    if n % (blocks / 10) == 0 {
                        pads.iter().for_each(|&pad| board.trigger(pad, 1.0));
                    }
                    let start = Instant::now();
                    for _ in 0..64 {
                        std::hint::black_box(board.render_next());
                    }
                    *best = best.min(start.elapsed().as_secs_f64() * 1e6);
                }
            }
            let slowest = fastest.iter().copied().fold(0.0, f64::max);
            let mean = fastest.iter().sum::<f64>() / blocks as f64;
            println!(
                "{name} at {rate} Hz: slowest block {slowest:.1} us, mean {mean:.1} us; a block lasts {budget:.0} us, so {:.1} % at worst",
                100.0 * slowest / budget
            );
        }
    }
}
