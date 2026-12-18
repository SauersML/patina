use super::strip::{duck_decay_for, DuckEnv, DuckTimes};
use super::*;
use crate::oscillator::Waveform;

/// What the panel shows before anybody turns a knob is the room that plays.
#[test]
fn the_panel_starts_with_the_room_that_plays() {
    use crate::song::Param as P;
    let play = |told: bool| -> Vec<(f32, f32)> {
        let mut vm = VoiceManager::new(48000.0, 8);
        if told {
            for p in [P::ReverbWet, P::ReverbDecay, P::ReverbTone, P::ReverbPre, P::ReverbLowcut] {
                vm.set(p, p.read(&ParamValues::default()).unwrap());
            }
        }
        vm.note_on(60, 1.0);
        (0..24000).map(|_| vm.render_next()).collect()
    };
    let first = play(true).iter().zip(play(false)).position(|(a, b)| *a != b);
    assert_eq!(first, None, "another room from this sample on");
}

/// The voice box is left out until something speaks, and no sample shows
/// it: at rest every one of its circuits only ever added zeros.
#[test]
fn an_unused_voice_box_is_left_out_without_a_trace() {
    let render = |mode: f32, awake: bool| -> Vec<(u32, u32)> {
        let mut vm = VoiceManager::new(48000.0, 4);
        vm.set(Param::VoxModeSel, mode);
        vm.set(Param::VoxDry, 1.0);
        vm.set(Param::VoxBreath, 1.0);
        if awake {
            vm.wake_vox();
        }
        vm.note_on(60, 0.8);
        (0..4800).map(|_| vm.render_next()).map(|(l, r)| (l.to_bits(), r.to_bits())).collect()
    };
    for mode in [0.0, 1.0, 2.0, 3.0] {
        assert!(render(mode, true) == render(mode, false), "circuit {mode}");
    }

    let mut vm = VoiceManager::new(48000.0, 4);
    vm.note_on(60, 0.8);
    assert!(!vm.vox_awake);
    vm.note_on_channel(57, 0.8, VOX_CHANNEL);
    assert!(vm.vox_awake);
}

/// The output bus's DC blocker takes DC and leaves the lowest notes:
/// a 35 Hz sine (Db1) comes through within half a dB, and a constant
/// offset is gone a fifth of a second later.
#[test]
fn output_dc_blocker_keeps_the_bass_and_takes_the_dc() {
    let sr = 48000.0;
    let mut dc = DcBlocker::new(sr);
    let (mut peak, n) = (0.0f32, (sr * 2.0) as usize);
    for i in 0..n {
        let x = (std::f32::consts::TAU * 35.0 * i as f32 / sr).sin();
        let y = dc.process(x);
        if i > n / 2 {
            peak = peak.max(y.abs());
        }
    }
    assert!(20.0 * peak.log10() > -0.5, "35 Hz through at {peak}");
    let mut dc = DcBlocker::new(sr);
    let mut y = 1.0;
    for _ in 0..(sr * 0.2) as usize {
        y = dc.process(1.0);
    }
    assert!(y.abs() < 0.01, "DC left: {y}");
}

/// A strip's own compressor (`comp=`): out is bit-identical to no
/// compressor at all, and in, it makes the part denser (lower crest).
/// The wheel takes as long to arrive at every sample rate.
#[test]
fn the_pitch_wheel_slews_in_time_not_samples() {
    let after_10_ms = |rate: f32| {
        let mut vm = VoiceManager::new(rate, 1);
        vm.set_pitch_bend(2.0);
        run(&mut vm, 0.01);
        vm.bend_ratio
    };
    assert_eq!(BEND_SLEW / 48000.0, 0.002);
    let (at_48k, at_96k) = (after_10_ms(48000.0), after_10_ms(96000.0));
    assert!(at_48k > 1.05, "the wheel never moved: {at_48k}");
    assert!((at_48k - at_96k).abs() < 2e-4, "{at_48k} against {at_96k}");
}

/// The output DC blocker's tail must end in zeros: unflushed, rounding
/// held it at a denormal for good, slowing this engine and everything
/// after it in a host's chain on x86.
#[test]
fn a_finished_note_leaves_silence_not_denormals() {
    let mut vm = VoiceManager::new(48000.0, 8);
    vm.set(Param::ReverbWet, 0.0);
    vm.note_on(45, 1.0);
    run(&mut vm, 0.2);
    vm.note_off(45);
    for i in 0..4 * 48000 {
        let (l, r) = vm.render_next();
        assert!(!l.is_subnormal() && !r.is_subnormal(), "sample {i}: {l:e} {r:e}");
    }
}

/// The desk asks after a sampler slot once it has a strip or a reel, whichever
/// comes first, and not before.
#[test]
fn an_empty_reel_is_not_asked() {
    let mut vm = VoiceManager::new(48000.0, 8);
    assert_eq!(vm.sampler.in_use(), 0);
    vm.set_track_mix(crate::sampler::SAMPLER_CHANNEL_BASE + 3, crate::song::Param::ReverbSend, 0.5);
    assert_eq!(vm.sampler.in_use(), 4);
    let data = std::sync::Arc::new(crate::sampler::SampleData { left: vec![0.5; 100], right: vec![0.5; 100], rate: 48000 });
    for (slot, in_use) in [(1, 4), (5, 6)] {
        vm.set_sampler_slot(slot, crate::sampler::SamplerSlot { data: data.clone(), cfg: Default::default() });
        assert_eq!(vm.sampler.in_use(), in_use, "slot {slot}");
    }
}

/// Fader, pan, sends, duck and shaper leave a strip bare, so no sample asks it
/// after inserts. Whatever builds one says so: `stateful` fails here if not.
#[test]
fn a_bare_strip_is_not_asked_and_an_insert_always_is() {
    use crate::song::{Param as P, PARAM_DEFS};
    let mut vm = VoiceManager::new(48000.0, 1);
    let bare = [
        P::TrackGain, P::TrackPan, P::SpringSend, P::EchoSend, P::ReverbSend, P::ChorusSend, P::GranSend,
        P::DuckAmount, P::DuckRelease, P::DuckAttack, P::DuckHold, P::DuckLevel, P::ShapeDepth, P::ShapeSmooth,
    ];
    for def in PARAM_DEFS {
        let (lo, hi, _) = def.param.range();
        vm.reset_channel(1);
        for value in [lo, hi] {
            vm.set_channel_param(1, def.param, value);
            vm.channel_mix[&1].stateful();
        }
        assert!(!vm.channel_mix[&1].inserts || !bare.contains(&def.param), "{} is no insert", def.name);
    }
    let key = |band| DuckKey { channel: 2, filter: KeyFilter::Any, depth: 1.0, band };
    vm.reset_channel(1);
    vm.add_duck_key(1, key(None));
    vm.set_duck_listed(1);
    assert!(!vm.channel_mix[&1].stateful() && !vm.channel_mix[&1].inserts);
    vm.add_duck_key(1, key(Some((0.0, 200.0))));
    assert!(vm.channel_mix[&1].stateful());
    vm.reset_channel(1);
    assert!(!vm.channel_mix[&1].inserts);
    vm.hold_strip_open(1);
    assert!(vm.channel_mix[&1].rings_on());
}

/// However many strips a song has, the panel's own fits in without asking for
/// memory.
#[test]
fn there_is_room_for_the_panels_strip() {
    let mut vm = VoiceManager::new(48_000.0, 1);
    for channel in 1..=30 {
        vm.plain_strip(channel);
        vm.make_room_for_the_panel();
        assert!(vm.channel_mix.capacity() > vm.channel_mix.len(), "{channel} strips fill the list");
    }
}

/// A voice card that breaks falls silent, and the one beside it plays on and
/// is heard.
#[test]
fn a_broken_card_leaves_its_neighbour_alone() {
    let mut vm = VoiceManager::new(48000.0, 8);
    // (dry: the room rings on for a while when both have fallen silent)
    vm.set(Param::ReverbWet, 0.0);
    vm.set(Param::Sustain, 1.0);
    vm.note_on(45, 1.0);
    vm.note_on(57, 1.0);
    run(&mut vm, 0.2);
    let level = vm.params.osc2_level;
    vm.voices[0].set_osc_level(1, f32::NAN);
    vm.render_next();
    vm.voices[0].set_osc_level(1, level);
    // (the summing amp holds its last value where a NaN comes in, and the
    // output's DC blocker takes half a second to forget it)
    run(&mut vm, 0.5);
    let mut heard = 0.0f32;
    for _ in 0..4800 {
        let (l, r) = vm.render_next();
        let [Some(broken), Some(beside)] = [vm.card_out[0], vm.card_out[1]] else {
            panic!("a card went to sleep");
        };
        assert!(!broken.0.is_finite(), "the card did not break");
        assert!(beside.0.is_finite() && beside.1.is_finite(), "it broke the one beside it");
        assert!(l.is_finite() && r.is_finite(), "it got out");
        heard = heard.max(l.abs());
    }
    assert!(heard > 0.01, "the one beside it isn't heard: {heard}");
}

/// A recording with one broken value in it plays on behind it, through its
/// strip's filter: as loud as without.
#[test]
fn a_broken_recording_plays_on() {
    use crate::song::Param;
    const TAPE: u16 = crate::sampler::SAMPLER_CHANNEL_BASE;
    let peak = |broken: bool| {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.set(Param::ReverbWet, 0.0);
        let right: Vec<f32> = (0..48000).map(|i| (i as f32 * 0.05).sin()).collect();
        let mut left = right.clone();
        if broken {
            left[4800] = f32::NAN;
        }
        let data = std::sync::Arc::new(crate::sampler::SampleData { left, right, rate: 48000 });
        vm.set_sampler_slot(0, crate::sampler::SamplerSlot { data, cfg: Default::default() });
        vm.set_track_mix(TAPE, Param::EqLow, 6.0);
        vm.note_on_channel(60, 1.0, TAPE);
        run(&mut vm, 0.6);
        let after: Vec<_> = (0..4800).map(|_| vm.render_next()).collect();
        assert!(after.iter().all(|s| s.0.is_finite() && s.1.is_finite()), "it got out");
        after.iter().fold(0.0f32, |m, s| m.max(s.0.abs()))
    };
    let (whole, broken) = (peak(false), peak(true));
    assert!(whole > 0.01 && (broken / whole - 1.0).abs() < 0.1, "{broken}, and without it {whole}");
}

/// What isn't a number, or is far too large, is silence. Everything else
/// passes as it is, to the bit.
#[test]
fn a_broken_sample_is_silence() {
    for broken in [(f32::NAN, 0.1), (0.1, f32::INFINITY), (f32::INFINITY, f32::NEG_INFINITY), (-1e38, 0.0)] {
        assert_eq!(sound(broken), (0.0, 0.0), "{broken:?} gets through");
    }
    for x in [0.0f32, -0.0, 1e-42, -30.0, 9e5] {
        let (l, r) = sound((x, -0.5));
        assert_eq!((l.to_bits(), r), (x.to_bits(), -0.5));
    }
}

/// A send opened or shut under a sounding note glides like the fader (it
/// used to jump, and the room rang with the click), and one set before the
/// first note is there from its first sample. On the keys a macro turns it, and
/// it glides as well.
#[test]
fn a_send_glides_under_a_note() {
    use crate::song::Param;
    const TRACK: u16 = 3;
    // where the echo send stands, read against the reverb's, which stays
    let step = |vm: &mut VoiceManager| {
        vm.turn_macros();
        let f = vm.desk_next();
        let (dry, room) = (f.left + f.right, f.sends.reverb.0 + f.sends.reverb.1);
        (dry.abs() > 0.05).then(|| {
            assert!((room / dry - 0.5).abs() < 0.01, "the reverb's: {}", room / dry);
            0.5 * (f.sends.echo.0 + f.sends.echo.1) / room
        })
    };
    for channel in [TRACK, 0] {
        let mut vm = VoiceManager::new(48000.0, 8);
        match channel {
            0 => crate::patch::load(&mut vm, "macro room=1 reverb_send=0..0.5\nmacro far echo_send=0..1\n").unwrap(),
            _ => vm.set_track_mix(channel, Param::ReverbSend, 0.5),
        }
        vm.set(Param::Sustain, 1.0);
        vm.note_on_channel(57, 1.0, channel);
        let mut heard = 0;
        let mut last = 0.0f32;
        for (to, samples) in [(0.0, 4800), (1.0, 14400), (0.0, 48000)] {
            match channel {
                0 => vm.set(Param::Macro2, to),
                _ => vm.set_track_mix(channel, Param::EchoSend, to),
            }
            let mut since = 0;
            for _ in 0..samples {
                since += 1;
                if let Some(echo) = step(&mut vm) {
                    // (0.001 of the way each sample)
                    assert!((echo - last).abs() < 0.0011 * since as f32, "channel {channel}: {last} -> {echo}");
                    last = echo;
                    since = 0;
                    heard += 1;
                }
            }
            assert!((last - to).abs() < 1e-3, "channel {channel} gets there: {last} for {to}");
        }
        assert!(heard > 20000, "channel {channel}: {heard}");
    }
}

/// A send that moves together with a note has all of that note: on the
/// track's own strip and on its bus's, set just ahead of the note or up to a
/// tape's delay after it.
#[test]
fn a_send_thrown_on_a_note_lands_with_it() {
    use crate::song::Param;
    const TRACK: u16 = 3;
    const OTHER: u16 = 4;
    for on_a_bus in [false, true] {
        for late in [0usize, 1300] {
            let mut vm = VoiceManager::new(48000.0, 8);
            vm.set(Param::Sustain, 1.0);
            let (strip, second) = match on_a_bus {
                false => (TRACK, TRACK),
                true => (BUS_CHANNEL_BASE, OTHER),
            };
            if on_a_bus {
                vm.set_bus(BUS_CHANNEL_BASE, &[TRACK, OTHER]);
            }
            vm.set_track_mix(strip, Param::ReverbSend, 0.5);
            // one note rings on, and the throw comes with the next
            vm.note_on_channel(57, 1.0, TRACK);
            run(&mut vm, 0.2);
            for to in [1.0f32, 0.0, 0.7] {
                if late == 0 {
                    vm.set_track_mix(strip, Param::EchoSend, to);
                }
                vm.note_on_channel(64, 1.0, second);
                for _ in 0..late {
                    vm.desk_next();
                }
                if late > 0 {
                    vm.set_track_mix(strip, Param::EchoSend, to);
                }
                let mut heard = 0;
                for i in 0..2400 {
                    let s = vm.desk_next().sends;
                    // the reverb's send stays at a half, so the strip is twice that
                    for (echo, room) in [(s.echo.0, s.reverb.0), (s.echo.1, s.reverb.1)] {
                        let want = to * 2.0 * room;
                        assert!(
                            (echo - want).abs() < 1e-5,
                            "bus {on_a_bus}, {late} late, sample {i}, send {to}: {echo} for {want}"
                        );
                        heard += (room.abs() > 0.025) as usize;
                    }
                }
                assert!(heard > 1000, "{heard}");
                vm.note_off_channel(64, second);
                run(&mut vm, 0.2);
            }
        }
    }
}

/// A voice outside the room takes back what the room's knob sends of it now,
/// wherever the player turns that, and has a send of its own on top.
#[test]
fn a_voice_outside_the_room_follows_its_knob() {
    use crate::song::Param;
    const VOICE: u16 = crate::sampler::SAMPLER_CHANNEL_BASE;
    let mut vm = VoiceManager::new(48000.0, 8);
    let send = |vm: &VoiceManager| vm.channel_mix[&VOICE].sends[2];
    let gets = |vm: &VoiceManager| vm.reverb.wet() + send(vm);
    vm.set_aside(&[VOICE]);
    assert!((gets(&vm) - crate::reverb::WET * VOICE_ROOM).abs() < 1e-6, "{}", gets(&vm));
    vm.set(Param::ReverbWet, 1.0);
    assert!((gets(&vm) - VOICE_ROOM).abs() < 1e-6, "{}", gets(&vm));
    vm.set_track_mix(VOICE, Param::ReverbSend, 0.3);
    assert!((gets(&vm) - VOICE_ROOM - 0.3).abs() < 1e-6, "{}", gets(&vm));
    vm.set(Param::ReverbWet, 0.0);
    assert_eq!(send(&vm), 0.3);
    // the next song has none: nothing is left on the strip
    vm.set(Param::ReverbWet, 0.5);
    vm.set_aside(&[]);
    assert_eq!(send(&vm), 0.3);
}

/// An instrument that breaks falls silent, and a note beside it plays on,
/// behind the instrument's own filter, in the room and in the master.
#[test]
fn a_broken_instrument_falls_silent() {
    use crate::physical::{InstrumentKind, InstrumentSpec, ModeSet, INSTRUMENT_CHANNEL_BASE};
    use crate::song::Param;
    const BODY: u16 = INSTRUMENT_CHANNEL_BASE;
    let mut vm = VoiceManager::new(48000.0, 8);
    let kind = InstrumentKind::Modal(ModeSet::preset("glass").unwrap());
    vm.set_instrument(0, &InstrumentSpec { kind, excite: None });
    vm.set_track_mix(BODY, Param::EqLow, 6.0);
    vm.set_track_mix(BODY, Param::ReverbSend, 0.5);
    vm.set(Param::Sustain, 1.0);
    vm.note_on(57, 1.0);
    vm.note_on_channel(60, 1.0, BODY);
    run(&mut vm, 0.1);
    let body = vm.instruments[0].as_mut().unwrap();
    assert!((0..100).any(|_| body.render(0.0).0.abs() > 1e-3), "it doesn't sound");
    // (one broken sample into it stays in its modes)
    body.render(f32::NAN);
    assert!((0..100).all(|_| body.render(0.0) == (0.0, 0.0)), "it plays on, or lets out what isn't a number");
    let mut heard = 0.0f32;
    for i in 0..9600 {
        let (l, r) = vm.render_next();
        assert!(l.is_finite() && r.is_finite(), "it got out, sample {i}");
        heard = heard.max(l.abs());
    }
    assert!(heard > 0.01, "the note beside it isn't heard: {heard}");
}

/// A fader moved together with a track's first sound is there with it, and
/// one moved while the track sounds glides. That holds for a guitar and a
/// violin too, whose events come ahead of their beat. (Theirs used to jump.)
/// A send goes along with the fader, but under strokes it jumps.
#[test]
fn a_fader_glides_once_a_track_is_heard_however_it_plays() {
    use crate::song::{dispatch, parse_song_text, register_part, Part};
    for track in [
        "track it\n>2 A3:6\n",
        "track it guitar=steel\nR:2 C:6=d...........\n",
        "track it violin=strad\nR:2 A4:6d\n",
    ] {
        let lane = "0.25 >2 0.5 >4 0.1";
        let song = parse_song_text(&format!(
            "bpm 120\n{track}automate it.gain\n{lane}\nautomate it.echo_send\n{lane}\n"
        ))
        .unwrap();
        let channel = song.tracks.iter().find(|t| t.0 == "it").unwrap().1;
        let mut vm = VoiceManager::new(48000.0, 8);
        register_part(&mut vm, &song, Part::Whole);
        let mut events = song.events.iter().peekable();
        let (mut heard, mut last) = (false, 0.0f32);
        for i in 0..3 * 48000 {
            while let Some(e) = events.next_if(|e| e.time <= i as f64 / 48000.0) {
                dispatch(&mut vm, &e.kind);
            }
            vm.desk_next();
            let strip = &vm.channel_mix[&channel];
            let echo = match track.contains('=') {
                true => strip.sends[1],
                false => strip.cur_gain,
            };
            // (the send arrives in the end, the fader stays a hair away)
            let off = (strip.cur_sends[1] - echo).abs();
            assert!(off < 1e-4, "{track:?}, sample {i}: the send is off by {off}");
            if !strip.fresh && !heard {
                heard = true;
                // (a hand on the strings can be heard before the beat)
                assert!(i > 24000, "{track:?} is heard at sample {i}");
                if i >= 48000 {
                    assert_eq!(strip.cur_gain, 0.5, "{track:?}: there with the first sound");
                }
            } else if heard {
                let step = (strip.cur_gain - last).abs();
                assert!(step < 0.0011, "{track:?}, sample {i}: jumps by {step}");
            }
            last = strip.cur_gain;
        }
        assert!(heard && (last - 0.1).abs() < 1e-3, "{track:?} ends at {last}");
        let strip = &vm.channel_mix[&channel];
        assert_eq!(strip.cur_sends, strip.sends, "{track:?}: the send has arrived");
    }
}

#[test]
fn a_track_compressor_evens_its_part_and_out_is_transparent() {
    let take = |vel: f32, comp: Option<f32>| {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.warm_up();
        if let Some(t) = comp {
            vm.set_track_mix(DRUM_CHANNEL, crate::song::Param::TrackComp, t);
        }
        let mut out = Vec::new();
        for i in 0..96000 {
            if i % 12000 == 0 {
                vm.note_on_channel(36, vel, DRUM_CHANNEL);
            }
            out.push(vm.render_next().0);
        }
        out
    };
    assert_eq!(take(1.0, None), take(1.0, Some(0.0)), "comp 0 must leave the strip untouched");
    // What it promises whatever the drum's shape: a loud loop and a soft one
    // come out closer together. (Whether one loop gets more or less spiky
    // depends on the drum: a kick that holds its level is dense already.)
    // Judged in steady state: the detector starts from rest, so the very
    // first hit is always let through at full level.
    let range = |comp| {
        let rms = |vel| {
            let x = &take(vel, comp)[24000..];
            10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).log10()
        };
        rms(1.0) - rms(0.3)
    };
    let (dry, on) = (range(None), range(Some(-30.0)));
    assert!(on < dry - 3.0, "loud over soft: {on:.1} dB compressed, {dry:.1} dB dry");
}

/// Width scales only the side signal of the finished mix: 0 folds it to
/// mono, and a narrower image keeps the mid untouched.
#[test]
fn width_scales_the_side_and_keeps_the_mid() {
    let take = |width: f32| {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.warm_up();
        crate::patch::load(&mut vm, crate::patch::FACTORY[0].1).unwrap();
        vm.set(Param::Spread, 0.8);
        vm.set(Param::ChorusDepth, 0.6);
        vm.set(Param::Width, width);
        for n in [48, 55, 60, 64, 67, 71] {
            vm.note_on(n, 0.8);
        }
        let (mut m2, mut s2) = (0.0f64, 0.0f64);
        for i in 0..48000 {
            let (l, r) = vm.render_next();
            if i > 4800 {
                m2 += ((l + r) * (l + r)) as f64;
                s2 += ((l - r) * (l - r)) as f64;
            }
        }
        (m2, s2)
    };
    let (m_full, s_full) = take(1.0);
    let (m_half, s_half) = take(0.5);
    let (_, s_mono) = take(0.0);
    assert!(s_full > 1e-3 * m_full, "the reference take must be stereo");
    assert!(
        s_mono < 1e-9 * m_full,
        "width 0 must be mono: side {s_mono}"
    );
    let ratio = s_half / s_full;
    assert!(
        (ratio - 0.25).abs() < 0.03,
        "width 0.5 must quarter the side power: {ratio}"
    );
    assert!(
        (m_half / m_full - 1.0).abs() < 0.01,
        "width must leave the mid alone"
    );
}

/// Spread 0 keeps every note dead center (exactly mono); spread up fans
/// a chord across both speakers, balanced about the middle.
#[test]
fn spread_fans_a_chord_across_the_field() {
    let chord = |spread: f32| {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.warm_up();
        crate::patch::load(&mut vm, crate::patch::FACTORY[0].1).unwrap();
        vm.set(Param::Spread, spread);
        for n in [48, 55, 60, 64, 67, 71] {
            vm.note_on(n, 0.8);
        }
        let (mut l2, mut r2, mut s2) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..48000 {
            let (l, r) = vm.render_next();
            if i > 4800 {
                l2 += (l * l) as f64;
                r2 += (r * r) as f64;
                s2 += ((l - r) * (l - r)) as f64;
            }
        }
        (l2, r2, s2 / (l2 + r2))
    };
    let (_, _, side) = chord(0.0);
    assert!(side < 1e-9, "spread 0 must be mono, side ratio {side}");
    let (l2, r2, side) = chord(0.7);
    assert!(side > 0.05, "spread 0.7 barely widened the chord: {side}");
    let balance = 10.0 * (l2 / r2).log10();
    assert!(
        balance.abs() < 1.5,
        "chord leans {balance:.2} dB to one side"
    );
}

/// The fan: slot 0 in the middle, then right and left a quarter of the
/// way out per pair, the edges from slot 7 on; a fan track's note takes
/// the lowest slot its held notes leave free, and a stack shares it.
#[test]
fn a_fan_track_takes_the_lowest_free_slot() {
    let fan: Vec<f32> = (0..11).map(fan_position).collect();
    assert_eq!(fan, [0.0, 0.25, -0.25, 0.5, -0.5, 0.75, -0.75, 1.0, -1.0, 1.0, -1.0]);
    let mut vm = VoiceManager::new(48000.0, 16);
    let mut p = ParamValues::neutral();
    p.spread = 0.8;
    p.spread_mode = 1.0;
    vm.set_channel_params(1, p);
    let slot_of = |vm: &VoiceManager, note: u8| {
        let slots: Vec<u8> = vm
            .voices
            .iter()
            .filter(|v| v.is_held() && v.note == Some(note))
            .map(|v| v.fan_slot())
            .collect();
        assert_eq!(slots.len(), 1, "note {note} on {} cards", slots.len());
        slots[0]
    };
    for n in [36, 43, 52, 55, 60] {
        vm.note_on_channel(n, 0.8, 1);
    }
    let slots: Vec<u8> = [36, 43, 52, 55, 60].iter().map(|&n| slot_of(&vm, n)).collect();
    assert_eq!(slots, [0, 1, 2, 3, 4]);
    // a note let go frees its slot; the next note takes it
    vm.note_off_channel(43, 1);
    vm.note_on_channel(47, 0.8, 1);
    assert_eq!(slot_of(&vm, 47), 1);
    // another track's notes keep their own slots
    let mut q = ParamValues::neutral();
    q.spread_mode = 1.0;
    vm.set_channel_params(2, q);
    vm.note_on_channel(72, 0.8, 2);
    assert_eq!(slot_of(&vm, 72), 0);
}

/// Successive notes land spread across the field and balance about the
/// center: the rotating-assigner model behind `spread`.
#[test]
fn stereo_positions_balance_over_any_few_notes() {
    for start in 1..200u64 {
        let p: Vec<f32> = (start..start + 4).map(stereo_position).collect();
        let mean = p.iter().sum::<f32>() / 4.0;
        let (lo, hi) = p
            .iter()
            .fold((1f32, -1f32), |(a, b), &x| (a.min(x), b.max(x)));
        // the golden-ratio sequence's worst four-note mean is 0.382
        assert!(mean.abs() < 0.39, "notes {start}..+4 lean {mean}");
        assert!(hi - lo > 1.0, "notes {start}..+4 bunch up: {p:?}");
    }
}

/// A unison patch must claim COUNT cards for one note, each a distinct
/// circuit — the mechanism behind analog thickness. A count of 3 with
/// spread must light three voices whose pitches straddle the target.
#[test]
fn unison_stacks_detuned_cards() {
    let sr = 48000.0;
    let mut vm = VoiceManager::new(sr, 16);
    let mut p = ParamValues::neutral();
    p.unison = 3.0;
    p.unison_detune = 20.0;
    vm.set_channel_params(1, p);
    vm.note_on_channel(69, 0.9, 1); // A4 on channel 1
    let mut offsets: Vec<_> = vm
        .voices
        .iter()
        .filter(|v| v.is_held())
        .map(|v| v.unison_cents_for_test())
        .collect();
    offsets.sort_by(f32::total_cmp);
    assert_eq!(offsets.len(), 3, "unison 3 should claim three cards");
    assert_eq!(offsets, [-10.0, 0.0, 10.0]);
    // A plain note claims exactly one.
    let mut vm2 = VoiceManager::new(sr, 16);
    vm2.note_on(69, 0.9);
    assert_eq!(vm2.voices.iter().filter(|v| v.is_held()).count(), 1);
}

#[test]
fn pitch_shift_is_independent_and_lands_on_exact_semitones() {
    let mut vm = VoiceManager::new(48000.0, 8);
    vm.set_channel_params(1, ParamValues::neutral());
    vm.set_channel_params(2, ParamValues::neutral());
    vm.note_on_channel(60, 0.8, 1);
    vm.note_on_channel(64, 0.8, 2);
    vm.set_channel_param(1, Param::PitchShift, -12.0);
    vm.set_channel_param(2, Param::PitchShift, 7.0);

    let low = vm
        .voices
        .iter()
        .find(|v| v.is_held() && v.channel() == 1)
        .unwrap()
        .pitch_shift_target_for_test();
    let high = vm
        .voices
        .iter()
        .find(|v| v.is_held() && v.channel() == 2)
        .unwrap()
        .pitch_shift_target_for_test();
    assert!(
        (low - 0.5).abs() < 1e-6,
        "-12 semitones must land one octave down"
    );
    assert!((high - (7.0f32 / 12.0).exp2()).abs() < 1e-6);
}

#[test]
fn output_trim_closes_voice_and_effect_returns() {
    let sr = 48000.0;
    let mut vm = VoiceManager::new(sr, 8);
    vm.set(Param::ReverbWet, 0.8);
    vm.set(Param::ReverbDecay, 0.98);
    vm.note_on(57, 0.9);
    for _ in 0..(sr as usize / 2) {
        vm.render_next();
    }
    vm.set(Param::Output, 0.0);
    let mut final_peak = 0.0f32;
    for i in 0..(sr as usize / 20) {
        let (l, r) = vm.render_next();
        if i > sr as usize / 25 {
            final_peak = final_peak.max(l.abs()).max(r.abs());
        }
    }
    assert!(
        final_peak < 1e-3,
        "post-effects output must close a held voice and its hall, peak={final_peak}"
    );
}

/// The bus compressor is OUT by default and OUT means a wire: an engine
/// whose compressor knobs have all been moved (but not switched in)
/// renders bit-for-bit what an untouched engine renders.
#[test]
fn an_out_bus_compressor_leaves_the_mix_bit_identical() {
    let sr = 48000.0;
    let render = |touch: bool| {
        let mut vm = VoiceManager::new(sr, 8);
        if touch {
            for (p, v) in [
                (Param::CompThreshold, -48.0),
                (Param::CompRatio, 10.0),
                (Param::CompAttack, 0.0),
                (Param::CompRelease, 0.0),
                (Param::CompMakeup, 15.0),
                (Param::CompMix, 0.4),
                (Param::CompScHpf, 250.0),
            ] {
                vm.set(p, v);
            }
        }
        vm.set(Param::ReverbWet, 0.5);
        vm.note_on(57, 0.9);
        vm.note_on_channel(36, 0.9, crate::drums::DRUM_CHANNEL);
        (0..sr as usize)
            .map(|_| {
                let (l, r) = vm.render_next();
                (l.to_bits(), r.to_bits())
            })
            .collect::<Vec<_>>()
    };
    assert!(
        render(false) == render(true),
        "an OUT compressor touched the mix"
    );
    // ...and switched IN it does compress the same program
    let mut vm = VoiceManager::new(sr, 8);
    vm.set(Param::CompIn, 1.0);
    vm.set(Param::CompThreshold, -40.0);
    vm.note_on(57, 0.9);
    for _ in 0..(sr as usize / 2) {
        vm.render_next();
    }
    assert!(
        vm.comp_gain_reduction_db() > 3.0,
        "the meter should show the compressor working: {}",
        vm.comp_gain_reduction_db()
    );
}

/// `duck_from=`: the strip's envelope rises over the attack, sits at
/// full for the hold, and releases, keyed by its source channel's
/// notes alone — a keyed strip no longer hears every kick.
#[test]
fn a_keyed_duck_attacks_holds_and_releases() {
    let sr = 48000.0;
    let mut vm = VoiceManager::new(sr, 8);
    vm.set_channel_param(1, Param::DuckAmount, 1.0);
    vm.set_channel_param(1, Param::DuckAttack, 0.01);
    vm.set_channel_param(1, Param::DuckHold, 0.05);
    vm.set_channel_param(1, Param::DuckRelease, 0.02);
    vm.add_duck_key(
        1,
        DuckKey {
            channel: 2,
            filter: KeyFilter::Any,
            depth: 1.0,
            band: None,
        },
    );
    let env = |vm: &VoiceManager| vm.channel_mix[&1].duck_dip();
    vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
    vm.render_next();
    assert_eq!(env(&vm), 0.0, "a keyed strip must ignore the kick");
    vm.note_on_channel(60, 1.0, 2);
    let mut seen = Vec::new();
    for _ in 0..(sr * 0.2) as usize {
        vm.render_next();
        seen.push(env(&vm));
    }
    assert!((seen[239] - 0.5).abs() < 0.01, "5 ms into a 10 ms attack: {}", seen[239]);
    assert!(seen[480..2880].iter().all(|&e| e == 1.0), "the hold must sit at full");
    assert!(seen[2900] < 1.0, "the release must start after the hold");
    assert!(seen[7680] < 0.01, "five time constants on: {}", seen[7680]);
    // a filtered key: only that drum voice
    let mut vm = VoiceManager::new(sr, 8);
    vm.set_channel_param(1, Param::DuckAmount, 1.0);
    vm.add_duck_key(
        1,
        DuckKey {
            channel: DRUM_CHANNEL,
            filter: KeyFilter::Drum(DrumVoice::Snare),
            depth: 1.0,
            band: None,
        },
    );
    vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
    assert_eq!(env(&vm), 0.0);
    vm.note_on_channel(38, 1.0, DRUM_CHANNEL);
    assert_eq!(env(&vm), 1.0);
}

/// Several keys on one strip: at every sample it is ducked as far as the
/// deepest of them alone would duck it, through attack, hold and release.
#[test]
fn the_deepest_key_ducks_the_strip() {
    let sr = 48000.0;
    let key = |drum, depth| DuckKey {
        channel: DRUM_CHANNEL,
        filter: KeyFilter::Drum(drum),
        depth,
        band: None,
    };
    let kick = key(DrumVoice::Kick, 0.95);
    let snare = key(DrumVoice::Snare, 0.6);
    let hat = key(DrumVoice::ClosedHat, 1.0);
    let mut vm = VoiceManager::new(sr, 8);
    let strips: [(u16, &[DuckKey]); 4] =
        [(1, &[kick]), (2, &[snare]), (3, &[hat]), (4, &[kick, snare, hat])];
    for (channel, keys) in strips {
        vm.set_channel_param(channel, Param::DuckAmount, 1.0);
        vm.set_channel_param(channel, Param::DuckAttack, 0.002);
        vm.set_channel_param(channel, Param::DuckHold, 0.045);
        vm.set_channel_param(channel, Param::DuckRelease, 0.05);
        for &k in keys {
            vm.add_duck_key(channel, k);
        }
    }
    let mut deepest = [0; 3];
    for i in 0..(sr * 0.8) as usize {
        match i {
            0 | 19200 => vm.note_on_channel(36, 1.0, DRUM_CHANNEL),
            4800 => vm.note_on_channel(38, 1.0, DRUM_CHANNEL),
            24000 => vm.note_on_channel(42, 1.0, DRUM_CHANNEL),
            _ => {}
        }
        vm.render_next();
        let dip = |channel: u16| vm.channel_mix[&channel].duck_dip();
        let alone = [dip(1), dip(2), dip(3)];
        let most = alone.iter().fold(0.0f32, |a, &b| a.max(b));
        assert_eq!(dip(4), most, "sample {i}: {alone:?}");
        if most > 0.0 {
            deepest[alone.iter().position(|&d| d == most).unwrap()] += 1;
        }
        // (while each holds)
        match i {
            1000 => assert_eq!(dip(4), 0.95),
            5800 => assert_eq!(dip(4), 0.6),
            25000 => assert_eq!(dip(4), 1.0),
            _ => {}
        }
    }
    assert!(deepest.iter().all(|&n| n > 1000), "each has its turn: {deepest:?}");
}

/// A duck turned up late, by automation, dips as far as if it had been up all
/// along: its keys and its listed hits ran the envelope meanwhile.
#[test]
fn a_duck_turned_up_late_is_where_it_would_have_been() {
    let mut vm = VoiceManager::new(48000.0, 8);
    let key = DuckKey { channel: 9, filter: KeyFilter::Any, depth: 0.7, band: None };
    let (early, late) = ([1, 2], [3, 4]);
    for channel in early.into_iter().chain(late) {
        vm.set_channel_param(channel, Param::DuckRelease, 0.3);
        vm.set_channel_param(channel, Param::DuckAmount, if channel < 3 { 0.8 } else { 0.0 });
    }
    for keyed in [early[0], late[0]] {
        vm.add_duck_key(keyed, key);
    }
    let dips = |vm: &VoiceManager| [1, 2, 3, 4].map(|c| vm.channel_mix[&c].dip);
    run(&mut vm, 0.01);
    assert_eq!(dips(&vm), [0.0; 4], "nothing has fired");
    vm.note_on_channel(60, 1.0, 9);
    for listed in [early[1], late[1]] {
        vm.duck_hit(listed);
    }
    run(&mut vm, 0.05);
    let [keyed, hit, ..] = dips(&vm);
    assert!(keyed > 0.3 && hit > 0.5, "{keyed} {hit}");
    assert_eq!(dips(&vm)[2..], [0.0; 2], "no amount, no dip");
    for channel in late {
        vm.set_channel_param(channel, Param::DuckAmount, 0.8);
    }
    vm.render_next();
    let [keyed, hit, keyed_late, hit_late] = dips(&vm);
    assert_eq!([keyed_late, hit_late], [keyed, hit]);
}

/// With no attack and no hold the envelope is the original kick duck,
/// sample for sample: snap to 1, then `env *= decay` from the very
/// next render.
#[test]
fn the_plain_kick_duck_is_unchanged() {
    let sr = 48000.0;
    let mut vm = VoiceManager::new(sr, 8);
    vm.set_channel_param(1, Param::DuckAmount, 0.8);
    vm.set_channel_param(1, Param::DuckRelease, 0.3);
    vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
    let decay = duck_decay_for(0.3, sr);
    let mut want = 1.0f32;
    for _ in 0..4800 {
        vm.render_next();
        want *= decay;
        assert_eq!(vm.channel_mix[&1].duck_dip(), want);
    }
}

/// The strip compressor answers the bus compressor's knobs: 10:1
/// takes more off the same loop than the default 4:1, and a knob set
/// before `comp=` puts it in is remembered.
#[test]
fn the_strip_compressor_takes_the_bus_knobs() {
    let take = |ratio: Option<f32>| {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.warm_up();
        if let Some(r) = ratio {
            vm.set_channel_param(DRUM_CHANNEL, Param::CompRatio, r);
        }
        vm.set_channel_param(DRUM_CHANNEL, Param::TrackComp, -30.0);
        let mut e = 0.0f64;
        for i in 0..96000 {
            if i % 12000 == 0 {
                vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
            }
            let (l, _) = vm.render_next();
            if i > 24000 {
                e += (l * l) as f64;
            }
        }
        e
    };
    let (four, ten) = (take(None), take(Some(10.0)));
    assert!(ten < four * 0.8, "10:1 {ten} vs 4:1 {four}");
    // the ratio is continuous: 6:1 lands between the two, and asking
    // for 4 is exactly the default 4:1 position
    let six = take(Some(6.0));
    assert!(ten < six && six < four, "6:1 {six} between 10:1 {ten} and 4:1 {four}");
    assert_eq!(take(Some(4.0)), four);
    // unscoped, the same knob is the bus compressor's, not a strip's
    let mut vm = VoiceManager::new(48000.0, 8);
    vm.set_channel_param(0, Param::CompRatio, 10.0);
    assert!(vm.channel_mix.get(&0).is_none());
    assert_eq!(vm.params.comp_ratio, 10.0);
    // past the old switch's top: 20:1 is a ratio, not a clamp to 2
    vm.set_channel_param(0, Param::CompRatio, 20.0);
    assert_eq!(vm.params.comp_ratio, 20.0);
}

/// The sidechain must hear the kick by EITHER route. The reserved low
/// sliver (note 0) exists because Logic gives software-instrument
/// tracks no MIDI channel control, so in that host it is the only
/// kick a user can play — and the duck used to test raw GM note
/// numbers, so `duck=` silently did nothing there.
#[test]
fn the_duck_fires_from_either_kick_route() {
    let sr = 48000.0;
    let fired = |note: u8| -> bool {
        let mut vm = VoiceManager::new(sr, 8);
        vm.set_channel_param(1, Param::DuckAmount, 0.8);
        vm.note_on_channel(note, 0.9, crate::drums::DRUM_CHANNEL);
        vm.channel_mix.get(&1).map_or(false, |m| m.duck_dip() > 0.5)
    };
    assert!(fired(36), "GM kick must duck");
    assert!(fired(35), "the GM kick's alias must duck");
    assert!(fired(0), "the reserved low-sliver kick must duck too");
    // and only the kick
    for note in [1u8, 2, 3, 4, 5, 37, 38, 39, 42, 46] {
        assert!(
            !fired(note),
            "note {note} is not the kick and must not duck"
        );
    }
}

/// The host picks the sample rate and hosts do probe them. Every
/// circuit whose corner frequency is written in Hz has to be pinned
/// under Nyquist, or it does not detune — it OSCILLATES, and the
/// host gets a diverging buffer from a plugin it already suspects.
/// This drives the whole engine, effects included, at every rate in
/// the supported band.
#[test]
fn the_whole_engine_is_stable_across_the_supported_rate_band() {
    for sr in [
        crate::MIN_SAMPLE_RATE as f32,
        11025.0,
        12000.0,
        16000.0,
        22050.0,
        44100.0,
        96000.0,
        192000.0,
    ] {
        let mut vm = VoiceManager::new(sr, 8);
        // every effect on, so nothing hides behind a dry default
        vm.set(Param::ChorusMix, 0.6);
        for (p, v) in [
            (Param::ReverbWet, 0.6),
            (Param::SpringWet, 0.6),
            (Param::FuzzAmount, 0.7),
            (Param::TapeDrive, 0.7),
            (Param::TapeAge, 0.6),
            (Param::TapeWow, 0.5),
            (Param::TapeFlutter, 0.5),
            (Param::CompIn, 1.0),
            (Param::CompThreshold, -40.0),
            (Param::CompRatio, 10.0),
            (Param::CompAttack, 0.0),
            (Param::CompMakeup, 15.0),
        ] {
            vm.set(p, v);
        }
        vm.note_on(57, 0.9);
        vm.note_on(64, 0.8);
        for note in [36u8, 38, 37, 39, 42, 46] {
            vm.note_on_channel(note, 0.9, crate::drums::DRUM_CHANNEL);
        }
        let mut peak = 0.0f32;
        for k in 0..(2 * sr as usize) {
            let (l, r) = vm.render_next();
            assert!(l.is_finite() && r.is_finite(), "sr {sr} non-finite at {k}");
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak < 1e3, "sr {sr} blew up, peak {peak}");
    }
}

/// A note bend (`C4:2>G3`) read off oscillator 1's running frequency
/// against the same card unbent: halfway along a straight bend the
/// note sits half the interval away, it lands on the target when the
/// held length runs out, and it holds there through the release.
#[test]
fn a_note_bend_lands_on_its_target_and_holds() {
    let sr = 48000.0;
    let (semis, secs) = (-5.0f32, 0.25f32);
    let run = |bend: bool| -> Vec<f32> {
        let mut vm = VoiceManager::new(sr, 4);
        vm.set_channel_params(1, ParamValues::default());
        vm.note_on_channel(60, 1.0, 1);
        if bend {
            vm.bend_note(1, 60, semis, secs);
        }
        let mut hz = Vec::new();
        for n in 0..(0.45 * sr) as usize {
            if n == (secs * sr) as usize {
                vm.note_off_channel(60, 1);
            }
            vm.render_next();
            let v = vm.voices.iter().find(|v| v.note == Some(60)).unwrap();
            hz.push(v.oscs[0].last_hz());
        }
        hz
    };
    let (bent, flat) = (run(true), run(false));
    let ratio = |n: usize| bent[n] / flat[n];
    let want = |frac: f32| (semis * frac / 12.0).exp2();
    let half = (0.5 * secs * sr) as usize;
    assert!((ratio(half) / want(0.5) - 1.0).abs() < 2e-3, "halfway: {}", ratio(half));
    let end = (secs * sr) as usize + 10;
    assert!((ratio(end) / want(1.0) - 1.0).abs() < 2e-3, "landed: {}", ratio(end));
    let late = (0.44 * sr) as usize;
    assert!((ratio(late) / want(1.0) - 1.0).abs() < 2e-3, "held: {}", ratio(late));
    // a bend on a note nobody holds, or on a kit, does nothing
    let mut vm = VoiceManager::new(sr, 4);
    vm.bend_note(1, 61, 3.0, 0.1);
    vm.bend_note(DRUM_CHANNEL, 36, 3.0, 0.1);
    vm.render_next();
}

#[test]
fn renders_sound_and_decays() {
    let sr = 44100;
    let mut vm = VoiceManager::new(sr as f32, 8);
    vm.set(Param::FilterEnvAmount, 2.0);
    vm.note_on(57, 0.9);
    vm.note_on(64, 0.8);

    let mut peak: f32 = 0.0;
    for _ in 0..sr {
        let (l, r) = vm.render_next();
        assert!(l.is_finite() && r.is_finite(), "non-finite sample");
        assert!(l.abs() <= 1.0 && r.abs() <= 1.0, "sample out of range");
        peak = peak.max(l.abs()).max(r.abs());
    }
    assert!(peak > 0.05, "held notes should be audible, peak={}", peak);

    vm.note_off(57);
    vm.note_off(64);
    // Render 4 s of tail; the last quarter second should be near-silent
    let mut tail: f32 = 0.0;
    for i in 0..(4 * sr) {
        let (l, r) = vm.render_next();
        if i >= 4 * sr - sr / 4 {
            tail = tail.max(l.abs()).max(r.abs());
        }
    }
    assert!(
        tail < 0.02,
        "output should decay after release, tail={}",
        tail
    );
}

/// US 3,991,645: glide lags the CV before the expo converter, so a new
/// note starts at the previous note's pitch and settles exponentially.
#[test]
fn glide_swoops_from_previous_note() {
    let sr = 44100.0;
    // Schmitt-trigger crossing counter: hysteresis at 20% of the window
    // peak, so harmonic ripple near zero can't double-count cycles
    let count_crossings = |samples: &[f32]| -> usize {
        let peak = samples.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        let th = peak * 0.2;
        let mut low = true;
        let mut count = 0;
        for &s in samples {
            if low && s > th {
                count += 1;
                low = false;
            } else if !low && s < -th {
                low = true;
            }
        }
        count
    };
    let mut vm = VoiceManager::new(sr, 8);
    vm.set(Param::Glide, 0.3);
    // Sine, zero detune, no reverb: exactly one rising crossing per cycle
    vm.set(Param::WaveformSel, Waveform::Sine as u8 as f32);
    vm.set(Param::Detune, 0.0);
    vm.set(Param::Attack, 0.003);
    vm.set(Param::Sustain, 1.0);
    vm.set(Param::Release, 0.01);
    vm.set(Param::ReverbWet, 0.0);

    // Establish the "previous note", then let it fully die away so the
    // measurement hears only the gliding voice
    vm.note_on(57, 0.9);
    for _ in 0..22050 {
        vm.render_next();
    }
    vm.note_off(57);
    for _ in 0..8820 {
        vm.render_next();
    }
    vm.note_on(69, 0.9);

    let mut early = Vec::with_capacity(4410);
    let mut late = Vec::with_capacity(4410);
    for i in 0..(sr as usize) {
        let (l, _) = vm.render_next();
        if i < 4410 {
            early.push(l);
        } else if i >= 39690 {
            late.push(l);
        }
    }
    let early_f = count_crossings(&early);
    let late_f = count_crossings(&late);
    assert!(
        (early_f as f32) < late_f as f32 * 0.85,
        "glide should start near the old pitch: early={early_f}, late={late_f} crossings"
    );
}

/// Glide is a linear constant-rate slew now: it must ARRIVE exactly
/// (no RC tail), a small interval must travel faster than a leap,
/// and chord members struck together must NOT glide in formation.
#[test]
fn glide_slews_linearly_and_chords_stay_in_tune() {
    let sr = 44100.0;
    let mut vm = VoiceManager::new(sr, 8);
    vm.warm_up();
    vm.set(Param::Glide, 0.2); // 0.2 s per octave
    vm.note_on(45, 0.8);
    for _ in 0..(0.1 * sr) as usize {
        vm.render_next();
    }
    // Legato leap of one octave: should be mid-glide at 0.1 s and
    // ARRIVED (exactly zero) shortly after 0.2 s
    vm.note_on(57, 0.8);
    for _ in 0..(0.1 * sr) as usize {
        vm.render_next();
    }
    let v57 = vm.voices.iter().find(|v| v.note == Some(57)).unwrap();
    let mid = v57.glide_remaining().abs();
    assert!(
        mid > 0.3 && mid < 0.7,
        "octave glide at halfway should have ~half remaining, got {mid}"
    );
    for _ in 0..(0.15 * sr) as usize {
        vm.render_next();
    }
    let v57 = vm.voices.iter().find(|v| v.note == Some(57)).unwrap();
    assert_eq!(
        v57.glide_remaining(),
        0.0,
        "linear glide must arrive EXACTLY, no asymptotic tail"
    );
    // A chord struck together must not swoop from the last note
    for _ in 0..(0.2 * sr) as usize {
        vm.render_next();
    }
    vm.note_on(60, 0.8);
    vm.note_on(64, 0.8);
    vm.note_on(67, 0.8);
    for n in [60u8, 64, 67] {
        let v = vm.voices.iter().find(|v| v.note == Some(n)).unwrap();
        assert_eq!(
            v.glide_remaining(),
            0.0,
            "chord member {n} must start in tune, not glide in formation"
        );
    }
}

/// The first note of a chord slides until the second one shows that it is a
/// chord. Then it is in tune, and nobody else's slide is cut short.
#[test]
fn a_chords_first_note_lands_with_the_second() {
    let (lead, stabs) = (1, 2);
    let mut vm = VoiceManager::new(44100.0, 8);
    let patch = ParamValues { glide: 0.2, unison: 2.0, ..ParamValues::neutral() };
    vm.set_channel_params(lead, patch);
    vm.set_channel_params(stabs, patch);
    let wait = |vm: &mut VoiceManager, seconds: f32| {
        for _ in 0..(44100.0 * seconds) as usize {
            vm.render_next();
        }
    };
    let slides = |vm: &VoiceManager, note: u8| -> Vec<bool> {
        let cards = vm.voices.iter().filter(|v| v.note == Some(note));
        cards.map(|v| v.glide_remaining() != 0.0).collect()
    };
    vm.note_on_channel(45, 0.8, lead);
    vm.note_on_channel(48, 0.8, stabs);
    wait(&mut vm, 0.1);
    vm.note_on_channel(69, 0.8, lead);
    vm.note_on_channel(60, 0.8, stabs);
    wait(&mut vm, 0.01);
    assert_eq!(slides(&vm, 60), [true, true], "alone, it slides from the last note");
    vm.note_on_channel(64, 0.8, stabs);
    assert_eq!(slides(&vm, 60), [false, false], "a chord's first note is in tune with the others");
    assert_eq!(slides(&vm, 64), [false, false]);
    assert_eq!(slides(&vm, 69), [true, true], "another track's note slides on");
    wait(&mut vm, 0.05);
    vm.note_on_channel(71, 0.8, lead);
    assert_eq!(slides(&vm, 69), [true, true], "a line's note slides on under the next one");
}

/// A track glides from its own last note, whatever another track struck since,
/// and also when another track strikes on the same beat.
#[test]
fn a_track_glides_from_its_own_last_note() {
    let (bass, pad) = (1, 2);
    let mut vm = VoiceManager::new(44100.0, 8);
    let mut patch = ParamValues::neutral();
    vm.set_channel_params(pad, patch);
    patch.glide = 0.2;
    vm.set_channel_params(bass, patch);
    let wait = |vm: &mut VoiceManager| {
        for _ in 0..4410 {
            vm.render_next();
        }
    };
    let slide = |vm: &VoiceManager, note: u8, channel: u16| {
        let voice = vm.voices.iter().find(|v| v.channel() == channel && v.note == Some(note)).unwrap();
        voice.glide_remaining()
    };

    vm.note_on_channel(33, 0.8, bass);
    assert_eq!(slide(&vm, 33, bass), 0.0, "the first note has nothing to glide from");
    wait(&mut vm);
    vm.note_on_channel(81, 0.8, pad);
    wait(&mut vm);
    vm.note_on_channel(45, 0.8, bass);
    assert_eq!(slide(&vm, 45, bass), -1.0, "an octave up, from the bass's own note and not from the pad's");
    wait(&mut vm);
    vm.note_on_channel(76, 0.8, pad);
    vm.note_on_channel(57, 0.8, bass);
    assert_eq!(slide(&vm, 57, bass), -1.0, "the pad's note on the same beat is no chord with the bass's");

    let (first, second) = (OSC_CHANNEL_BASE, OSC_CHANNEL_BASE + 1);
    vm.set_channel_params(first, patch);
    vm.set_channel_params(second, patch);
    vm.note_on_channel(45, 0.8, first);
    wait(&mut vm);
    vm.note_on_channel(57, 0.8, second);
    assert_eq!(slide(&vm, 57, second), -1.0, "the voices played by id are one player");
}

/// Three tracks have the panel's sound. Two glide each from its own last note,
/// the third, by `glide_from=any`, from whatever was struck last.
#[test]
fn tracks_on_the_panels_sound_glide_each_from_its_own_note() {
    use crate::song::{dispatch, parse_song_text, register_part, EventKind, Part};
    let song = parse_song_text(
        "bpm 60\n\
         track a\nA1 A2\nautomate a.glide\n0.5\n\
         track b\n>0.1 A4 A5\nautomate b.glide\n0.5\n\
         track c glide_from=any\n>0.2 [E3 B3] [E2 B2]\nautomate c.glide\n0.5\n",
    )
    .unwrap();
    let mut vm = VoiceManager::new(48000.0, 12);
    register_part(&mut vm, &song, Part::Whole);
    let mut events = song.events.iter().peekable();
    let mut slides = Vec::new();
    for i in 0..60_000 {
        let mut struck = Vec::new();
        while let Some(e) = events.next_if(|e| e.time <= i as f64 / 48000.0) {
            dispatch(&mut vm, &e.kind);
            if let EventKind::NoteOn { note, channel, .. } = e.kind {
                struck.push((note, channel));
            }
        }
        for (note, channel) in struck {
            let card = vm.voices.iter().find(|v| v.note == Some(note) && v.channel() == channel).unwrap();
            slides.push((note, (card.glide_remaining() * 12.0).round()));
        }
        vm.render_next();
    }
    let first = [(33, 0.0), (69, 0.0), (52, 17.0), (59, 0.0)];
    assert_eq!(slides[..4], first, "nothing of its own to glide from yet, and E3 comes from b's A4");
    let second = [(45, -12.0), (81, -12.0), (40, 41.0), (47, 0.0)];
    assert_eq!(slides[4..], second, "A2 and A5 an octave from their own, E2 from b's A5");

    for bad in [
        "track a glide_from=b\nA1\n",
        "track a kit=909 glide_from=any\nBD\n",
        "track a guitar=steel glide_from=any\nC:6=d...........\n",
    ] {
        let said = parse_song_text(bad).err().unwrap_or_default();
        assert!(said.contains("glide_from="), "{bad:?}: {said:?}");
    }
}

/// Channel isolation: a dark channel patch and the bright panel must
/// coexist — the channel's voice keeps its own filter while panel
/// voices follow the global params.
#[test]
fn channel_patches_isolate_voices() {
    let sr = 44100.0;
    let brightness_of = |use_channel: bool| -> f32 {
        let mut vm = VoiceManager::new(sr, 8);
        vm.warm_up();
        vm.set(Param::WaveformSel, Waveform::Sawtooth as u8 as f32);
        vm.set(Param::Cutoff, 12000.0);
        vm.set(Param::ReverbWet, 0.0);
        vm.set(Param::Attack, 0.005);
        vm.set(Param::Sustain, 1.0);
        let mut dark = vm.params;
        dark.cutoff = 300.0;
        vm.set_channel_params(1, dark);
        if use_channel {
            vm.note_on_channel(69, 0.9, 1);
        } else {
            vm.note_on_channel(69, 0.9, 0);
        }
        let n = sr as usize / 2;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(vm.render_next().0);
        }
        let goertzel = |freq: f32| -> f32 {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, &s) in out[n / 2..].iter().enumerate() {
                let a = std::f32::consts::TAU * freq * i as f32 / sr;
                re += s * a.cos();
                im += s * a.sin();
            }
            (re * re + im * im).sqrt()
        };
        // 7th harmonic of A440: passes a 12 kHz filter, dies at 300 Hz
        goertzel(7.0 * 440.0) / goertzel(440.0).max(1e-9)
    };
    let panel = brightness_of(false);
    let channel = brightness_of(true);
    assert!(
        channel < 0.25 * panel,
        "channel-1 voice should be far darker than the panel voice: channel {channel:.4}, panel {panel:.4}"
    );
}

/// The ring modulator multiplies the two oscillators: sine carriers at
/// f1 and f2 must yield sum and difference tones with the carriers
/// suppressed (ARP: nulls trimmed below 10 mV of a 5 V program level).
#[test]
fn ring_produces_sidebands_and_suppresses_carriers() {
    let sr = 44100.0;
    let mut vm = VoiceManager::new(sr, 8);
    vm.warm_up();
    vm.set(Param::WaveformSel, Waveform::Sine as u8 as f32);
    vm.set(Param::Detune, 0.0);
    vm.set(Param::RingAmount, 1.0);
    vm.set(Param::Osc2Pitch, 7.02); // ~perfect fifth: f2 = 1.5 f1
    vm.set(Param::Attack, 0.005);
    vm.set(Param::Sustain, 1.0);
    vm.set(Param::ReverbWet, 0.0);
    vm.note_on(69, 0.9); // f1 = 440, f2 ~= 660
    let n = sr as usize;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(vm.render_next().0);
    }
    let goertzel = |freq: f32| -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, &s) in out[n / 2..].iter().enumerate() {
            let a = std::f32::consts::TAU * freq * i as f32 / sr;
            re += s * a.cos();
            im += s * a.sin();
        }
        (re * re + im * im).sqrt()
    };
    let sum_tone = goertzel(440.0 + 660.5);
    let diff_tone = goertzel(660.5 - 440.0);
    let carrier1 = goertzel(440.0);
    let sidebands = sum_tone.max(diff_tone);
    assert!(
        sidebands > 3.0 * carrier1,
        "ring should make sidebands dominate the carrier: sum={sum_tone:.1}, \
             diff={diff_tone:.1}, carrier={carrier1:.1}"
    );
}

#[test]
fn cutoff_modulation_brightens() {
    // With a big positive filter-env amount the note's spectrum should
    // open up: compare short-window energy of high-passed signal right at
    // the attack (envelope peak) vs later (envelope decayed).
    let sr = 44100.0;
    let mut vm = VoiceManager::new(sr, 8);
    vm.set(Param::Attack, 0.003);
    vm.set(Param::Sustain, 1.0);
    vm.set(Param::Cutoff, 200.0);
    vm.set(Param::FilterEnvAmount, 4.0);
    vm.set(Param::FilterDecay, 0.1);
    vm.set(Param::FilterSustain, 0.0);
    vm.note_on(45, 1.0);

    // crude one-pole highpass probe; compare HF share of total energy so
    // overall amplitude differences cancel out
    let mut hp_state = 0.0f32;
    let mut probe = |x: f32| {
        hp_state += 0.3 * (x - hp_state);
        (x - hp_state).abs()
    };

    let (mut early_hf, mut early_total) = (0.0f32, 1e-9f32);
    let (mut late_hf, mut late_total) = (0.0f32, 1e-9f32);
    for i in 0..(sr as usize) {
        let (l, _) = vm.render_next();
        let hf = probe(l);
        if i > 200 && i < 2200 {
            early_hf += hf;
            early_total += l.abs();
        } else if i > 30000 && i < 32000 {
            late_hf += hf;
            late_total += l.abs();
        }
    }
    let early_ratio = early_hf / early_total;
    let late_ratio = late_hf / late_total;
    assert!(
        early_ratio > late_ratio * 1.3,
        "attack should be brighter than decayed sustain: early={early_ratio}, late={late_ratio}"
    );
}

#[test]
fn sustain_pedal_holds_released_notes() {
    let sr = 44100;
    let mut vm = VoiceManager::new(sr as f32, 8);
    vm.set_sustain_pedal(true);
    vm.note_on(60, 0.9);
    vm.note_off(60); // released under the pedal — must keep ringing
    for _ in 0..(sr / 2) {
        vm.render_next();
    }
    assert!(
        vm.voices.iter().any(|v| v.is_held()),
        "pedal down: released note should still be held"
    );

    vm.set_sustain_pedal(false);
    assert!(
        vm.voices.iter().all(|v| !v.is_held()),
        "pedal lift should release the sustained note"
    );

    // A key still physically down must survive the pedal lift
    vm.set_sustain_pedal(true);
    vm.note_on(64, 0.9);
    vm.set_sustain_pedal(false);
    assert!(
        vm.voices.iter().any(|v| v.is_held() && v.note == Some(64)),
        "pedal lift must not cut a key that is still down"
    );
}

/// The channels of the cards that are held, card by card.
fn held_channels(vm: &VoiceManager) -> Vec<u16> {
    vm.voices.iter().filter(|v| v.is_held()).map(|v| v.channel()).collect()
}

/// The keyboard, a song's track and a voice played by id on one pitch: a key
/// going up ends the key's own note, pedal or not, and whether the track is
/// mono or not. All-notes-off is all of the player's keys, and no more.
#[test]
fn a_key_up_leaves_the_songs_note_alone() {
    for mono in [false, true] {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.open_osc_channels();
        vm.set_channel_params(1, ParamValues { mono, ..Default::default() });
        vm.note_on_channel(57, 0.8, 1);
        vm.note_on_channel(57, 0.8, OSC_CHANNEL_BASE);
        for pedal in [false, true] {
            vm.set_sustain_pedal(pedal);
            vm.note_on(57, 0.8);
            assert_eq!(held_channels(&vm), [1, OSC_CHANNEL_BASE, 0]);
            vm.note_off(57);
            vm.set_sustain_pedal(false);
            assert_eq!(held_channels(&vm), [1, OSC_CHANNEL_BASE], "mono {mono}, pedal {pedal}");
        }
        vm.note_on(57, 0.8);
        vm.all_notes_off();
        assert_eq!(held_channels(&vm), [1, OSC_CHANNEL_BASE], "mono {mono}");
    }
}

/// A channel with wheels of its own sounds as it would under the song's, to
/// the bit, and the song's leave it alone. Channels without don't notice.
#[test]
fn a_channel_can_have_its_own_wheels() {
    let hear = |channel: u16, turn: &dyn Fn(&mut VoiceManager)| -> Vec<(f32, f32)> {
        let mut vm = VoiceManager::new(48000.0, 4);
        for ch in [1, 2] {
            vm.set_channel_params(ch, ParamValues::default());
        }
        vm.note_on_channel(57, 0.8, channel);
        turn(&mut vm);
        (0..9600).map(|_| vm.render_next()).collect()
    };
    let still = hear(1, &|_| ());
    let songs = hear(1, &|vm| {
        vm.set_song_bend(-2.0);
        vm.set_song_mod_wheel(0.7);
    });
    let own = |vm: &mut VoiceManager| {
        vm.set_channel_bend(1, -2.0);
        vm.set_channel_mod_wheel(1, 0.7);
    };
    assert!(songs != still, "the wheels do nothing");
    assert!(hear(1, &own) == songs, "its own wheels sound otherwise");
    let both = |vm: &mut VoiceManager| {
        own(vm);
        vm.set_song_bend(5.0);
        vm.set_song_mod_wheel(1.0);
    };
    assert!(hear(1, &both) == songs, "the song's wheels turn it too");
    assert!(hear(2, &own) == hear(2, &|_| ()), "another channel hears them");
    // the next song starts with none
    let again = |vm: &mut VoiceManager| {
        own(vm);
        vm.set_channel_params(1, ParamValues::default());
    };
    assert!(hear(1, &again) == still, "they are still there");
}

/// A note struck with its channel's wheel already up starts where the wheel
/// is. (With the channel's `pitch_shift` in the wheel's place it would start as
/// written and slide there: a chirp on every note.)
#[test]
fn a_note_struck_under_a_turned_wheel_starts_bent() {
    // the cycles in a sine's first 25 ms
    let cycles = |key: u8, semitones: f32| {
        let mut vm = VoiceManager::new(48000.0, 4);
        vm.set(Param::ReverbWet, 0.0);
        let mut sine = ParamValues::neutral();
        (sine.waveform, sine.cutoff, sine.attack, sine.sustain) = (Waveform::Sine, 20_000.0, 0.002, 1.0);
        vm.set_channel_params(1, sine);
        vm.set_channel_bend(1, semitones);
        for _ in 0..12_000 {
            vm.render_next();
        }
        vm.note_on_channel(key, 0.8, 1);
        let heard: Vec<f32> = (0..1200).map(|_| vm.render_next().0).collect();
        let edge = heard.iter().fold(0.0f32, |a, x| a.max(x.abs())) * 0.2;
        let (mut low, mut count) = (true, 0i32);
        for x in heard {
            if low && x > edge {
                count += 1;
            }
            low = if low { x <= edge } else { x < -edge };
        }
        count
    };
    let (written, bent, there) = (cycles(69, 0.0), cycles(69, 12.0), cycles(81, 0.0));
    assert!((10..=12).contains(&written) && (20..=23).contains(&there), "{written} and {there} cycles");
    assert!((bent - there).abs() <= 1, "{bent} cycles, and {there} where the wheel is");
}

/// The player's foot and the song's `automate pedal` are two pedals: each
/// holds its own notes, and neither lifts the other's.
#[test]
fn the_song_and_the_player_have_a_pedal_each() {
    let mut vm = VoiceManager::new(48000.0, 8);
    let song_pedal = |vm: &mut VoiceManager, value: f32| {
        let kind = crate::song::EventKind::Param { param: Param::SustainPedal, value, channel: 0 };
        crate::song::dispatch(vm, &kind);
    };
    let both = |vm: &mut VoiceManager| {
        vm.note_on_channel(57, 0.8, 1);
        vm.note_on(57, 0.8);
        vm.note_off_channel(57, 1);
        vm.note_off(57);
    };
    vm.set_sustain_pedal(true);
    both(&mut vm);
    assert_eq!(held_channels(&vm), [0], "the player's foot is down");
    song_pedal(&mut vm, 0.0);
    assert_eq!(held_channels(&vm), [0], "the song lifts its own");
    vm.set_sustain_pedal(false);
    assert!(held_channels(&vm).is_empty());

    song_pedal(&mut vm, 1.0);
    both(&mut vm);
    assert_eq!(held_channels(&vm), [1], "the song's is down");
    vm.set_sustain_pedal(true);
    vm.set_sustain_pedal(false);
    assert_eq!(held_channels(&vm), [1], "the player lifts their own");
    // MIDI's all-notes-off lifts the player's, and a panic ends every note
    vm.set_sustain_pedal(true);
    vm.note_on(64, 0.8);
    vm.note_off(64);
    assert_eq!(held_channels(&vm).len(), 2);
    vm.all_notes_off();
    assert_eq!(held_channels(&vm), [1]);
    vm.panic();
    assert!(held_channels(&vm).is_empty());
}

/// Two tracks on the same key: the pedal holds the card whose key is up
/// and no other. (It used to remember keys, not cards, so a second track's
/// key press left the first one's note hanging for good.)
#[test]
fn the_pedal_holds_a_card_not_a_key() {
    let held = held_channels;
    let mut vm = VoiceManager::new(44100.0, 8);
    vm.set_song_pedal(true);
    vm.note_on_channel(60, 0.9, 1);
    vm.note_off_channel(60, 1);
    vm.note_on_channel(60, 0.9, 2);
    assert_eq!(held(&vm), [1, 2]);
    vm.set_song_pedal(false);
    assert_eq!(held(&vm), [2], "1's key is up, 2's is down");
    vm.note_off_channel(60, 2);
    assert!(held(&vm).is_empty());

    // The other way round: 2's key going up does not end 1's
    vm.set_song_pedal(true);
    vm.note_on_channel(60, 0.9, 1);
    vm.note_on_channel(60, 0.9, 2);
    vm.note_off_channel(60, 2);
    vm.set_song_pedal(false);
    assert_eq!(held(&vm), [1], "1's key is still down");
}

/// Let go, the wheel comes to rest at exactly 1, not a hair beside it.
#[test]
fn the_pitch_wheel_comes_home() {
    let mut vm = VoiceManager::new(48_000.0, 4);
    for semitones in [2.0, 0.0, -2.0, 0.0] {
        vm.set_pitch_bend(semitones);
        (0..9_600).for_each(|_| {
            vm.render_next();
        });
        assert_eq!(vm.bend_ratio, vm.bend_target);
    }
    assert_eq!(vm.bend_ratio, 1.0);
}

#[test]
fn pitch_bend_shifts_frequency() {
    let sr = 44100.0;
    // Fundamental period by autocorrelation, FX bypassed. Zero
    // crossings cannot probe this voice: three free-running saws with
    // random start phases sum to a wave that crosses zero several
    // times a cycle, and how often depends on where the phases fell.
    // The shortest lag that correlates nearly as well as the best one
    // is the fundamental rather than one of its multiples.
    let period_with_bend = |semitones: f32| {
        let mut vm = VoiceManager::new(sr, 8);
        vm.set(Param::ReverbWet, 0.0);
        vm.set(Param::Detune, 0.0);
        vm.set_pitch_bend(semitones);
        vm.note_on(69, 1.0);
        // Skip the bend slew and attack before measuring
        let x: Vec<f32> = (0..sr as usize).map(|_| vm.render_next().0).collect();
        let x = &x[20000..28000];
        let n = x.len() / 2;
        let r: Vec<f32> = (0..400)
            .map(|lag| (0..n).map(|i| x[i] * x[i + lag]).sum())
            .collect();
        let best = r[40..].iter().cloned().fold(f32::MIN, f32::max);
        (40..400).find(|&lag| r[lag] >= 0.9 * best).unwrap() as f32
    };
    let base = period_with_bend(0.0);
    let bent = period_with_bend(2.0);
    let ratio = base / bent;
    // +2 semitones = x1.1225
    assert!(
        (1.10..1.145).contains(&ratio),
        "bend +2 st should raise pitch ~12%: base period {base}, bent {bent}, ratio {ratio}"
    );
}

// --- Velocity response and mono voice mode ---------------------------

/// The new controls at their defaults are the engine as it was: a
/// render with `vel_amp 0.7`, `vel_filter 0.8` and `mono 0` written
/// out must match one where they are absent, sample for sample, on
/// the panel and on a song channel alike.
#[test]
fn default_velocity_and_mono_render_bit_identically() {
    let render = |extra: &str| {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.warm_up();
        crate::patch::load(&mut vm, crate::patch::FACTORY[1].1).unwrap();
        crate::patch::apply(&mut vm, extra).unwrap();
        let track = format!("cutoff 2500\nfilter_env 2\nglide 0.05\n{extra}");
        vm.set_channel_params(1, crate::song::params_from_patch(&track).unwrap());
        let mut out = Vec::new();
        // Overlaps, a detached re-press, and a range of velocities
        let score: [(u8, f32, u16, bool); 10] = [
            (48, 0.3, 0, true),
            (60, 0.9, 1, true),
            (55, 0.6, 0, true),
            (64, 1.0, 1, true),
            (48, 0.0, 0, false),
            (60, 0.0, 1, false),
            (60, 0.45, 1, true),
            (55, 0.0, 0, false),
            (64, 0.0, 1, false),
            (60, 0.0, 1, false),
        ];
        for (note, vel, ch, on) in score {
            if on {
                vm.note_on_channel(note, vel, ch);
            } else {
                vm.note_off_channel(note, ch);
            }
            for _ in 0..3000 {
                let (l, r) = vm.render_next();
                out.push((l.to_bits(), r.to_bits()));
            }
        }
        out
    };
    let absent = render("");
    assert!(
        absent.iter().any(|&(l, _)| f32::from_bits(l).abs() > 1e-3),
        "the reference render is silent"
    );
    assert!(
        absent == render("vel_amp 0.7\nvel_filter 0.8\nmono 0\n"),
        "the defaults written out changed the render"
    );
}

/// A panel voice with a contour slow enough to watch every stage,
/// switched to mono.
fn mono_panel() -> VoiceManager {
    let mut vm = VoiceManager::new(48000.0, 8);
    vm.warm_up();
    crate::patch::load(&mut vm, crate::patch::FACTORY[0].1).unwrap();
    vm.set(Param::Attack, 0.02);
    vm.set(Param::Decay, 0.1);
    vm.set(Param::Sustain, 0.6);
    vm.set(Param::Release, 0.6);
    vm.set(Param::MonoSel, 1.0);
    vm
}

fn run(vm: &mut VoiceManager, seconds: f32) {
    for _ in 0..(seconds * vm.sample_rate()) as usize {
        vm.render_next();
    }
}

/// The cards sounding (gated or ringing out), by index.
fn sounding(vm: &VoiceManager) -> Vec<usize> {
    (0..vm.voices.len())
        .filter(|&i| vm.voices[i].is_active())
        .collect()
}

/// The one card a mono channel may have sounding.
fn mono_card(vm: &VoiceManager) -> usize {
    let cards = sounding(vm);
    assert_eq!(
        cards.len(),
        1,
        "a mono channel must own one card: {cards:?}"
    );
    cards[0]
}

/// Mono legato: a note struck while another key is down moves the
/// pitch and nothing else. Neither envelope re-strikes, so the level
/// holds through the slur.
#[test]
fn mono_legato_moves_the_pitch_without_retriggering() {
    use crate::envelope::EnvelopeStage;
    let mut vm = mono_panel();
    vm.note_on(60, 0.8);
    run(&mut vm, 0.5);
    let i = mono_card(&vm);
    let before = vm.voices[i].envelope.level_for_test();
    assert!(vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Sustain);

    vm.note_on(64, 0.8); // 60 still down
    assert_eq!(mono_card(&vm), i, "legato must stay on the same card");
    assert_eq!(vm.voices[i].note, Some(64));
    assert!(
        vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Sustain,
        "legato re-struck the amp envelope"
    );
    assert!(
        !matches!(
            vm.voices[i].filter_env.stage_for_test(),
            EnvelopeStage::Attack | EnvelopeStage::Steal
        ),
        "legato re-struck the filter envelope"
    );
    for _ in 0..2400 {
        vm.render_next();
        let level = vm.voices[i].envelope.level_for_test();
        assert!(
            (level - before).abs() < 1e-3,
            "the level moved through a slur: {before} -> {level}"
        );
    }
}

/// Mono, detached: the next note re-strikes the SAME card, and its
/// attack charges on from the release's level. No steal discharge, so
/// no dip — and never a second card.
#[test]
fn mono_restrike_charges_on_from_the_release() {
    use crate::envelope::EnvelopeStage;
    let mut vm = mono_panel();
    vm.note_on(60, 0.8);
    run(&mut vm, 0.4);
    vm.note_off(60);
    run(&mut vm, 0.1);
    let i = mono_card(&vm);
    assert!(vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Release);
    let before = vm.voices[i].envelope.level_for_test();
    assert!(before > 0.1, "expected a ringing release, got {before}");

    vm.note_on(62, 0.8);
    assert_eq!(
        mono_card(&vm),
        i,
        "a detached note must re-strike the same card"
    );
    assert_eq!(vm.voices[i].note, Some(62));
    assert!(
        vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Attack,
        "a detached note must re-strike the envelope"
    );
    // Through the whole attack (it then turns into the decay)
    let mut prev = before;
    while vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Attack {
        vm.render_next();
        assert_eq!(mono_card(&vm), i);
        let level = vm.voices[i].envelope.level_for_test();
        assert!(level >= prev, "the re-strike dipped: {prev} -> {level}");
        prev = level;
    }
    assert!(prev >= 1.0, "the attack never completed: {prev}");
}

/// Last-note priority: lifting the sounding key falls back, legato, to
/// the newest key still down; lifting a key that is not sounding only
/// takes it off the stack; the last key up releases the voice.
#[test]
fn mono_note_stack_returns_to_the_held_key() {
    use crate::envelope::EnvelopeStage;
    let mut vm = mono_panel();
    for n in [60, 64, 67] {
        vm.note_on(n, 0.8);
        run(&mut vm, 0.05);
    }
    run(&mut vm, 0.3);
    let i = mono_card(&vm);
    assert_eq!(vm.voices[i].note, Some(67));

    vm.note_off(67);
    assert_eq!(mono_card(&vm), i);
    assert_eq!(
        vm.voices[i].note,
        Some(64),
        "must fall back to the newest held key"
    );
    assert!(vm.voices[i].is_held());
    assert!(
        vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Sustain,
        "the fall-back must be legato"
    );

    vm.note_off(60); // held, not sounding
    assert_eq!(vm.voices[i].note, Some(64));
    assert!(vm.voices[i].is_held(), "lifting a silent key cut the voice");

    vm.note_off(64);
    assert_eq!(mono_card(&vm), i);
    assert!(
        !vm.voices[i].is_held(),
        "the last key up must release the voice"
    );
    assert!(vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Release);
}

/// The sustain pedal holds the mono gate open exactly where it would
/// hold a poly key: the keys still decide the pitch, and the pedal's
/// lift lets the voice go.
#[test]
fn mono_keeps_the_sustain_pedal() {
    let mut vm = mono_panel();
    vm.set_sustain_pedal(true);
    vm.note_on(60, 0.8);
    run(&mut vm, 0.2);
    vm.note_off(60);
    run(&mut vm, 0.1);
    let i = mono_card(&vm);
    assert!(vm.voices[i].is_held(), "the pedal must hold the lifted key");

    // No key down: a new gate, re-struck on the same card
    let before = vm.voices[i].envelope.level_for_test();
    vm.note_on(64, 0.8);
    vm.render_next();
    assert_eq!(mono_card(&vm), i);
    assert!(vm.voices[i].envelope.level_for_test() >= before);

    vm.note_on(67, 0.8); // 64 down: legato
    vm.note_off(67);
    assert_eq!(
        vm.voices[i].note,
        Some(64),
        "the stack still steers the pitch"
    );
    vm.note_off(64);
    assert!(
        vm.voices[i].is_held(),
        "the pedal must hold the last key too"
    );

    vm.set_sustain_pedal(false);
    assert!(sounding(&vm).iter().all(|&c| !vm.voices[c].is_held()));
}

/// Mono off is the polysynth, untouched: overlapping notes take their
/// own cards, lifting one leaves the other alone, and a detached note
/// goes to a fresh card.
#[test]
fn poly_allocation_is_unchanged() {
    let mut vm = mono_panel();
    vm.set(Param::MonoSel, 0.0);
    vm.note_on(60, 0.8);
    run(&mut vm, 0.1);
    vm.note_on(64, 0.8);
    run(&mut vm, 0.1);
    assert_eq!(sounding(&vm).len(), 2);
    vm.note_off(64);
    let held: Vec<_> = vm.voices.iter().filter(|v| v.is_held()).collect();
    assert_eq!(held.len(), 1);
    assert_eq!(
        held[0].note,
        Some(60),
        "poly has no note stack to fall back on"
    );
    vm.note_off(60);
    run(&mut vm, 0.05);
    vm.note_on(62, 0.8);
    assert_eq!(
        sounding(&vm).len(),
        3,
        "a detached poly note takes a fresh card"
    );
}

/// Mono switched on or off in the middle of held notes (per-track
/// automation) must leave nothing stuck: every key-up still finds
/// the card it owes a release.
#[test]
fn switching_mono_mid_phrase_leaves_no_stuck_notes() {
    let held = |vm: &VoiceManager| vm.voices.iter().filter(|v| v.is_held()).count();
    let mut vm = VoiceManager::new(48000.0, 8);
    vm.set_channel_params(1, crate::song::params_from_patch("sustain 0.8\n").unwrap());

    // Poly chord, then mono arrives under it
    vm.note_on_channel(60, 0.8, 1);
    vm.note_on_channel(64, 0.8, 1);
    run(&mut vm, 0.1);
    assert_eq!(held(&vm), 2);
    vm.set_channel_param(1, Param::MonoSel, 1.0);
    vm.note_on_channel(67, 0.8, 1);
    assert_eq!(held(&vm), 1, "mono owns one card");
    vm.note_off_channel(67, 1);
    assert_eq!(held(&vm), 1, "67 up falls back to 64, still down");
    for n in [60, 64] {
        vm.note_off_channel(n, 1);
    }
    assert_eq!(held(&vm), 0, "a key-up was lost switching mono on");

    // Mono phrase, then poly returns before the keys lift
    vm.note_on_channel(60, 0.8, 1);
    vm.note_on_channel(64, 0.8, 1);
    assert_eq!(held(&vm), 1);
    vm.set_channel_param(1, Param::MonoSel, 0.0);
    for n in [60, 64] {
        vm.note_off_channel(n, 1);
    }
    assert_eq!(held(&vm), 0, "a key-up was lost switching mono off");
}

/// The voice cap is never silent: a note that finds every card
/// sounding records whose sound it cut, a held note or a release
/// tail, once per track with the first time and a count. Notes with a
/// card free record nothing.
#[test]
fn a_stolen_note_is_recorded_once_per_track() {
    let sr = 48000.0;
    let mut vm = VoiceManager::new(sr, 8);
    vm.set_channel_params(1, ParamValues::default());
    vm.set_channel_params(2, ParamValues::default());
    for n in 0..8u8 {
        vm.note_on_channel(40 + n, 0.8, 1);
    }
    assert!(vm.voice_steals().is_empty(), "eight notes fit eight cards");
    for _ in 0..4800 {
        vm.render_next();
    }
    // the ninth note, 0.1 s in, takes the oldest held card from track 1
    vm.note_on_channel(70, 0.8, 2);
    vm.note_on_channel(71, 0.8, 2);
    let s = vm.voice_steals();
    assert_eq!(s.len(), 1, "one record per track that lost sound");
    assert_eq!(s[0].victim, 1);
    assert!(!s[0].head);
    assert_eq!(s[0].held, 2);
    assert_eq!(s[0].tails, 0);
    let (t, by) = s[0].first_held.unwrap();
    assert!((t - 0.1).abs() < 1e-9 && by == 2, "first at {t} s by {by}");
    // release everything; a new note on a full bank of release tails
    // cuts a tail, which is recorded apart from the held notes
    for n in 0..8u8 {
        vm.note_off_channel(40 + n, 1);
    }
    vm.note_off_channel(70, 2);
    vm.note_off_channel(71, 2);
    vm.render_next();
    vm.note_on_channel(80, 0.8, 2);
    let s = vm.voice_steals();
    let tails: u32 = s.iter().map(|s| s.tails).sum();
    assert_eq!(tails, 1, "{s:?}");
}

/// The tape deck's shared heads run out too, and say so.
#[test]
fn the_tape_deck_running_out_of_heads_is_recorded() {
    let mut vm = VoiceManager::new(48000.0, 8);
    let n = 48000;
    let data = std::sync::Arc::new(crate::sampler::SampleData {
        left: (0..n).map(|i| (i as f32 * 0.01).sin()).collect(),
        right: (0..n).map(|i| (i as f32 * 0.01).sin()).collect(),
        rate: 48000,
    });
    vm.set_sampler_slot(
        0,
        crate::sampler::SamplerSlot {
            data,
            cfg: Default::default(),
        },
    );
    let ch = crate::sampler::SAMPLER_CHANNEL_BASE;
    for k in 0..crate::sampler::NUM_HEADS as u8 {
        vm.note_on_channel(40 + k, 0.8, ch);
    }
    assert!(vm.voice_steals().is_empty());
    vm.note_on_channel(90, 0.8, ch);
    let s = vm.voice_steals();
    assert_eq!(s.len(), 1);
    assert!(s[0].head && s[0].victim == ch && s[0].held == 1, "{s:?}");
}

/// An echo in beats is the echo in seconds that the tempo makes of it, and
/// moves with the tempo. Back at 0 beats, the seconds count again.
#[test]
fn an_echo_in_beats_keeps_time() {
    let mut beats = VoiceManager::new(48000.0, 1);
    let mut seconds = VoiceManager::new(48000.0, 1);
    for vm in [&mut beats, &mut seconds] {
        vm.set(Param::EchoWet, 0.5);
        vm.set(Param::EchoTime, 0.3);
        vm.note_on(69, 0.8);
    }
    let same_for_a_second = |beats: &mut VoiceManager, seconds: &mut VoiceManager, what: &str| {
        for i in 0..48000 {
            assert_eq!(beats.render_next(), seconds.render_next(), "{what}, sample {i}");
        }
    };
    beats.set(Param::EchoBeats, 0.625);
    beats.set_tempo(50.0);
    seconds.set(Param::EchoTime, 0.75);
    same_for_a_second(&mut beats, &mut seconds, "at 50");
    beats.set_tempo(100.0);
    seconds.set(Param::EchoTime, 0.375);
    same_for_a_second(&mut beats, &mut seconds, "at 100");
    beats.set(Param::EchoBeats, 0.0);
    seconds.set(Param::EchoTime, 0.3);
    same_for_a_second(&mut beats, &mut seconds, "back in seconds");
}

/// A macro has the echo's time away from where the knob stands. A new tempo
/// leaves it there, and so does an echo in beats that is switched off again.
#[test]
fn a_new_tempo_leaves_a_macros_echo_alone() {
    let [mut moved, mut still] = [(); 2].map(|_| {
        let mut vm = VoiceManager::new(48000.0, 1);
        vm.set(Param::EchoWet, 0.5);
        vm.set(Param::EchoTime, 0.15);
        vm.set_macros(0, Wiring::of_patch("macro far echo_time=0.15..0.6").unwrap());
        vm.set_channel_param(0, Param::Macro1, 1.0);
        vm.note_on(69, 0.8);
        // (the macro glides there)
        for _ in 0..48000 {
            vm.render_next();
        }
        assert!((vm.echo_time - 0.6).abs() < 0.001, "the macro has it: {}", vm.echo_time);
        assert_eq!(vm.params.echo_time, 0.15, "the knob stands where it stood");
        vm
    });
    let mut same_for_a_second = |moved: &mut VoiceManager, what: &str| {
        for i in 0..48000 {
            assert_eq!(moved.render_next(), still.render_next(), "{what}, sample {i}");
        }
    };
    moved.set_tempo(50.0);
    same_for_a_second(&mut moved, "a new tempo");
    moved.set(Param::EchoBeats, 0.625);
    moved.set(Param::EchoBeats, 0.0);
    same_for_a_second(&mut moved, "in beats and back");
}

/// `lfo_per_beat 3` turns three times a beat at any tempo, begins at its low
/// end with a note struck from silence, and runs on through a slurred one.
#[test]
fn an_lfo_in_beats_follows_the_tempo_and_starts_with_the_note() {
    let sr = 48_000.0;
    for bpm in [90.0, 140.0] {
        let mut vm = VoiceManager::new(sr, 4);
        let p = ParamValues { lfo_per_beat: 3.0, lfo_filter: 1.0, mono: true, ..Default::default() };
        vm.set_tempo(bpm);
        vm.set_channel_params(3, p);
        let beat = (sr as f64 * 60.0 / bpm) as usize;
        for _ in 0..beat / 7 {
            vm.render_next();
        }
        // the LFO's reach into the filter, 0 at its low end and 1 at its top
        let scale = |vm: &VoiceManager| 0.5 + 0.5 * vm.channel_lfos.get(&3).unwrap().modulation.1;
        vm.note_on_channel(41, 0.8, 3);
        vm.render_next();
        assert!(scale(&vm) < 0.01, "a note from silence starts closed: {}", scale(&vm));
        // the tops of the next two beats, a slurred note between them
        let (mut tops, mut before, mut rising) = (0, scale(&vm), true);
        for i in 0..2 * beat {
            if i == beat / 2 {
                vm.note_on_channel(44, 0.8, 3);
            }
            vm.render_next();
            let now = scale(&vm);
            assert!((now - before).abs() < 0.01, "the slur made the LFO jump");
            if rising && now < before {
                tops += 1;
            }
            rising = now >= before;
            before = now;
        }
        assert_eq!(tops, 6, "at {bpm} BPM");
    }
}

/// With the rate in Hz a note leaves the LFO where it is, as ever.
#[test]
fn an_lfo_in_hertz_runs_free() {
    let mut vm = VoiceManager::new(48_000.0, 4);
    vm.set_channel_params(3, ParamValues { lfo_rate: 2.0, lfo_filter: 1.0, ..Default::default() });
    for _ in 0..9_600 {
        vm.render_next();
    }
    let before = vm.channel_lfos.get(&3).unwrap().modulation.1;
    vm.note_on_channel(41, 0.8, 3);
    vm.render_next();
    let after = vm.channel_lfos.get(&3).unwrap().modulation.1;
    assert!((after - before).abs() < 0.001, "{before} to {after}");
}

/// A loud note out of silence takes a strip that follows its level all the
/// way down within 10 ms, and never in a step that clicks.
#[test]
fn a_level_key_sets_in_without_a_step() {
    let mut key = crate::inserts::LevelKey::new(48000.0);
    let mut env = DuckEnv::new();
    let times = DuckTimes { attack_step: 0.0, hold: 0, decay: duck_decay_for(0.15, 48000.0) };
    let (mut most, mut down) = (0.0f32, None);
    for i in 0..4800 {
        key.step(0.5, 0.5, -33.0);
        let was = env.level;
        env.follow(key.depth, key.quickest, times);
        most = most.max(env.level - was);
        if env.level >= 1.0 && down.is_none() {
            down = Some(i);
        }
    }
    assert!(most < 0.005, "a step of {most}");
    assert!(down.is_some_and(|i| i < 480), "all the way down at sample {down:?}");
}
