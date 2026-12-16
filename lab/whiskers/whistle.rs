//! One patch, thirteen notes, raw samples: `whistle RATE SECONDS NOTE,NOTE,... < x.patch`
//! writes 32-bit stereo floats, note after note, each from a fresh engine.
use patina::voice_manager::VoiceManager;
use std::io::{Read, Write};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (rate, secs): (f32, f32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for note in a[3].split(',').map(|n| n.parse::<u8>().unwrap()) {
        let mut vm = VoiceManager::new(rate, 8);
        vm.warm_up();
        patina::patch::load(&mut vm, &text).unwrap();
        for _ in 0..(0.3 * rate) as usize {
            vm.render_next();
        }
        vm.note_on(note, 0.8);
        for _ in 0..(secs * rate) as usize {
            let (l, r) = vm.render_next();
            out.write_all(&l.to_le_bytes()).unwrap();
            out.write_all(&r.to_le_bytes()).unwrap();
        }
    }
}
