//! `patina tune` without the desktop app's features, for CI and headless
//! machines:
//!
//!   cargo run --release --no-default-features --example tune -- take.wav [options]
//!
//! `--voicing take.wav` instead prints, every 5 s, what the tracker hears:
//! the share of frames voiced, the mean voicing probability and level of
//! the frames above -50 dB, and the notes that start there.
use patina::tune;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = if args.first().map(String::as_str) == Some("--voicing") {
        voicing(&args[1])
    } else {
        tune::cli::cli(&args)
    };
    if let Err(e) = r {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn voicing(path: &str) -> Result<(), String> {
    let take = patina::sampler::load_wav_stereo(path).map_err(|e| e.to_string())?;
    let an = tune::analyze(&tune::mono_of(&take.left, &take.right), take.rate);
    let tr = &an.track;
    let per = (5.0 / tr.hop).round() as usize;
    println!("   from  voiced  prob(>-50dB)  level   notes");
    for w in (0..tr.len()).step_by(per) {
        let e = (w + per).min(tr.len());
        let voiced = (w..e).filter(|&j| tr.voiced(j)).count();
        let loud: Vec<usize> = (w..e).filter(|&j| tr.level_db[j] > -50.0).collect();
        let mean = |f: &dyn Fn(usize) -> f64| {
            if loud.is_empty() {
                f64::NAN
            } else {
                loud.iter().map(|&j| f(j)).sum::<f64>() / loud.len() as f64
            }
        };
        let notes = an.notes.iter().filter(|n| n.a >= w && n.a < e).count();
        println!(
            "{:7.1}  {:5.0}%  {:5.2} ({:3.0}%)  {:5.1}  {:5}",
            w as f64 * tr.hop,
            100.0 * voiced as f64 / (e - w) as f64,
            mean(&|j| tr.voiced_prob[j]),
            100.0 * loud.len() as f64 / (e - w) as f64,
            mean(&|j| tr.level_db[j]),
            notes
        );
    }
    let long = an.notes.iter().filter(|n| n.len() >= 5.9).count();
    println!(
        "{} notes, {} runs, {} notes at the 6 s cap",
        an.notes.len(),
        an.runs.len(),
        long
    );
    Ok(())
}
