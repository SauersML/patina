//! The live engine never allocates once it is built: the audio callback may
//! not wait on the heap.
//! cargo test --test live_budget -- --nocapture
mod osc_wire;

use osc_wire::{message, Value};
use patina::{
    chorus::ChorusMode, drums::DRUM_CHANNEL, osc, oscillator::CircuitModel, song::PARAM_DEFS,
    voice_manager::VoiceManager,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    hint::black_box,
    time::Instant,
};

struct CountedAllocator;

// Per thread: the test harness allocates on its own
thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
}

fn count(allocations: usize, bytes: isize) {
    ALLOCATIONS.set(ALLOCATIONS.get() + allocations);
    LIVE_BYTES.set(LIVE_BYTES.get() + bytes);
}

unsafe impl GlobalAlloc for CountedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            count(1, layout.size() as isize);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(0, -(layout.size() as isize));
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, old: Layout, size: usize) -> *mut u8 {
        let new = System.realloc(ptr, old, size);
        if !new.is_null() {
            count(1, size as isize - old.size() as isize);
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: CountedAllocator = CountedAllocator;

#[test]
fn live_playback_never_allocates() {
    for rate in [48_000.0, 96_000.0] {
        let bytes_before = LIVE_BYTES.get();
        let start = Instant::now();
        let mut vm = VoiceManager::new(rate, 10);
        let startup = start.elapsed();
        let engine_bytes = LIVE_BYTES.get() - bytes_before;
        let allocations_before = ALLOCATIONS.get();
        let mut peak = 0.0f32;
        let mut fingerprint = 0u64;

        // Include the very first callback, then notes, stealing, sustain,
        // drum triggers and control automation. Do not warm allocation paths
        // before measuring: the first key press must also be allocation free.
        for block in 0..400 {
            if block % 12 == 1 {
                vm.note_on(48 + ((block / 12) % 24) as u8, 0.8);
                vm.note_on_channel(36, 0.7, DRUM_CHANNEL);
            }
            if block % 12 == 7 {
                vm.note_off(48 + ((block / 12) % 24) as u8);
            }
            vm.set_sustain_pedal(block % 96 < 72);
            vm.set_pitch_bend((block % 32) as f32 / 16.0 - 1.0);
            vm.set_filter_cutoff(500.0 + (block % 40) as f32 * 100.0);
            vm.set_filter_drive(0.1 + (block % 40) as f32 * 0.2);
            vm.set_hpf_cutoff(16.0 + (block % 40) as f32 * 10.0);
            vm.set_circuit(if block < 200 {
                CircuitModel::Moog
            } else {
                CircuitModel::Arp
            });
            vm.set_chorus_mode(match block / 50 % 5 {
                0 => ChorusMode::Off,
                1 => ChorusMode::I,
                2 => ChorusMode::II,
                3 => ChorusMode::III,
                _ => ChorusMode::IV,
            });
            for _ in 0..128 {
                let (l, r) = black_box(vm.render_next());
                assert!(l.is_finite() && r.is_finite());
                peak = peak.max(l.abs()).max(r.abs());
                fingerprint =
                    fingerprint.rotate_left(7) ^ ((l.to_bits() as u64) << 32 | r.to_bits() as u64);
            }
        }
        vm.set_sustain_pedal(false);
        for note in 0..128 {
            vm.note_off(note);
        }
        for _ in 0..rate as usize {
            black_box(vm.render_next());
        }
        let allocations = ALLOCATIONS.get() - allocations_before;
        let growth = LIVE_BYTES.get() - bytes_before - engine_bytes;
        assert!(peak > 0.001, "workload must produce audio");
        assert_eq!(allocations, 0, "live playback allocated");
        assert_eq!(growth, 0, "live playback grew the heap");
        println!(
            "{rate:.0} Hz / 10 voices: startup {:.2} ms, engine heap {engine_bytes} bytes, \
             playback allocations {allocations}, heap growth {growth} bytes, \
             audio fingerprint {fingerprint:016x}",
            startup.as_secs_f64() * 1000.0
        );
    }
}

/// Everything a sender can do reaches the audio callback without touching
/// the heap: notes, singing, drums, and every parameter it may name. (The
/// network thread that reads the packets may allocate.)
#[test]
fn playing_over_osc_never_allocates() {
    use Value::{F, I, S};
    let mut vm = VoiceManager::new(48_000.0, 10);
    let (mut player, mut reader) = osc::link(&mut vm);
    let mut play = |packet: &[u8], blocks: usize| {
        reader.packet(packet);
        let before = ALLOCATIONS.get();
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            player.start_block();
            for _ in 0..128 {
                player.step(&mut vm);
                let (l, r) = black_box(vm.render_next());
                assert!(l.is_finite() && r.is_finite());
                peak = peak.max(l.abs()).max(r.abs());
            }
        }
        (ALLOCATIONS.get() - before, peak)
    };
    let words = ["P-AH-T-IY1-N-AH.", "S-T-R-EH1-NG-K-TH-S", "L-AA1", "HH-AH-L-OW1?"];
    let mut peak = 0.0f32;
    for i in 0..60 {
        let note = F(45.3 + (i % 24) as f32);
        for packet in [
            message("/patina/on", &[I(i), note, F(0.9), S("pan"), F(-0.5)]),
            message("/patina/set", &[I(i), S("note"), F(50.0), S("cutoff"), F(900.0)]),
            message("/patina/drum", &[S("SD"), F(0.7)]),
            message("/patina/say", &[S(words[i as usize % 4]), I(50), F(0.9), F(0.02)]),
            message("/patina/off", &[I(i - 3)]),
        ] {
            let (allocations, heard) = play(&packet, 3);
            assert_eq!(allocations, 0, "a note allocated");
            peak = peak.max(heard);
        }
    }
    assert!(peak > 0.001, "workload must produce audio");
    let mut guilty = Vec::new();
    for def in PARAM_DEFS {
        let (lo, hi, _) = def.param.range();
        for value in [hi, lo, 0.5 * (lo + hi)] {
            for (address, args) in [
                ("/patina/param", vec![S(def.name), F(value)]),
                ("/patina/set", vec![I(59), S(def.name), F(value)]),
            ] {
                let (allocations, _) = play(&message(address, &args), 1);
                if allocations > 0 {
                    guilty.push(format!("{address} {} {value}", def.name));
                }
            }
        }
    }
    assert!(guilty.is_empty(), "allocated: {guilty:?}");
}
