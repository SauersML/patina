//! A pretend audio device: plays Patina in real time into a WAV while it
//! listens for OSC on port 9000. osc_ears OUT.wav SECONDS
use patina::{osc, voice_manager::VoiceManager};
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;
const BLOCK: usize = 512;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seconds: f64 = args[2].parse().unwrap();
    let mut vm = VoiceManager::new(RATE as f32, 10);
    vm.warm_up();
    let mut player = osc::listen("9000", &mut vm).unwrap();
    let blocks = (seconds * RATE as f64) as usize / BLOCK;
    let mut pcm: Vec<f32> = Vec::with_capacity(blocks * BLOCK * 2);
    let (start, mut late) = (Instant::now(), 0);
    for block in 0..blocks {
        let due = start + Duration::from_secs_f64((block * BLOCK) as f64 / RATE as f64);
        match due.checked_duration_since(Instant::now()) {
            Some(wait) => std::thread::sleep(wait),
            None => late += 1,
        }
        player.start_block();
        for _ in 0..BLOCK {
            player.step(&mut vm);
            let (l, r) = vm.render_next();
            pcm.extend([l, r]);
        }
    }
    let peak = pcm.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    let bad = pcm.iter().filter(|s| !s.is_finite()).count();
    println!("{}: peak {peak:.4}, {bad} not finite, {late} of {blocks} blocks late", args[1]);
    let gain = if peak > 0.0 { 0.89 / peak } else { 1.0 };
    let bytes = (pcm.len() * 2) as u32;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 4).to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    for s in pcm {
        wav.extend(((s * gain * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(&args[1], wav).unwrap();
}
