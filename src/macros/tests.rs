use super::*;
use crate::song::PARAM_DEFS;
use crate::voice_manager::VoiceManager;

const PATCH: &str = "\
detune 0
macro growl=0.25 cutoff=200..3200 shaper=0..24 gain=1..0.5
macro air reverb_wet=0.1..0.5@smooth resonance=0.4..0.1
decay 0.3
";

fn engine(patch: &str) -> VoiceManager {
    let mut vm = VoiceManager::new(48000.0, 4);
    crate::patch::load(&mut vm, patch).unwrap();
    vm
}

fn run(vm: &mut VoiceManager, samples: usize) -> Vec<(f32, f32)> {
    (0..samples).map(|_| vm.render_next()).collect()
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() <= 1e-3 * b.abs().max(1.0), "{a} is not {b}");
}

/// The lines come out as they went in, with the macros starting where they
/// are, and a patch saved with a macro turned opens with the same sound.
#[test]
fn a_saved_patch_keeps_its_macros() {
    let mut vm = engine(PATCH);
    near(vm.params.cutoff, 400.0);
    near(vm.params.shaper, 6.0);
    let text = crate::patch::serialize(&vm.params);
    assert!(text.contains("macro growl=0.25 cutoff=200..3200 shaper=0..24 gain=1..0.5\n"), "{text}");
    assert!(text.contains("macro air=0 reverb_wet=0.1..0.5@smooth resonance=0.4..0.1\n"), "{text}");

    Param::Macro1.apply(&mut vm, 0.75);
    let text = crate::patch::serialize(&vm.params);
    let again = engine(&text);
    near(again.params.cutoff, 1600.0);
    near(again.params.shaper, 18.0);
    assert_eq!(again.params.macros[0], 0.75);
    assert_eq!(crate::patch::serialize(&again.params), text);
}

/// A knob keeps the place a hand gives it: the macro carries it from there,
/// and with the macro back at its start the knob is where the hand put it.
#[test]
fn a_macro_moves_a_knob_from_where_it_stands() {
    let mut vm = engine(PATCH);
    let cutoff = |vm: &VoiceManager| heard(&vm.params, Param::Cutoff).unwrap();
    Param::Macro1.apply(&mut vm, 0.5);
    near(cutoff(&vm), 800.0);
    Param::Cutoff.apply(&mut vm, 1000.0);
    near(vm.params.cutoff, 1000.0);
    near(cutoff(&vm), 2000.0);
    Param::Macro1.apply(&mut vm, 0.25);
    assert_eq!(cutoff(&vm), 1000.0);
    // and never further than the knob goes
    Param::Cutoff.apply(&mut vm, 15000.0);
    Param::Macro1.apply(&mut vm, 1.0);
    assert_eq!(cutoff(&vm), Param::Cutoff.accepts().1);
}

/// Whatever was turned last: the same places give the same sound.
#[test]
fn the_order_of_turns_does_not_matter() {
    let turns = [(Param::Cutoff, 900.0), (Param::Macro1, 0.8), (Param::Resonance, 0.3), (Param::Macro2, 0.6)];
    let sound = |order: [usize; 4]| {
        let mut vm = engine(PATCH);
        for i in order {
            turns[i].0.apply(&mut vm, turns[i].1);
        }
        vm.note_on(40, 0.9);
        run(&mut vm, 4000)
    };
    let first = sound([0, 1, 2, 3]);
    assert!(first.iter().any(|s| s.0.abs() > 1e-3));
    assert!(first == sound([3, 2, 1, 0]));
    assert!(first == sound([1, 3, 0, 2]));
}

/// Turned under a held note on the keys, a macro ends where a patch with those
/// knobs stands, card and desk alike.
#[test]
fn a_macro_on_the_keys_is_its_knobs_turned() {
    let settled = |vm: &mut VoiceManager| {
        run(vm, 48000);
        let x = run(vm, 4800);
        (x.iter().map(|s| s.0 * s.0).sum::<f32>() / 4800.0).sqrt()
    };
    let still = "detune 0\nsustain 1\nfilter_sustain 0\nlfo_filter 0\nlfo_pitch 0\n";
    let mut turned = engine(&format!("{still}macro growl cutoff=200..3200 gain=1..0.5\n"));
    turned.note_on(40, 0.8);
    let before = settled(&mut turned);
    Param::Macro1.apply(&mut turned, 0.5);
    let after = settled(&mut turned);
    let mut by_hand = engine(&format!("{still}cutoff 800\n"));
    by_hand.set_channel_param(0, Param::TrackGain, 0.75);
    by_hand.note_on(40, 0.8);
    let want = settled(&mut by_hand);
    assert!((after / want - 1.0).abs() < 0.02, "{after} is not {want}");
    assert!((after / before - 1.0).abs() > 0.05, "nothing moved: {before} and {after}");
}

/// A macro that moves is as smooth as its glide: no step from one sample to
/// the next that a still sound doesn't have.
#[test]
fn a_turn_makes_no_click() {
    let jump = |turn: bool| {
        let mut vm = engine("waveform 0\ndetune 0\nosc2_level 0\nosc3_level 0\nsub 0\nsustain 1\nmacro m=1 osc1_level=0.3..1\n");
        vm.note_on(48, 0.8);
        run(&mut vm, 24000);
        if turn {
            Param::Macro1.apply(&mut vm, 0.0);
        }
        let x = run(&mut vm, 4800);
        x.windows(2).map(|w| (w[1].0 - w[0].0).abs()).fold(0.0, f32::max)
    };
    let (still, turned) = (jump(false), jump(true));
    assert!(turned < 1.3 * still, "{turned} against {still}");
}

/// The wheel takes a macro that asks for it from where it is turned to its
/// end, instead of the vibrato. A saved patch holds the knob and not the wheel.
#[test]
fn the_wheel_turns_the_macro_that_asks_for_it() {
    let sound = |word: &str, wheel: f32, knob: f32| {
        let mut vm = engine(&format!("lfo_rate 5\nmacro open=0.5{word} cutoff=300..4800\n"));
        Param::Macro1.apply(&mut vm, knob);
        vm.set_mod_wheel(wheel);
        let text = crate::patch::serialize(&vm.params);
        assert!(text.contains(&format!("macro open={knob}{word} cutoff=300..4800\n")), "{text}");
        vm.note_on(40, 0.8);
        run(&mut vm, 6000)
    };
    assert!(sound(" wheel", 1.0, 0.5) == sound(" wheel", 0.0, 1.0));
    assert!(sound(" wheel", 0.5, 0.0) == sound(" wheel", 0.0, 0.5));
    assert!(sound(" wheel", 0.0, 0.5) == sound("", 0.0, 0.5));
    assert!(sound("", 1.0, 0.5) != sound("", 0.0, 0.5), "the vibrato is gone");
    // (the word may stand anywhere behind the name)
    let read = |line: &str| Wiring::of_patch(line).unwrap();
    assert!(read("macro a=0.5 wheel cutoff=300..900 drive=1..2") == read("macro a=0.5 cutoff=300..900 drive=1..2 wheel"));
}

/// The wheel's vibrato is 75 cents on top of the patch's own, to the bit, in
/// every patch that doesn't put a macro there: on the panel, on a track, and
/// after a patch that does.
#[test]
fn a_patch_without_the_word_keeps_its_vibrato() {
    let sound = |channel: u16, before: &str, patch: &str, wheel: f32, cents: f32| {
        let mut vm = engine(before);
        let text = format!("lfo_rate 5\n{patch}lfo_pitch {cents}\n");
        crate::patch::load(&mut vm, &text).unwrap();
        if channel > 0 {
            vm.set_channel_params(channel, crate::song::params_from_patch(before).unwrap());
            vm.set_channel_params(channel, crate::song::params_from_patch(&text).unwrap());
        }
        match channel {
            0 => vm.set_mod_wheel(wheel),
            _ => vm.set_song_mod_wheel(wheel),
        }
        vm.note_on_channel(40, 0.8, channel);
        run(&mut vm, 6000)
    };
    let (none, some, wheel) = ("", "macro a cutoff=400..900\n", "macro a wheel cutoff=400..900\n");
    for channel in [0, 1] {
        for before in [none, wheel] {
            for patch in [none, some] {
                assert!(sound(channel, before, patch, 1.0, 0.0) == sound(channel, before, patch, 0.0, 75.0));
                assert!(sound(channel, before, patch, 1.0, 0.0) != sound(channel, before, patch, 0.0, 0.0));
            }
        }
        // (and the word takes it away: how fast the LFO runs is not heard)
        let slow = format!("{wheel}lfo_rate 2\n");
        assert!(sound(channel, none, wheel, 1.0, 0.0) == sound(channel, none, &slow, 1.0, 0.0));
    }
}

/// The player's wheel turns the keyboard's macros, `automate mod_wheel` the
/// song's, and neither the other's.
#[test]
fn the_song_and_the_player_each_have_their_wheel() {
    let line = "macro open=0.2 wheel cutoff=300..4800\n";
    let sound = |channel: u16, player: f32, song: f32| {
        let mut vm = engine(line);
        vm.set_channel_params(1, crate::song::params_from_patch(line).unwrap());
        vm.set_mod_wheel(player);
        vm.set_song_mod_wheel(song);
        vm.note_on_channel(40, 0.8, channel);
        run(&mut vm, 4000)
    };
    for (channel, own, other) in [(0, (1.0, 0.0), (0.0, 1.0)), (1, (0.0, 1.0), (1.0, 0.0))] {
        let still = sound(channel, 0.0, 0.0);
        assert!(sound(channel, own.0, own.1) != still);
        assert!(sound(channel, other.0, other.1) == still);
    }
}

/// A tape on the keys has no LFO of its own and swings with the panel's. Its
/// wheel is given away by its own macros all the same, not by the panel's.
#[test]
fn a_tape_on_the_keys_has_its_own_word_about_the_wheel() {
    let sound = |tape: &str, panel: &str, wheel: f32| {
        let text = format!(
            "bpm 120\ntrack lead\nA3:1\nbounce reel from 0..1 tracks=lead\ntrack tape sample=@reel root=A3\nA3:1\n{tape}"
        );
        let mut song = crate::song::parse_song_text(&text).unwrap();
        let twins = crate::keys::twins(&mut song, "tape").unwrap();
        let mut vm = engine(panel);
        let _player = crate::song::Player::new(&mut vm, song);
        crate::keys::open(twins, &mut vm);
        vm.set_mod_wheel(wheel);
        vm.note_on(57, 0.8);
        run(&mut vm, 14_400)
    };
    // (it takes the wheel and moves nothing, so that only vibrato can be heard)
    let (tape, panel) = ("macro tape.still wheel gain=1..1\n", "macro open wheel cutoff=300..900\n");
    let still = sound("", "", 0.0);
    assert!(still.iter().any(|s| s.0.abs() > 1e-3));
    assert!(sound(tape, "", 1.0) == sound(tape, "", 0.0));
    assert!(sound("", panel, 1.0) != sound("", panel, 0.0));
    assert!(sound("", "", 1.0) != still);
}

/// A track's twin on the keys has its macros, without what a twin leaves out:
/// on the keys the piano's pedal is the player's foot.
#[test]
fn a_twin_has_its_tracks_macros() {
    let text = "bpm 120\ntrack grand piano\nA3:1\nmacro grand.far wheel pno_pedal=0..1 gain=1..0.5\n";
    let mut song = crate::song::parse_song_text(text).unwrap();
    crate::keys::twins(&mut song, "grand").unwrap();
    let moved: Vec<Vec<&str>> = song
        .mix
        .macros
        .iter()
        .map(|(_, wiring)| wiring.moves(Param::Macro1).map(|w| w.param.name()).collect())
        .collect();
    assert_eq!(moved, [vec!["pno_pedal", "gain"], vec!["gain"]]);
}

/// A patch without macros is untouched by all this, and one whose macros stay
/// at their start sounds as if its knobs were written out.
#[test]
fn a_macro_at_rest_is_the_plain_patch() {
    let sound = |patch: &str| {
        let mut vm = engine(patch);
        for note in [40, 47, 52] {
            vm.note_on(note, 0.8);
            run(&mut vm, 2000);
        }
        run(&mut vm, 2000)
    };
    let plain = sound("cutoff 400\nshaper 6\nresonance 0.4\n");
    assert!(plain == sound("macro growl=0.5 cutoff=100..1600 shaper=0..12\nresonance 0.4\n"));
    assert!(plain == sound("macro a=1 cutoff=9000..400@lin resonance=0.1..0.4\nshaper 6\n"));
}

/// In a song the macro of a track's patch has a lane by its name, and a
/// `macro` line gives one to any track.
#[test]
fn a_song_turns_a_macro_by_its_name() {
    let song = crate::song::parse_song_text(
        "bpm 120\ntrack bass vel=0.8\nC2:4 C2:4\nmacro bass.growl=0.2 cutoff=200..3200 gain=1..0.5\n\
         macro room reverb_wet=0..0.6\nautomate bass.growl\n0.2 1:4\nautomate room\n0 1:8\n",
    );
    let song = song.unwrap();
    let channel = song.tracks[0].1;
    let last = |param: Param, on: u16| {
        song.events
            .iter()
            .filter_map(|e| match e.kind {
                crate::song::EventKind::Param { param: p, value, channel } if p == param && channel == on => Some(value),
                _ => None,
            })
            .last()
    };
    assert_eq!(last(Param::Macro1, channel), Some(1.0));
    assert_eq!(last(Param::Macro1, 0), Some(1.0));
    near(last(Param::Cutoff, channel).unwrap(), 200.0 * 16f32.powf(0.2));
    let err = |line: &str| crate::song::parse_song_text(&format!("track bass\nC2:4\n{line}\n")).err().unwrap();
    assert!(err("macro bass.growl reverb_wet=0..1").contains("shared by every track"));
    assert!(err("macro lead.growl cutoff=200..900").contains("no track named 'lead'"));
    assert!(err("automate bass.growl").contains("growl"));
}

/// A patch made for the keys may move the reverb. In a song that is every
/// track's: the macro leaves it alone there, and a song that turns it is told.
#[test]
fn a_tracks_macro_leaves_alone_what_all_share() {
    let mut wiring = Wiring::default();
    wiring.add("macro far=0.5 reverb_wet=0..1 cutoff=300..900").unwrap();
    let kept: Vec<Param> = wiring.only(|p| p.reaches_track(1)).moves(Param::Macro1).map(|w| w.param).collect();
    assert!(kept == [Param::Cutoff]);
    let warned = |more: &str| {
        let text = format!("track bass patch=growler\nC2:4\n{more}");
        let song = crate::song::parse_song_text(&text).unwrap();
        song.warnings.iter().filter(|w| w.contains("bass.room doesn't move reverb_wet")).count()
    };
    assert_eq!(warned(""), 0);
    assert_eq!(warned("automate bass.growl\n0 1:4\n"), 0);
    assert_eq!(warned("automate bass.room\n0 1:4\n"), 1);
}

/// A lane on a macro and one on a knob it moves: neither wins. The knob's lane
/// says where it stands, the macro goes on from there, whichever is written
/// first. Saved and opened again, all of it is where it was.
#[test]
fn a_lane_on_a_macro_and_one_on_its_knob_share_it() {
    let lanes = ["automate cutoff\n400 1000:0.5\n", "automate growl\n0.25 0.5:0.5\n"];
    let play = |first: usize| {
        let text = format!("bpm 120\ntrack a\nC4:1\nmacro growl=0.25 cutoff=200..3200\n{}{}", lanes[first], lanes[1 - first]);
        let mut vm = engine("sustain 1\n");
        let mut player = crate::song::Player::new(&mut vm, crate::song::parse_song_text(&text).unwrap());
        vm.note_on(40, 0.8);
        // (the lanes end 0.25 s after the player's 1.2 s of silence)
        let sound: Vec<_> = (0..76_800)
            .map(|_| {
                player.step(&mut vm);
                vm.render_next()
            })
            .collect();
        (vm, sound)
    };
    let (vm, sound) = play(0);
    assert!(sound.iter().any(|s| s.0.abs() > 1e-3));
    assert!(sound == play(1).1);
    let cutoff = |vm: &VoiceManager| heard(&vm.params, Param::Cutoff).unwrap();
    near(vm.params.cutoff, 1000.0);
    near(cutoff(&vm), 2000.0);

    let mut again = engine(&crate::patch::serialize(&vm.params));
    assert_eq!(cutoff(&again), cutoff(&vm));
    assert_eq!(again.params.macros, vm.params.macros);
    for at in [0.25, 1.0] {
        Param::Macro1.apply(&mut again, at);
        near(cutoff(&again), 1000.0 * 16f32.powf(at - 0.25));
    }
}

/// Rendered on one thread or in stages on several, a song with macros on a
/// card track, an instrument and the panel is the same.
#[test]
fn a_song_with_macros_is_the_same_on_every_number_of_threads() {
    let song = crate::song::parse_song_text(
        "bpm 140\ntrack bass\nC2:4 C2:4\nmacro bass.growl cutoff=200..3200 gain=1..0.5\n\
         track pluck string\n(C4:0.5)x16\nmacro pluck.dull str_damp=0.1..0.8 release=0.05..0.5 reverb_send=0..0.7\n\
         macro room=0.3 reverb_wet=0..0.6\nautomate bass.growl\n0 1:6\nautomate pluck.dull\n0 1:7\n\
         automate room\n0.3 1:8\n",
    )
    .unwrap();
    let sound = |threads: usize| -> Vec<(f32, f32)> {
        crate::song::render_offline_threads(&song, 48000.0, None, threads).take(150_000).collect()
    };
    let one = sound(1);
    assert!(one.iter().any(|s| s.0.abs() > 1e-3));
    assert!(one == sound(4));
}

/// Every knob is on the cards, on the desk or off limits, and none that a
/// track's patch holds is taken for a desk knob.
#[test]
fn every_knob_has_its_place() {
    let mut p = ParamValues::default();
    for def in PARAM_DEFS {
        let kept_by_a_track = def.param.apply_to_params(&mut p, def.param.range().0);
        let (card, off) = (on_card(def.param), fixed(def.param).is_some());
        assert!(!(card && off), "{}", def.name);
        assert!(card || off || !kept_by_a_track, "{}: a macro would turn it on the desk", def.name);
        assert!(!card || kept_by_a_track, "{}: where does it stand?", def.name);
    }
}

/// Each card knob on a macro does to a card what its patch line does.
#[test]
fn every_card_knob_turns() {
    for def in PARAM_DEFS.iter().filter(|def| on_card(def.param)) {
        let (lo, hi) = def.param.accepts();
        let (from, to) = (lo + 0.2 * (hi - lo), lo + 0.7 * (hi - lo));
        // (everything heard, so that every knob has something to do)
        let rest = "osc_fm 0.2\nring 0.2\nsupersaw 0.4\nnoise_osc 0.3\nshaper 6\npitch_env 5\nfilter_env 1\nvel_filter 1\n\
                    osc2_level 0.6\nosc3_level 0.6\ncutoff 900\n";
        let sound = |line: String, turn: bool| {
            let mut vm = engine(&format!("{rest}{line}\n"));
            if turn {
                Param::Macro1.apply(&mut vm, 1.0);
            }
            vm.note_on(50, 0.7);
            let mut x = run(&mut vm, 3000);
            vm.note_off(50);
            x.extend(run(&mut vm, 3000));
            x
        };
        let macro_line = format!("macro m {}={from}..{to}", def.name);
        let far = |a: &[(f32, f32)], b: &[(f32, f32)]| {
            a.iter().zip(b).map(|(a, b)| (a.0 - b.0).abs()).fold(0.0, f32::max)
        };
        let turned = sound(macro_line.clone(), true);
        let written = sound(format!("{} {to}", def.name), false);
        let unmoved = sound(macro_line, false);
        let (off, way) = (far(&turned, &written), far(&unmoved, &written));
        assert!(off < 0.02 * way.max(1e-3), "{}: {off} off, and the knob makes {way}", def.name);
    }
}

#[test]
fn a_wrong_line_says_what_is_wrong() {
    let said = |line: &str| {
        let mut wiring = Wiring::default();
        wiring.add("macro first cutoff=200..900").unwrap();
        wiring.add(line).expect_err(line)
    };
    for (line, word) in [
        ("macro", "a macro reads"),
        ("macro growl", "a macro reads"),
        ("macro growl=2 drive=1..2", "0 to 1"),
        ("macro first drive=1..2", "already"),
        ("macro drive drive=1..2", "name of a knob"),
        ("macro Growl drive=1..2", "small letters"),
        ("macro growl wobble=1..2", "no knob 'wobble'"),
        ("macro growl drive=3", "from where to where"),
        ("macro growl resonance=0..99", "goes from"),
        ("macro growl cutoff=300..400", "on a macro already"),
        ("macro growl waveform=0..3", "switch"),
        ("macro growl unison=1..4", "when a note starts"),
        ("macro growl volume=0..1", "gain"),
        ("macro growl drive=1..2@wavy", "no curve"),
        ("macro growl drive=1..2 shaper 0..3", "cutoff=200..6000"),
        ("macro growl=0.2 wheel", "a macro reads"),
        ("macro growl: drive=1..2", "small letters"),
    ] {
        let text = said(line);
        assert!(text.contains(word), "`{line}` says: {text}");
    }
    let err = crate::song::params_from_patch("cutoff 300\n\nmacro x nothing=0..1\n").err().unwrap();
    assert!(err.contains("line 3"), "{err}");
}
