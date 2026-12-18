use super::*;
use crate::voice_manager::VoiceManager;

const RATE: f32 = 48_000.0;
/// Plain tones, so that a step in the sound is easy to see. The first goes from
/// nothing to full with its knob.
const TONE: &str = "synth tone\nloud = 1 0..1\nout = sine(pitch)*loud\nattack = 5ms\nrelease = 20ms\n";
const OTHER: &str = "synth other\nout = sine(pitch*2)\nattack = 5ms\nrelease = 20ms\n";
const LONG: &str = "synth long\nout = sine(pitch)\nattack = 5ms\nrelease = 10s\n";

fn block(text: &str) -> Box<Block> {
    Block::read(text, RATE).unwrap().0
}

fn engine() -> VoiceManager {
    let mut vm = VoiceManager::new(RATE, 8);
    crate::patch::load(&mut vm, crate::patch::FACTORY[0].1).unwrap();
    vm
}

/// The left ear, before the effects, volts.
fn hear(vm: &mut VoiceManager, seconds: f32) -> Vec<f32> {
    (0..(seconds * RATE) as usize).map(|_| vm.desk_next().left).collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |a, x| a.max(x.abs()))
}

/// How often it crosses zero upwards, Hz.
fn pitch(x: &[f32]) -> f32 {
    x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 * RATE / x.len() as f32
}

/// The widest step from one sample to the next.
fn step(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0, |a, w| a.max((w[1] - w[0]).abs()))
}

#[test]
fn the_keys_play_the_block_and_then_the_panel_again() {
    let mut vm = engine();
    assert!(vm.play_block(block(TONE)).is_none());
    assert_eq!(vm.block().unwrap().synth().name, "tone");
    assert_eq!(vm.keys_channel(), 0, "for the window the keys are still the panel's");
    vm.note_on(57, 1.0);
    let x = hear(&mut vm, 0.5);
    assert!((pitch(&x[4800..]) - 220.0).abs() < 4.0, "{} Hz", pitch(&x[4800..]));
    assert!(vm.held_note_states()[57]);
    vm.note_off(57);
    hear(&mut vm, 0.1);
    assert_eq!(peak(&hear(&mut vm, 0.1)), 0.0, "no card of the panel's plays along");

    // an ordinary patch is the panel's sound again, and the block can go
    crate::patch::load(&mut vm, crate::patch::FACTORY[1].1).unwrap();
    assert!(vm.block().is_none());
    assert_eq!(vm.spare_block().unwrap().synth().name, "tone");
    assert!(vm.spare_block().is_none());
    vm.note_on(57, 1.0);
    assert!(peak(&hear(&mut vm, 0.5)) > 0.01);
}

/// Three sounds within a hundredth of a second, with keys down: the first has
/// to go at once, and nothing jumps.
#[test]
fn a_change_under_held_keys_makes_no_step() {
    let mut vm = engine();
    let mut x = Vec::new();
    for (i, text) in [TONE, LONG, OTHER, TONE, OTHER].into_iter().enumerate() {
        let old = vm.play_block(block(text));
        assert_eq!(old.is_some(), i > 1, "there are two places");
        vm.note_on(50 + 3 * i as u8, 1.0);
        x.extend(hear(&mut vm, 0.0103));
    }
    x.extend(hear(&mut vm, 0.1));
    let full = peak(&x);
    assert!(full > 1.0, "{full} V");
    // (three tones at once, none above 600 Hz: a full one moves 8 % a sample)
    assert!(step(&x) < 0.12 * full, "a step of {} V in {full} V", step(&x));
}

#[test]
fn a_key_that_goes_up_ends_the_note_it_began() {
    let mut vm = engine();
    let _ = vm.play_block(block(LONG));
    vm.note_on(57, 1.0);
    hear(&mut vm, 0.1);
    let _ = vm.play_block(block(TONE));
    vm.note_on(69, 1.0);
    hear(&mut vm, 0.1);
    assert!(vm.spare_block().is_none(), "it is held");
    vm.note_off(57);
    hear(&mut vm, 1.0);
    assert!(vm.spare_block().is_none(), "it rings on");
    vm.panic();
    hear(&mut vm, 0.1);
    assert_eq!(vm.spare_block().unwrap().synth().name, "long");
    assert_eq!(vm.block().unwrap().synth().name, "tone", "the one the keys play stays");
    assert!(vm.spare_block().is_none());
}

#[test]
fn the_pedal_holds_a_block() {
    let mut vm = engine();
    let _ = vm.play_block(block(TONE));
    vm.set_sustain_pedal(true);
    vm.note_on(57, 1.0);
    vm.note_off(57);
    hear(&mut vm, 0.5);
    assert!(peak(&hear(&mut vm, 0.1)) > 1.0);
    vm.set_sustain_pedal(false);
    hear(&mut vm, 0.1);
    assert_eq!(peak(&hear(&mut vm, 0.1)), 0.0);
}

#[test]
fn the_wheel_goes_from_the_hand_to_the_far_end() {
    let near = |a: Option<f32>, b: f32| assert!((a.unwrap() - b).abs() < 1e-5, "{a:?} for {b}");
    let mut b = block("synth it\nway = 2 1..5\nother = 3 0..4\nout = sine(pitch*way)*other\n");
    near(b.knob(0), 2.0);
    b.set_wheels(1.0, 0.5);
    near(b.knob(0), 3.5);
    b.set_wheels(1.0, 1.0);
    near(b.knob(0), 5.0);
    near(b.knob(1), 3.0);
    // the hand takes the knob: it stays there while the wheel goes down
    b.turn(0, 4.0);
    near(b.knob(0), 4.0);
    b.set_wheels(1.0, 0.6);
    near(b.knob(0), 4.0);
    b.set_wheels(1.0, 0.8);
    near(b.knob(0), 4.5);
    b.set_wheels(1.0, 0.0);
    near(b.knob(0), 4.0);
    // from the upper end the wheel leads to the lower one
    b.turn(0, 9.0);
    near(b.knob_set(0), 5.0);
    b.set_wheels(1.0, 1.0);
    near(b.knob(0), 1.0);
    // a number without a range goes to twice what it says; without knobs there is
    // nothing to turn
    let mut b = block("synth it\ncut = 300hz\nout = saw(pitch) | lowpass(cut)\n");
    b.set_wheels(1.0, 1.0);
    near(b.knob(0), 600.0);
    let mut b = block("synth it\nout = sine(pitch)\n");
    b.set_wheels(1.0, 1.0);
    assert!(b.knob(0).is_none());
}

/// The wheel comes in 128 steps, and none of them is heard as one.
#[test]
fn the_wheels_move_a_held_note_smoothly() {
    let mut vm = engine();
    let _ = vm.play_block(block(&TONE.replace("loud = 1", "loud = 0.2")));
    vm.note_on(57, 1.0);
    let quiet = peak(&hear(&mut vm, 0.2)[4800..]);
    let mut x = Vec::new();
    for i in 0..=8 {
        vm.set_mod_wheel(i as f32 / 8.0);
        x.extend(hear(&mut vm, 0.02));
    }
    let loud = peak(&hear(&mut vm, 0.1));
    assert!((loud / quiet - 5.0).abs() < 0.1, "{quiet} V, then {loud} V");
    assert!(step(&x) < 0.035 * loud, "a step of {} V in {loud} V", step(&x));
    assert_eq!(vm.block().unwrap().knob(0), Some(1.0));
    assert_eq!(vm.block().unwrap().knob_set(0), Some(0.2));
    vm.set_pitch_bend(12.0);
    hear(&mut vm, 0.2);
    let up = pitch(&hear(&mut vm, 0.5));
    assert!((up - 440.0).abs() < 4.0, "{up} Hz");
}

/// Neither wheel reaches a synth block that a song plays.
#[test]
fn a_song_does_not_see_the_players_wheels() {
    let play = |moved: bool| -> Vec<(u32, u32)> {
        let song = crate::song::parse_song_text(&format!("{TONE}track a synth=tone\nA3:1 C4:1\n")).unwrap();
        let mut vm = VoiceManager::new(RATE, 8);
        let mut player = crate::song::Player::cut_in(&mut vm, song, 0.0);
        if moved {
            vm.set_mod_wheel(1.0);
            vm.set_pitch_bend(2.0);
        }
        let next = |_| {
            player.step(&mut vm);
            let (l, r) = vm.render_next();
            (l.to_bits(), r.to_bits())
        };
        (0..48_000).map(next).collect()
    };
    let still = play(false);
    assert!(still.iter().any(|x| x.0 != 0));
    assert!(still == play(true));
}

#[test]
fn a_mistake_says_its_line() {
    let said = |text: &str| Block::read(text, RATE).err().unwrap();
    let e = said("# a sound\nsynth it\nout = saw(pich)\n");
    assert!(e.starts_with("line 3: ") && e.contains("pich"), "{e}");
    assert!(said("cutoff 300\n").contains("synth"));
}

/// Every block there is on the shelves is played, its first knob is turned, and
/// an ordinary patch follows.
#[test]
fn every_built_in_block_plays() {
    for (name, text) in crate::patch::BUILT_IN.iter().filter(|(_, text)| crate::synth::is_block(text)) {
        let mut vm = engine();
        let b = Block::read(text, RATE).unwrap_or_else(|e| panic!("{name}: {e}")).0;
        let way = b.synth().knobs.first().map(|k| k.way());
        let _ = vm.play_block(b);
        vm.note_on(45, 0.8);
        let mut x = hear(&mut vm, 0.5);
        if let Some((lo, hi)) = way {
            for to in [lo, hi] {
                vm.turn_block(0, to);
                assert_eq!(vm.block().unwrap().knob(0), Some(to), "{name}");
                x.extend(hear(&mut vm, 0.3));
            }
        }
        crate::patch::load(&mut vm, crate::patch::FACTORY[1].1).unwrap();
        x.extend(hear(&mut vm, 0.1));
        assert!(peak(&x) > 0.01 && x.iter().all(|x| x.is_finite()), "{name}: {} V", peak(&x));
    }
}
