//! One patch, thirteen notes, raw samples: `whistle RATE SECONDS NOTE,NOTE,... < x.patch`
//! writes 32-bit stereo floats, note after note, each from a fresh engine.
use patina::voice_manager::VoiceManager;
use std::io::{Read, Write};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[1] == "build" {
        // how long a table takes when the first patch asks for it, and when the next one does
        for _ in 0..2 {
            let t = std::time::Instant::now();
            assert!(patina::wavetable::find("yawn").is_some());
            println!("table: {:.3} ms", t.elapsed().as_secs_f64() * 1e3);
        }
        return;
    }
    let (rate, secs): (f32, f32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    // `wobble HZ`: wt_pos goes 0..1..0 that often, a step every 1/700 s, as a lane sends it
    let wobble: f32 = text.lines().find_map(|l| l.strip_prefix("wobble ")).map_or(0.0, |v| v.parse().unwrap());
    let text: String = text.lines().filter(|l| !l.starts_with("wobble ")).map(|l| format!("{l}\n")).collect();
    let every = (rate / 700.0).round() as usize;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for note in a[3].split(',').map(|n| n.parse::<u8>().unwrap()) {
        let mut vm = VoiceManager::new(rate, 8);
        vm.warm_up();
        patina::patch::load(&mut vm, &text).unwrap();
        for _ in 0..(0.3 * rate) as usize {
            vm.render_next();
        }
        vm.note_on(note, 0.8);
        for i in 0..(secs * rate) as usize {
            if wobble > 0.0 && i % every == 0 {
                let x = (i / every) as f32 / 700.0 * wobble;
                patina::patch::apply(&mut vm, &format!("wt_pos {}", 2.0 * (x - x.round()).abs())).unwrap();
            }
            let (l, r) = vm.render_next();
            out.write_all(&l.to_le_bytes()).unwrap();
            out.write_all(&r.to_le_bytes()).unwrap();
        }
    }
}
