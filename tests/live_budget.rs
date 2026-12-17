//! The live engine never allocates once it is built: the audio callback may
//! not wait on the heap.
//! cargo test --test live_budget -- --nocapture
mod osc_wire;

use osc_wire::{message, Value};
use patina::{
    additive::{AdditiveInstrument, PartialSet},
    body::{Body, BodyKind},
    chorus::ChorusMode,
    drums::DRUM_CHANNEL,
    growl::{GrowlInstrument, GrowlSpec},
    guitar::{DampHow, FretMove, GtrEvent, GuitarInstrument, GuitarSpec},
    keys,
    macros::Wiring,
    osc,
    oscillator::CircuitModel,
    piano::{PianoInstrument, PianoSpec, Preset},
    song::{params_from_patch, parse_song_text, Param, Player, PARAM_DEFS},
    stand::Block,
    voice_manager::VoiceManager,
    watch,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    hint::black_box,
    sync::atomic::Ordering,
    time::{Duration, Instant},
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
    for (rate, voices) in [(48_000.0, 10), (96_000.0, 10), (48_000.0, 20)] {
        let bytes_before = LIVE_BYTES.get();
        let start = Instant::now();
        let mut vm = VoiceManager::new(rate, voices);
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
            "{rate:.0} Hz / {voices} voices: startup {:.2} ms, engine heap {engine_bytes} bytes, \
             playback allocations {allocations}, heap growth {growth} bytes, \
             audio fingerprint {fingerprint:016x}",
            startup.as_secs_f64() * 1000.0
        );
    }
}

/// One key at a time always takes the same voice card. If that one breaks,
/// the next note is heard all the same, and mending the card at its note-on
/// doesn't allocate.
#[test]
fn a_broken_card_plays_its_next_note() {
    let mut vm = VoiceManager::new(48_000.0, 10);
    vm.set_reverb_wet(0.0);
    vm.set_release(0.01);
    vm.set_osc_level(1, 0.5);
    let before = ALLOCATIONS.get();
    // the peak of a note's last 50 ms; the card is idle again after it
    let mut play = |key: u8, breaks: bool| {
        vm.note_on(key, 0.9);
        let mut peak = 0.0f32;
        for i in 0..9_600 {
            if breaks && i == 4_800 {
                vm.set_osc_level(1, f32::NAN);
            }
            if breaks && i == 4_801 {
                vm.set_osc_level(1, 0.5);
            }
            let (l, r) = black_box(vm.render_next());
            assert!(l.is_finite() && r.is_finite());
            if i >= 7_200 {
                peak = peak.max(l.abs()).max(r.abs());
            }
        }
        vm.note_off(key);
        for _ in 0..24_000 {
            black_box(vm.render_next());
        }
        peak
    };
    let (whole, broken, next) = (play(45, false), play(45, true), play(45, false));
    assert!(whole > 0.001 && broken < 0.1 * whole, "the card did not break: {whole}, {broken}");
    assert!(next > 0.5 * whole, "the note after it: {next}, before it {whole}");
    assert_eq!(ALLOCATIONS.get() - before, 0, "a note-on allocated");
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
    // Between two outputs time passes without a block. The new one's first
    // block catches up on the audio thread, however much there was.
    for i in 100..400 {
        reader.packet(&message("/patina/play", &[I(40 + i % 40), F(0.9), F(0.001)]));
        reader.packet(&message("/patina/say", &[S(words[i as usize % 4]), I(50), F(0.9), F(0.001)]));
        reader.packet(&message("/patina/drum", &[S("SD"), F(0.7)]));
        reader.packet(&message("/patina/on", &[I(i), I(60)]));
        if i % 50 == 49 {
            let before = ALLOCATIONS.get();
            player.pass(&mut vm);
            assert_eq!(ALLOCATIONS.get() - before, 0, "catching up allocated");
        }
    }
}

/// `--watch`: a saved song takes over while keys are held, and the audio
/// callback asks for no memory. (The thread that reads the file may.)
#[test]
fn a_saved_song_takes_over_without_allocating() {
    const TEXT: &str = "bpm 120\ntail 1\ntrack organ additive\n(A2:4)x40\n";
    let path = std::env::temp_dir().join(format!("patina-budget-{}.song", std::process::id()));
    let name = path.to_str().unwrap();
    std::fs::write(&path, TEXT).unwrap();
    let seen = watch::look(name);
    let mut song = parse_song_text(TEXT).unwrap();
    let sounds = keys::twins(&mut song, "organ").unwrap();
    let offers: Vec<_> = sounds.iter().map(|s| s.offer.clone()).collect();
    let mut relay = watch::follow(name, Some(seen), None, &song, &offers, 48_000.0, 10);
    let mut vm = VoiceManager::new(48_000.0, 10);
    let mut player = Player::new(&mut vm, song);
    keys::open(sounds, &mut vm);
    player.cue().store(true, Ordering::Relaxed);
    // (somebody picks another sound with macros in every block, so the last one
    // comes to the new engine in the callback)
    let sound = |start: usize| format!("macro far=0.{start:02} wheel gain=1..0.4 cutoff=4000..300\n");
    let picked: Vec<Wiring> = (0..100).map(|start| Wiring::of_patch(&sound(start)).unwrap()).collect();
    vm.set_macros(0, picked[0]);
    let block = Block::read("synth tone\nout = saw(pitch)\n", 48_000.0).unwrap().0;
    // at half the tempo the same beat is at twice the time
    std::fs::write(&path, TEXT.replace("120", "60")).unwrap();
    let (began, before) = (Instant::now(), ALLOCATIONS.get());
    vm.set_sustain_pedal(true);
    vm.note_on(45, 0.8);
    vm.note_on(52, 0.8);
    vm.note_off(52);
    // (a key on the panel's place, where the window has put a synth block)
    vm.play_keys_on(0);
    assert!(vm.play_block(block).is_none());
    vm.note_on(60, 0.8);
    let mut blocks_left = usize::MAX;
    while blocks_left > 0 {
        let place = player.frame();
        // (and turns two knobs, at the moment of the change too)
        let turn = (place / 480 % 100) as usize;
        vm.set_macros(0, picked[turn]);
        vm.set_volume(0.3 + 0.001 * turn as f32);
        vm.set_channel_param(0, Param::Macro1, 0.001 * turn as f32);
        for _ in 0..480 {
            player.step(&mut vm);
            let out = vm.render_next();
            black_box(relay.cross(&mut player, &mut vm, out));
        }
        assert!(vm.params.wiring == picked[turn], "the macros are gone");
        blocks_left -= 1;
        if player.frame() > place + 480 {
            // (long enough for the old engine to go back)
            blocks_left = 20;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "the new text never came");
        // like a sound card, which wants 10 ms of sound every 10 ms
        std::thread::sleep(Duration::from_millis(10));
    }
    let allocations = ALLOCATIONS.get() - before;
    let held: Vec<_> = vm.keys_held().map(|k| (k.note, k.on_pedal)).collect();
    assert_eq!(held, [(45, false), (52, true), (60, false)]);
    assert_eq!(vm.block().unwrap().synth().name, "tone");
    assert_eq!(allocations, 0, "the change allocated");
    drop(relay);
    std::fs::remove_file(&path).unwrap();
}

/// The window sends the song to another place, gives it a new text, stops it and
/// starts it with the old one, and the audio callback asks for no memory.
#[test]
fn a_song_sent_elsewhere_takes_over_without_allocating() {
    const TEXT: &str = "bpm 120\ntail 1\ntrack organ additive\n(A2:4)x40\n";
    let song = || parse_song_text(TEXT).unwrap();
    let first = song();
    let mut relay = watch::follow("", None, None, &first, &[], 48_000.0, 10);
    let line = relay.line();
    let mut vm = VoiceManager::new(48_000.0, 10);
    let mut player = Player::new(&mut vm, first);
    let wishes: [&dyn Fn(); 4] = [
        &|| line.play(song(), Some(10.0)),
        &|| line.say(TEXT.replace("A2", "C3"), None),
        &|| line.play(song(), None),
        &|| line.say(TEXT.into(), Some(1.0)),
    ];
    for (n, wish) in wishes.iter().enumerate() {
        wish();
        let (began, mut allocations) = (Instant::now(), 0);
        let answer = loop {
            let before = ALLOCATIONS.get();
            for _ in 0..480 {
                player.step(&mut vm);
                let out = vm.render_next();
                black_box(relay.cross(&mut player, &mut vm, out));
            }
            allocations += ALLOCATIONS.get() - before;
            if let Some(answer) = line.answer() {
                break answer;
            }
            assert!(began.elapsed() < Duration::from_secs(60), "it never came");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!((answer, allocations), (Ok(()), 0), "wish {n}");
    }
}

/// New tracks join the engine that plays, change their sound and go again, and the
/// audio callback asks for no memory: not for them, nor for their first notes.
#[test]
fn new_tracks_join_without_allocating() {
    const TEXT: &str = "bpm 120\ntail 1\ntrack organ additive\n(A2:4)x40\n";
    let first = parse_song_text(TEXT).unwrap();
    let mut relay = watch::follow("", None, None, &first, &[], 48_000.0, 10);
    let line = relay.line();
    let mut vm = VoiceManager::new(48_000.0, 10);
    let mut player = Player::new(&mut vm, first);
    player.cue().store(true, Ordering::Relaxed);
    let bass = "track bass gain=0.5 reverb_send=0.2\n(A1:0.25)x256\n";
    let more = "track beat kit=909 comp=-12\n(BD:0.25)x256\ntrack bar modal=bar duck=0.5 duck_from=bass\n(A4:0.25)x256\n";
    let texts = [
        format!("{TEXT}{bass}"),
        format!("{TEXT}{bass}{more}"),
        format!("{TEXT}{}{more}bus low tracks=bass gain=0.8\n", bass.replace("track bass", "track bass patch=heartbass")),
        TEXT.to_string(),
        TEXT.replace("additive", "additive eq_low=3 comp=-20 dist=0.2 stereo=0.5 reverb_send=0.2"),
        format!("{TEXT}automate organ.stutter\n16\nautomate organ.comp\n-12\nautomate reverse\n1\n"),
        format!("{TEXT}automate organ.stutter\n16\nautomate organ.tape_stop\n0 >150 2\nautomate organ.comp\n-12\nautomate reverse\n1\n"),
        format!("{TEXT}automate organ.stutter\n16\nautomate organ.tape_stop\n2\nautomate organ.comp\n-12\nautomate reverse\n1\n"),
    ];
    for text in texts {
        line.say(text.clone(), None);
        let (began, mut allocations, mut blocks_left) = (Instant::now(), 0, usize::MAX);
        while blocks_left > 0 {
            let before = ALLOCATIONS.get();
            for _ in 0..480 {
                player.step(&mut vm);
                let out = vm.render_next();
                black_box(relay.cross(&mut player, &mut vm, out));
            }
            allocations += ALLOCATIONS.get() - before;
            blocks_left -= 1;
            if let Some(answer) = line.answer() {
                assert_eq!(answer, Ok(()));
                // (long enough for each of them to play)
                blocks_left = 30;
            }
            assert!(began.elapsed() < Duration::from_secs(60), "it never came");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(allocations, 0, "{text}");
    }
}

/// Notes land on every key of a piano while its knobs turn: each key at the
/// farthest pitches a song can ask of it, with the tuner's stretch at either
/// end. (Close pitches in one chord take the nearest free keys, a dozen away
/// at most.)
#[test]
fn a_piano_never_allocates_while_it_plays() {
    let mut piano = PianoInstrument::new(&PianoSpec { preset: Preset::Grand, temper: None }, 48_000.0);
    let (before, mut peak) = (ALLOCATIONS.get(), 0.0f32);
    for block in 0..4 * 88usize {
        let (round, key) = (block / 88, block % 88);
        let mut turn = |knob: Param, t: f32| {
            let (lo, hi, _) = knob.range();
            piano.set_param(knob, lo + (hi - lo) * t);
        };
        turn(Param::PnoDetune, (block % 5) as f32 / 4.0);
        turn(Param::PnoDecay, (block % 7) as f32 / 6.0);
        turn(Param::PnoCorda, (block % 3) as f32 / 2.0);
        turn(Param::PnoPedal, (block % 2) as f32);
        turn(Param::PnoStretch, ((round / 2 + key) % 2) as f32);
        let cents = if (round + key) % 2 == 0 { 1250.0 } else { -1250.0 };
        piano.note_on(21 + key as u8, cents, 0.8);
        if block % 22 == 21 {
            (0..128).for_each(|key| piano.note_off(key));
        }
        for _ in 0..128 {
            let (l, r) = black_box(piano.render());
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
        }
    }
    assert!(peak > 0.001, "workload must produce audio");
    assert_eq!(ALLOCATIONS.get() - before, 0, "the piano allocated while it played");
}

/// A guitar strums, picks, hammers on, slides, bends and mutes in the callback.
#[test]
fn a_guitar_never_allocates_while_it_plays() {
    let spec = GuitarSpec {
        preset: patina::guitar::presets::Preset::Steel,
        tuning: [64.0, 59.0, 55.0, 50.0, 45.0, 40.0],
        capo: 0,
        gauge6: Default::default(),
        mics: None,
        body_size: 1.0,
        human: Default::default(),
    };
    let mut guitar = GuitarInstrument::new(&spec, 48_000.0);
    let (before, mut peak) = (ALLOCATIONS.get(), 0.0f32);
    for beat in 0..60usize {
        let s = (beat % 6) as u8;
        let fret = (beat % 9) as f32;
        guitar.set_param(Param::GtrPalm, (beat % 4) as f32 / 6.0);
        guitar.set_param(Param::GtrSqueak, (beat % 3) as f32 / 2.0);
        match beat % 5 {
            0 => guitar.event(&GtrEvent::Strum { frets: [Some(fret), Some(1.0), Some(0.0), Some(2.0), Some(3.0), None], vel: 0.8, up: beat % 2 == 0, top: 6, chuck: beat % 15 == 0, stroke: Default::default() }),
            1 => guitar.event(&GtrEvent::Fret { s, fret: fret + 2.0, how: FretMove::Hammer }),
            2 => guitar.event(&GtrEvent::Slide { s, fret: fret + 1.0, secs: 0.05 }),
            3 => {
                guitar.event(&GtrEvent::Fret { s, fret: 0.0, how: FretMove::Place });
                guitar.event(&GtrEvent::Pluck { s, vel: 0.7, up: false, dead: false, harm: Some(12.0), palm: 0.0, stroke: Default::default() });
            }
            _ => guitar.event(&GtrEvent::Bend { s, semis: 1.0, secs: 0.03 }),
        }
        // (not over a harmonic: the finger would come down under it)
        if beat % 5 != 3 {
            guitar.note_on(52 + (beat * 7 % 24) as u8, 0.0, 0.6);
        }
        if beat % 6 == 5 {
            guitar.event(&GtrEvent::Damp { s: 255, how: DampHow::Palm });
        }
        for _ in 0..1_000 {
            let (l, r) = black_box(guitar.render());
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
        }
    }
    assert!(peak > 0.001, "workload must produce audio");
    assert_eq!(ALLOCATIONS.get() - before, 0, "the guitar allocated while it played");
}

/// A track is carried from a room into a cathedral, slowly, then back and in
/// again at a leap: no body it comes to asks for memory.
#[test]
fn a_morph_into_a_cathedral_never_allocates() {
    let mut body = Body::new(48_000.0, BodyKind::Room, Some(BodyKind::Cathedral));
    let (before, mut peak) = (ALLOCATIONS.get(), 0.0f32);
    for i in 0..4 * 48_000 {
        let seconds = i as f32 / 48_000.0;
        body.set_morph(match seconds {
            s if s < 2.0 => s / 2.0,
            s if s < 3.0 => 0.0,
            _ => 1.0,
        });
        let x = ((i * 7919) % 1013) as f32 / 506.0 - 1.0;
        let (l, r) = black_box(body.process(x, x));
        assert!(l.is_finite() && r.is_finite());
        peak = peak.max(l.abs()).max(r.abs());
    }
    assert!(peak > 0.001, "workload must produce audio");
    assert_eq!(ALLOCATIONS.get() - before, 0, "a morph allocated while it played");
}

/// Additive notes held still, bent and let go in the callback. Held still is
/// the case that counts: a block then ends on the spectrum it began with.
#[test]
fn an_additive_note_held_still_never_allocates() {
    let mut additive = AdditiveInstrument::new(48_000.0, PartialSet::harmonic());
    let (before, mut peak) = (ALLOCATIONS.get(), 0.0f32);
    for (key, hz) in [(45, 110.0), (52, 164.8)] {
        additive.note_on(key, hz, 0.8);
        for i in 0..48_000 {
            if i == 40_000 {
                additive.bend(key, 2.0, 0.1, 1.0);
            }
            let (l, r) = black_box(additive.render());
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
        }
        additive.note_off(key);
    }
    assert!(peak > 0.001, "workload must produce audio");
    assert_eq!(ALLOCATIONS.get() - before, 0, "a held note allocated");
}

/// A macro turned under a held note, by hand and by the wheel, on the panel
/// and on a track, whatever knob it moves. The panel's macros come and go
/// while notes sound. A track has its own before the song plays, and its strip
/// what they need.
#[test]
fn a_macro_turned_under_a_held_note_never_allocates() {
    let mut vm = VoiceManager::new(48_000.0, 10);
    // (as many as the engine's list of macros has room for from the start)
    for channel in 1..=4 {
        let patch = "sustain 1\nmacro open wheel cutoff=300..4000 resonance=0..1\n";
        vm.set_channel_params(channel, params_from_patch(patch).unwrap());
    }
    // (a track's first note asks for its list of keys, whatever moves)
    vm.note_on_channel(57, 0.7, 1);
    vm.note_off_channel(57, 1);
    let (mut guilty, mut knobs, mut peak) = (Vec::new(), [0, 0], 0.0f32);
    for def in PARAM_DEFS {
        let (lo, hi) = def.param.accepts();
        // (from the middle, where a strip may still do without what the ends need)
        let line = format!("macro m=0.5 wheel {}={lo}..{hi}", def.name);
        let (panel, mut track) = (Wiring::of_patch(&line), Wiring::default());
        if track.add(&line).is_err() {
            continue; // (a knob that no macro can move)
        }
        knobs[0] += panel.is_ok() as usize;
        knobs[1] += 1;
        vm.set_macros(1, track);
        let panel = panel.unwrap_or_default();
        let before = ALLOCATIONS.get();
        vm.note_on(50, 0.7);
        vm.note_on_channel(57, 0.7, 1);
        vm.set_macros(0, panel);
        for at in [0.0, 1.0, 0.4] {
            vm.set_channel_param(0, Param::Macro1, at);
            vm.set_channel_param(1, Param::Macro1, at);
            vm.set_mod_wheel(0.5 * at);
            vm.set_song_mod_wheel(0.5 * at);
            // (all the way to 1, where a compressor is out)
            let samples = if at == 1.0 { 2_400 } else { 400 };
            for _ in 0..samples {
                let (l, r) = black_box(vm.render_next());
                assert!(l.is_finite() && r.is_finite(), "{}", def.name);
                peak = peak.max(l.abs()).max(r.abs());
            }
        }
        vm.set_macros(0, Wiring::default());
        // (so that the next one starts in the middle)
        vm.set_mod_wheel(0.0);
        vm.set_song_mod_wheel(0.0);
        vm.note_off(50);
        vm.note_off_channel(57, 1);
        let allocations = ALLOCATIONS.get() - before;
        if allocations > 0 {
            guilty.push(format!("{}: {allocations}", def.name));
        }
    }
    println!("knobs on a macro, in a patch and in a song: {knobs:?}");
    assert!(knobs[0] > 50 && knobs[1] > knobs[0] + 20, "only {knobs:?} knobs on a macro");
    assert!(peak > 0.001, "workload must produce audio");
    assert!(guilty.is_empty(), "allocated: {guilty:?}");
}

/// A plug-in is handed a preset on its audio thread, macros and all, and the
/// first of them may be the first to touch the panel's strip.
#[test]
fn the_first_macros_on_the_panel_never_allocate() {
    let patch = "macro far wheel gain=1..0.4 pan=0..0.5 reverb_send=0..1 cutoff=4000..300\n";
    let wiring = Wiring::of_patch(patch).unwrap();
    let mut vm = VoiceManager::new(48_000.0, 8);
    let (before, mut peak) = (ALLOCATIONS.get(), 0.0f32);
    for wiring in [wiring, Wiring::default(), wiring] {
        vm.set_macros(0, wiring);
        vm.note_on(50, 0.7);
        for at in [1.0, 0.3] {
            vm.set_channel_param(0, Param::Macro1, at);
            for _ in 0..2_000 {
                let (l, r) = black_box(vm.render_next());
                assert!(l.is_finite() && r.is_finite());
                peak = peak.max(l.abs()).max(r.abs());
            }
        }
        vm.note_off(50);
    }
    assert!(peak > 0.001, "workload must produce audio");
    assert_eq!(ALLOCATIONS.get() - before, 0, "a preset's macros allocated");
}

/// `--keys`: a track of every kind the keyboard can play, from its first key
/// on, with the pedal, the wheel, more keys than voices and a panic.
#[test]
fn keys_on_a_track_never_allocate() {
    const SONG: &str = "\
bpm 120
track beat kit=909
  BD:1
bounce boom from 0..1 tracks=beat
track growl additive dist=0.2 duck=0.6 duck_from=beat
  A2:1
track bells modal=bell
  A2:1
track lead
  A2:1
automate lead.unison
  3
macro lead.open wheel cutoff=400..4000 gain=1..0.7
track bass
  A2:1
automate bass.mono
  1
track tape sample=@boom root=A3
  A2:1
track steel guitar
  E3:1
track fiddle violin=strad
  A4:1
track grand piano tuning=just pno_detune=3 pno_decay=1.4 pno_corda=0.5 pno_stretch=1.5
  A3:1
synth clay
  push = 3
  out = saw(pitch) + hiss(side)*exp(-t/9ms) | drive(push) | lowpass(2khz)
track clay synth=clay
  A2:1
track one
  A3:1
track two
  A3:1
track three
  A3:1
track four fm_from=three fm=2
  A3:1
";
    // (with those four it's fourteen tracks: as many as the engine's list of
    // sounding tracks holds before it grows, which a key must not make it do)
    let mut guilty = Vec::new();
    // (the piano is off its preset, so it strings each key anew at its first note)
    // (four is under another track's FM, which its cards run oversampled for)
    let kinds = ["beat", "growl", "bells", "lead", "bass", "tape", "steel", "fiddle", "grand", "clay", "four"];
    // (the last: from one sound to the next while keys are down)
    for name in kinds.into_iter().chain(["growl,lead,tape,steel"]) {
        let mut song = parse_song_text(SONG).unwrap();
        let tracks: Vec<u16> = song.tracks.iter().map(|t| t.1).collect();
        let twins = keys::twins(&mut song, name).unwrap();
        let mut vm = VoiceManager::new(48_000.0, 10);
        let _song = Player::new(&mut vm, song);
        keys::open(twins, &mut vm);
        // Every track of the song has sounded before the first key goes down
        // (at gain 0, so that it's the keys that are heard below)
        for track in tracks {
            vm.set_channel_param(track, Param::TrackGain, 0.0);
            vm.note_on_channel(57, 0.1, track);
            vm.note_off_channel(57, track);
        }
        let (before, mut peak) = (ALLOCATIONS.get(), 0.0f32);
        for i in 0..80u32 {
            // (the lowest are drums, the middle ones lie on every instrument)
            let note = 36 + (i * 7 % 48) as u8;
            vm.set_sustain_pedal(i % 16 > 8);
            vm.set_pitch_bend((i % 5) as f32 - 2.0);
            vm.set_mod_wheel((i % 5) as f32 / 4.0);
            let next = vm.keys_offers()[i as usize % vm.keys_offers().len()].channel;
            vm.play_keys_on(next);
            vm.note_on(note, 0.2 + (i % 8) as f32 * 0.1);
            if i % 4 != 0 {
                vm.note_off(36 + (i.saturating_sub(2) * 7 % 48) as u8);
            }
            if i == 60 {
                vm.panic();
            }
            for _ in 0..1_000 {
                let (l, r) = black_box(vm.render_next());
                assert!(l.is_finite() && r.is_finite());
                peak = peak.max(l.abs()).max(r.abs());
            }
        }
        let allocations = ALLOCATIONS.get() - before;
        assert!(peak > 0.001, "{name} is silent");
        if allocations > 0 {
            guilty.push(format!("{name}: {allocations}"));
        }
    }
    assert!(guilty.is_empty(), "allocated: {guilty:?}");
}

/// An edited take comes into the song that plays: the callback fetches it, goes
/// over to it and gives the old one back.
#[cfg(feature = "app")]
#[test]
fn an_edited_take_comes_in_without_the_heap() {
    use patina::tune::splice::{Edit, Splicer, Tray};
    use patina::tune::{booth, cli::write_wav, plan, PitchSet, Request};
    use std::sync::{atomic::Ordering, Arc};
    let name = format!("patina-live-budget-{}.wav", std::process::id());
    let file = std::env::temp_dir().join(name);
    let path = file.to_str().unwrap();
    // A3 with ten overtones, for three seconds
    let wave = |i: usize| {
        let turn = std::f32::consts::TAU * 220.0 * i as f32 / 24_000.0;
        (1..=10).map(|k| (turn * k as f32).sin() / k as f32).sum::<f32>() * 0.2
    };
    let sung: Vec<f32> = (0..72_000).map(wave).collect();
    write_wav(path, &sung, &sung, 24_000).unwrap();
    let text = format!("set reverb_wet=0\ntrack lead vocal={path}\n");
    let mut song = parse_song_text(&text).unwrap();
    std::fs::remove_file(&file).unwrap();
    let vocal = song.vocals.remove(0);
    let result = vocal.result.unwrap();
    let mut vm = VoiceManager::new(48_000.0, 10);
    let mut player = Player::new(&mut vm, song.clone());
    player.cue().store(true, Ordering::Relaxed);
    let tray: Arc<Tray> = Arc::default();
    let (_booth, mut speaker) = booth::open(48_000.0, Arc::clone(&tray));
    let mut splicer = Splicer::new(song, Some(tray));
    // Before it begins, and twice in the middle of its note
    let mut crossings = Vec::new();
    for (i, up) in [100.0, 1200.0, 300.0].into_iter().enumerate() {
        let mut req = Request::default();
        req.defaults.pitch = Some(PitchSet::By(up));
        let (plans, _) = plan(&result.analysis, &req, &|_| 0.5);
        assert!(!plans.is_empty(), "no note in the take");
        let (take, an) = (Arc::clone(&result.take), result.analysis.clone());
        splicer.ask(Edit { slot: vocal.slot, take, an, plans, at_s: vocal.at_s });
        while splicer.busy() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!splicer.failed());
        let (allocations, bytes) = (ALLOCATIONS.get(), LIVE_BYTES.get());
        let (mut peak, mut count, mut last) = (0.0f32, 0, 0.0f32);
        for _ in 0..600 {
            speaker.start_block();
            speaker.meet(&mut vm, &mut player);
            for _ in 0..64 {
                player.step(&mut vm);
                let (l, _) = black_box(speaker.mix(vm.render_next()));
                peak = peak.max(l.abs());
                count += (last < 0.0 && l >= 0.0) as usize;
                last = l;
            }
        }
        assert_eq!(ALLOCATIONS.get() - allocations, 0, "edit {i}: the callback allocated");
        assert_eq!(LIVE_BYTES.get() - bytes, 0, "edit {i}: the callback freed something");
        assert!(peak > 0.001, "edit {i}: silence");
        assert!(!vm.sampler.has_replaced(), "edit {i}: the old reel is still there");
        crossings.push(count);
    }
    // (0.4 s of the first 0.8 are silent, so it is counted by the second and third)
    assert!(crossings[1] > crossings[2] * 3 / 2, "the edits are not heard: {crossings:?}");
}

/// A host may send all-sound-off on each of the sixteen channels when it
/// stops: as many panics between two samples, on every kind of track.
#[test]
fn sixteen_panics_at_once_never_allocate() {
    let mut guilty = Vec::new();
    for (kind, notes) in [
        ("", "[A2 E3 A3]:8"),
        ("vox", "A3:8=AA1"),
        ("sample=@boom root=A3 loop", "[A3 E4]:8"),
        ("additive", "[A2 E3 A3]:8"),
        ("growl", "[A1 E2 A2]:8=roar*2"),
        ("string=pluck str_mute=0", "[A2 E3 A3]:8"),
        ("modal=gong modal_mute=0", "[A2 E3 A3]:8"),
        ("guitar=steel", "[A2 E3 A3]:8"),
        ("violin=strad", "A4:8"),
        ("cello players=3", "A2:8"),
        ("piano", "[A2 E3 A3 C4 E4]:8"),
        ("plate plt_mute=0", "A2:8"),
        ("synth=it", "[A2 E3 A3]:8\nsynth it\n  out = sine(pitch)*env(1ms, 1ms, 1, 5s)"),
    ] {
        let song = format!(
            "bpm 120\nautomate reverb_wet\n  0\ntrack beat kit=909\n  BD:1\n\
             bounce boom from 0..1 tracks=beat\ntrack x {kind}\n  {notes}\n"
        );
        let mut vm = VoiceManager::new(48_000.0, 10);
        let song = parse_song_text(&song).unwrap_or_else(|e| panic!("`{kind}`: {e}"));
        let beat = song.tracks[0].1;
        let mut player = Player::new(&mut vm, song);
        player.cue().store(true, std::sync::atomic::Ordering::Relaxed);
        // (only the tape needs the drum: it's the track that is heard below)
        vm.set_channel_param(beat, Param::TrackGain, 0.0);
        let mut peak = 0.0f32;
        for _ in 0..48_000 {
            player.step(&mut vm);
            let (l, r) = black_box(vm.render_next());
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak > 1e-4, "`{kind}` is silent");
        let before = ALLOCATIONS.get();
        (0..16).for_each(|_| vm.panic());
        for _ in 0..4_800 {
            black_box(vm.render_next());
        }
        let allocations = ALLOCATIONS.get() - before;
        if allocations > 0 {
            guilty.push(format!("`{kind}`: {allocations}"));
        }
    }
    assert!(guilty.is_empty(), "allocated: {guilty:?}");
}

/// A `synth` block's voices, stolen notes, knobs and every machine it can be
/// made of.
#[test]
fn a_synth_block_never_allocates() {
    let song = patina::song::parse_song_text(concat!(
        "synth zoo\n",
        "  cut = 900hz\n",
        "  low = saw(pitch, sine(pitch*2)) | lowpass(cut, 0.4) | ladder(2khz, 0.6) | drive(3)\n",
        "  bell = harmonics(pitch, exp(-k*t)/k, 1) + hiss(side)*env(1ms, 80ms, 0, 50ms)\n",
        "  out = low + bell*noise(b*3) + delay(low, 5ms*(1 + p), 0.4) | smooth(0.1ms) | wide(0.5, 300hz)\n",
        "track a synth=zoo\nC3\n",
    ))
    .unwrap();
    let patina::physical::InstrumentKind::Synth(synth) = &song.instruments[0].kind else { panic!("a synth") };
    let mut s = patina::synth::SynthInstrument::new(synth.clone(), 48_000.0);
    let before = ALLOCATIONS.get();
    let mut peak = 0.0f32;
    for block in 0..600u32 {
        let key = 30 + (block * 7 % 40) as u8;
        s.set_clock(block as f64 * 0.01, 1e-4);
        s.set_knob(0, 300.0 + block as f32);
        if block % 3 == 0 {
            s.set_length(0.2);
            s.note_on(key, 440.0 * ((key as f64 - 69.0) / 12.0).exp2(), 0.8);
        }
        if block % 5 == 0 {
            s.bend(key, 2.0, 0.1, 1.0);
        }
        if block % 7 == 0 {
            s.note_off(key);
        }
        for _ in 0..32 {
            peak = peak.max(black_box(s.render()).0.abs());
        }
    }
    assert!(peak > 0.1 && peak.is_finite());
    assert_eq!(ALLOCATIONS.get() - before, 0, "a synth block allocated");
}

/// The window puts one block after another under the keys while they play, turns
/// a knob, goes back to an ordinary patch, and frees what is done with: all the
/// audio thread sees of it asks for no memory and frees none.
#[test]
fn blocks_under_the_keys_never_touch_the_heap() {
    const BLOCKS: [&str; 3] = [
        "synth one\nway = 1 0..2\nout = saw(pitch)*way\nrelease = 2s\n",
        "synth two\nout = harmonics(pitch, 1/k) + delay(sine(pitch), 5ms, 0.4)\n",
        "synth three\nvoices = 1\nglide = 50ms\nout = square(pitch) | lowpass(900hz, 0.5)\n",
    ];
    let mut vm = VoiceManager::new(48_000.0, 10);
    let mut ready: Vec<_> = (0..30).map(|i| Block::read(BLOCKS[i % 3], 48_000.0).unwrap().0).rev().collect();
    let mut done = Vec::with_capacity(ready.len());
    let (allocated, held) = (ALLOCATIONS.get(), LIVE_BYTES.get());
    let mut peak = 0.0f32;
    for i in 0..300u32 {
        match i % 10 {
            0 => done.extend(vm.play_block(ready.pop().unwrap())),
            7 if i % 40 == 7 => vm.play_panel(),
            _ => done.extend(vm.spare_block()),
        }
        vm.turn_block(0, (i % 7) as f32 / 3.0);
        vm.set_mod_wheel((i % 5) as f32 / 4.0);
        vm.set_pitch_bend((i % 3) as f32 - 1.0);
        vm.set_sustain_pedal(i % 16 > 8);
        vm.note_on(36 + (i * 7 % 48) as u8, 0.8);
        vm.note_off(36 + (i.saturating_sub(2) * 7 % 48) as u8);
        if i == 200 {
            vm.panic();
        }
        for _ in 0..480 {
            let (l, r) = black_box(vm.render_next());
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
        }
    }
    assert_eq!((ALLOCATIONS.get() - allocated, LIVE_BYTES.get() - held), (0, 0));
    assert!(peak > 0.01 && done.len() > 20, "{peak}, {} came back", done.len());
}

/// Mouths walk, folds swing and notes bend in the callback; prints what a
/// growl costs, one note and eight.
#[test]
fn a_growl_never_allocates_while_it_plays() {
    let mut growl = GrowlInstrument::new(48_000.0, GrowlSpec::parse("roar,wow,mia").unwrap());
    growl.set_clock(100.0 / 60.0 / 48_000.0);
    let (before, mut peak) = (ALLOCATIONS.get(), 0.0f32);
    let mut cost = [(1u8, 0.0), (8, 0.0)];
    for (notes, percent) in &mut cost {
        let notes = *notes;
        let start = Instant::now();
        // (twenty notes of half a second, so ten seconds are 100 %)
        for beat in 0..20u8 {
            growl.set_param(Param::GrlPath, (beat % 3 + 1) as f32);
            growl.set_param(Param::GrlWalk, if beat % 4 < 2 { 3.0 } else { 0.0 });
            growl.set_param(Param::GrlOpen, beat as f32 / 19.0);
            for i in 0..notes {
                growl.set_length(0.4);
                growl.note_on(28 + i, 41.2 * (i as f64 / 12.0).exp2(), 0.9);
                if beat % 2 == 1 {
                    growl.bend(28 + i, -5.0, 0.4, 1.0);
                }
            }
            for s in 0..24_000 {
                if s == 20_000 {
                    (0..notes).for_each(|i| growl.note_off(28 + i));
                }
                let (l, r) = black_box(growl.render());
                peak = peak.max(l.abs()).max(r.abs());
            }
        }
        *percent = start.elapsed().as_secs_f64() * 10.0;
    }
    // (counted before anything is printed: that may ask for memory itself)
    let allocations = ALLOCATIONS.get() - before;
    for (notes, percent) in cost {
        println!("{notes} growl(s): {percent:.2} % of a core");
    }
    assert!(peak > 0.001 && peak.is_finite());
    assert_eq!(allocations, 0, "a growl allocated");
}
