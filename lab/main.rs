//! The lab's one binary: `patina-lab bounce ...` and `patina-lab tune ...`
//! are the examples of those names, linked once (whole-program LTO is slow).
mod bounce;
mod tune;

fn main() {
    let done = match std::env::var("LAB").as_deref() {
        Ok("tune") => Ok(tune::main()),
        Ok("cost") => Ok(cost()),
        _ => bounce::main(),
    };
    if let Err(e) = done {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/// What a hit costs: half a second of a 48 kHz board after each trigger,
/// the best of nine rounds of forty hits, with an idle board to subtract.
fn cost() {
    use patina::drums::{DrumMachine, DrumVoice};
    let round = |voice: Option<DrumVoice>| {
        let mut best = f64::MAX;
        for _ in 0..9 {
            let mut board = DrumMachine::new(48000.0);
            let start = std::time::Instant::now();
            for _ in 0..40 {
                if let Some(v) = voice {
                    board.trigger(v, 1.0);
                }
                for _ in 0..24000 {
                    std::hint::black_box(board.render_next());
                }
            }
            best = best.min(start.elapsed().as_secs_f64() / 40.0);
        }
        best * 1e6
    };
    let idle = round(None);
    print!("idle board {idle:.0} us per half second; per hit on top of it:");
    for name in std::env::args().skip(1).filter(|a| !a.starts_with('-') && a.parse::<u32>().is_err()) {
        if let Some(v) = DrumVoice::from_name(&name) {
            print!("  {name} {:.0} us", round(Some(v)) - idle);
        }
    }
    println!();
}
