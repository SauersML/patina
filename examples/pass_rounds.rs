//! Lab only, never merged. How long the first block's catching up takes when
//! the OSC queue and the channel behind it are full: 2000 actions.
#[path = "../tests/osc_wire/mod.rs"]
mod osc_wire;
use osc_wire::{message, Value};
use patina::{
    osc,
    voice_manager::{VoiceManager, OSC_VOICES},
};
use std::{hint::black_box, time::Instant};

fn main() {
    use Value::{F, I};
    let name = std::env::args().nth(1).unwrap_or_default();
    for (cards, seconds) in [(10, 0.001f32), (32, 0.001), (32, 2.0)] {
        let mut vm = VoiceManager::new(48_000.0, cards);
        let (mut player, mut reader) = osc::link(&mut vm);
        let (mut alone, mut block) = (Vec::new(), Vec::new());
        for _ in 0..200 {
            for n in 0..1000 {
                reader.packet(&message("/patina/play", &[I(40 + n % 40), F(0.9), F(seconds)]));
                if n == 499 {
                    player.start_block();
                }
            }
            let from = Instant::now();
            player.pass(&mut vm);
            alone.push(from.elapsed().as_secs_f64() * 1e6);
            player.start_block();
            for _ in 0..64 {
                player.step(&mut vm);
                black_box(vm.render_next());
            }
            block.push(from.elapsed().as_secs_f64() * 1e6);
        }
        alone.sort_by(f64::total_cmp);
        block.sort_by(f64::total_cmp);
        let late = block.iter().filter(|us| **us > 1333.3).count();
        println!(
            "PASS {name}, {OSC_VOICES} voices, {cards} cards, notes of {seconds} s | alone {:.0}, {:.0}, {:.0} | with the block {:.0}, {:.0}, {:.0} | {late} of 200 late",
            alone[0], alone[100], alone[199], block[0], block[100], block[199],
        );
    }
}
