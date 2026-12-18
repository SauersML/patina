use super::*;
use crate::chorus::ChorusMode;
use crate::oscillator::Waveform;

/// Every key's ons and offs must alternate, each off after its on: an
/// off that arrives while a LATER strike holds the key releases that
/// later note instead of its own.
fn assert_keys_alternate(song: &Song) {
    let mut held = std::collections::HashMap::new();
    for e in &song.events {
        match e.kind {
            EventKind::NoteOn { note, channel, .. } => {
                let was = held.insert((channel, note), true);
                assert_ne!(was, Some(true), "note {note} struck again while held");
            }
            EventKind::NoteOff { note, channel } => {
                let was = held.insert((channel, note), false);
                assert_eq!(was, Some(true), "note {note} released twice");
            }
            _ => {}
        }
    }
}

#[test]
fn restriking_a_key_ends_the_earlier_note_first() {
    // Swung late, the offbeat 16th's off lands after the next grid C4
    let swung = parse_song("track a swing=0.66\n(C4:0.25)x8\n").unwrap();
    assert_keys_alternate(&swung);
    // Swung early, the offbeat strikes before the onbeat has let go
    let early = parse_song("track a swing=0.4\n(C4:0.25)x8\n").unwrap();
    assert_keys_alternate(&early);
    // A dragged hit and a long note under a repeat
    let dragged = parse_song("track a\nC4~+0.3 C4 C4\n").unwrap();
    assert_keys_alternate(&dragged);
    let under = parse_song("track a\nC4:4 >1 C4\n").unwrap();
    assert_keys_alternate(&under);
    // The moved off sits at the re-strike's time, just before its on
    let ev = &dragged.events;
    let second_on = ev
        .iter()
        .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
        .nth(1)
        .unwrap()
        .time;
    assert!(ev
        .iter()
        .any(|e| matches!(e.kind, EventKind::NoteOff { .. }) && e.time == second_on));
}

#[test]
fn non_finite_and_runaway_numbers_are_refused() {
    for text in [
        "track a\nC4:inf\n",
        "track a\nC4:nan\n",
        "track a\nC4@nan\n",
        "track a\nC4~nan\n",
        "track a\n>nan C4\n",
        "track a\n>-2 C4\n",
        "track a\n>1e9 C4\n",
        "track a\nC4:1e12\n",
        "track a swing=nan\nC4\n",
        "track a gain=nan\nC4\n",
        "bpm nan\ntrack a\nC4\n",
        "bpm 1e9\ntrack a\nC4\n",
        "gate nan\ntrack a\nC4\n",
        "tail inf\ntrack a\nC4\n",
        "section A 0..inf\ntrack a\nC4\n",
        "track a\nC4\nautomate cutoff\nnan\n",
        "track a\nC4\nautomate cutoff\n500 inf:1\n",
        "track a\nC4\nautomate cutoff\n500 R:nan\n",
        "track a\nC4\nautomate bpm\n120 nan:1\n",
    ] {
        assert!(parse_song(text).is_err(), "accepted {text:?}");
    }
    assert!(params_from_patch("cutoff nan\n").is_err());
    assert!(params_from_patch("cutoff inf\n").is_err());
    let mut vm = VoiceManager::new(44100.0, 4);
    assert!(crate::patch::apply(&mut vm, "resonance NaN\n").is_err());
}

#[test]
fn scoped_automation_must_land_on_its_track() {
    let head = "track lead\nC4\ntrack beat kit=909\nBD\ntrack sing vox\nC4\n";
    // Voice-level, strip and board controls belong to the track
    for lane in [
        "lead.cutoff",
        "lead.unison",
        "lead.reverb_send",
        "beat.bd_tune",
        "sing.vox_mode",
    ] {
        let text = format!("{head}automate {lane}\n0.5\n");
        assert!(parse_song(&text).is_ok(), "{lane} refused");
    }
    // Bus circuits under every track would silently go global
    for lane in [
        "lead.noise",
        "lead.reverb_wet",
        "lead.spring",
        "lead.tape_wow",
        "lead.volume",
        "lead.bend",
        "lead.mod_wheel",
        "lead.pedal",
        "lead.bd_tune",
        "beat.vox_level",
        "lead.smp_pitch",
    ] {
        let text = format!("{head}automate {lane}\n0.5\n");
        assert!(parse_song(&text).is_err(), "{lane} accepted");
        let during = format!("{head}section A 0..1\nautomate {lane}: 0.5 during A\n");
        assert!(parse_song(&during).is_err(), "{lane} during accepted");
    }
    // Unscoped, the bus controls are fine
    assert!(parse_song(&format!("{head}automate noise\n0.1\n")).is_ok());
}

/// A song that ends with its pedal down lets go of its last chord once its
/// tail is over, and not before.
#[test]
fn the_end_of_a_live_song_lifts_its_pedal() {
    let song = parse_song("bpm 120\ntail 0.5\nautomate pedal\n1\ntrack pad\n[A3 C4]:1\n").unwrap();
    let end = end_seconds(&song);
    let mut vm = VoiceManager::new(48_000.0, 4);
    let mut player = Player::new(&mut vm, song);
    player.cue().store(true, Ordering::Relaxed);
    let mut held = |seconds: f64| {
        for _ in 0..(seconds * 48_000.0) as usize {
            player.step(&mut vm);
            vm.render_next();
        }
        vm.voices.iter().filter(|v| v.is_held()).count()
    };
    assert_eq!(held(WAKE_S + end - 0.05), 2, "the pedal holds the chord to the end");
    assert_eq!(held(0.1), 0, "nobody lifts it");
}

/// Where the live player starts two notes half a second apart, in samples,
/// when its cue comes at sample `cue_at`.
fn live_starts(cue_at: Option<usize>) -> Vec<usize> {
    // the second note starts at 0.5 s, the first having let go
    let song = parse_song("bpm 120\ngate 0.5\ntrack a\nA4:1 C5:1\n").unwrap();
    let mut vm = VoiceManager::new(48_000.0, 4);
    let mut player = Player::new(&mut vm, song);
    let cue = player.cue();
    let mut starts = Vec::new();
    let mut held = false;
    for frame in 0..2 * 48_000 {
        if cue_at == Some(frame) {
            cue.store(true, Ordering::Relaxed);
        }
        player.step(&mut vm);
        let now = vm.voices.iter().any(|v| v.is_held());
        if now && !held {
            starts.push(frame);
        }
        held = now;
        vm.render_next();
    }
    starts
}

/// The live player puts a note on the exact sample a bounce does: counted
/// from its cue, or from the end of the wait when none comes in time. A cue
/// before the headphones are awake waits for them.
#[test]
fn the_live_player_is_sample_accurate() {
    assert_eq!(live_starts(Some(30_001)), [30_001, 54_001]);
    let awake = (WAKE_S * 48_000.0) as usize;
    assert_eq!(live_starts(Some(10_001)), [awake, awake + 24_000]);
    let lead_in = (LEAD_IN_S * 48_000.0) as usize;
    assert_eq!(live_starts(None), [lead_in, lead_in + 24_000]);
    assert_eq!(live_starts(Some(lead_in + 5_000)), [lead_in, lead_in + 24_000]);
}

#[test]
fn note_names() {
    assert_eq!(parse_note("C4").unwrap(), 60);
    assert_eq!(parse_note("A4").unwrap(), 69);
    assert_eq!(parse_note("F#3").unwrap(), 54);
    assert_eq!(parse_note("Eb5").unwrap(), 75);
    assert_eq!(parse_note("60").unwrap(), 60);
    assert!(parse_note("H4").is_err());
    assert!(parse_note("C99").is_err());
}

/// Note bends ride their note tokens and glide over the held length:
/// a note to a note, a chord note by note, a whole chord by an
/// interval, a fractional interval; each sorts right after its note-on.
#[test]
fn note_bends_ride_their_notes() {
    let song = parse_song(
        "bpm 120\ngate 1\ntrack a\nC4:2>G3 [C4>D4 G4]:1 [C4 E4]:1>-12 A3>+0.5:1 C4>C4\n",
    )
    .unwrap();
    let bends: Vec<(f64, u8, f32, f64)> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Bend {
                note,
                semitones,
                seconds,
                ..
            } => Some((e.time, note, semitones, seconds)),
            _ => None,
        })
        .collect();
    let want = [
        (0.0, 60, -5.0, 1.0),
        (1.0, 60, 2.0, 0.5),
        (1.5, 60, -12.0, 0.5),
        (1.5, 64, -12.0, 0.5),
        (2.0, 57, 0.5, 0.5),
    ];
    assert_eq!(bends.len(), want.len(), "{bends:?}");
    for (got, want) in bends.iter().zip(want) {
        assert!((got.0 - want.0).abs() < 1e-9, "{got:?} vs {want:?}");
        assert_eq!((got.1, got.2), (want.1, want.2));
        assert!((got.3 - want.3).abs() < 1e-6, "{got:?} vs {want:?}");
    }
    // every bend follows its own note-on
    for (i, e) in song.events.iter().enumerate() {
        if let EventKind::Bend { note, channel, .. } = e.kind {
            let on = song.events[..i].iter().rev().find(|p| {
                matches!(p.kind, EventKind::NoteOn { note: n, channel: c, .. } if n == note && c == channel)
            });
            assert!(on.map_or(false, |p| p.time == e.time), "bend before its note");
        }
    }
    // the plain token survives for the note parser
    let (plain, bends) = split_bends("[C4>D4 G4]:1@0.5").unwrap();
    assert_eq!(plain, "[C4 G4]:1@0.5");
    assert_eq!(bends.target(0), Some(BendTarget::Note(62)));
    assert_eq!(bends.target(1), None);
    for bad in [
        "track a\nR>C4\n",
        "track b kit=909\nBD>C4\n",
        "track a\n[C4>D4 E4]>E4\n",
        "track a\nC4>G3>A3\n",
        "track a\nC4>+60\n",
        "track a\nC4>H9\n",
    ] {
        assert!(parse_song(bad).is_err(), "should reject {bad:?}");
    }
}

#[test]
fn note_tokens() {
    let (notes, dur, vel, _, _) = parse_note_token("C4:2@0.7", 0.8, 1.0, None).unwrap();
    assert_eq!(notes, vec![60]);
    assert_eq!(dur, 2.0);
    assert_eq!(vel, 0.7);

    let (notes, dur, _, _, _) = parse_note_token("[C4 E4 G4]:0.5", 0.8, 1.0, None).unwrap();
    assert_eq!(notes, vec![60, 64, 67]);
    assert_eq!(dur, 0.5);

    let (notes, dur, _, _, _) = parse_note_token("R:4", 0.8, 1.0, None).unwrap();
    assert!(notes.is_empty());
    assert_eq!(dur, 4.0);

    // default duration comes from the track's len option
    let (_, dur, _, _, _) = parse_note_token("C4", 0.8, 0.5, None).unwrap();
    assert_eq!(dur, 0.5);
}

#[test]
fn full_song() {
    let events = parse_song("bpm 120\ntrack a vel=0.9\nC4 E4:1 | R:2 [C3 G3]:2\n")
        .unwrap()
        .events;
    // the tempo, then 4 sounding notes -> 8 events (on + off each)
    assert!(matches!(events[0].kind, EventKind::Clock { beat, bpm } if beat == 0.0 && bpm == 120.0));
    let events = &events[1..];
    assert_eq!(events.len(), 8);
    assert_eq!(events[0].time, 0.0);
    assert!(matches!(events[0].kind, EventKind::NoteOn { note: 60, .. }));
    // chord starts after 1 + 1 + 2 beats = 2.0 s at 120 bpm
    let chord_on = events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }) && e.time == 2.0)
        .count();
    assert_eq!(chord_on, 2);
}

#[test]
fn tail_directive_sets_exact_offline_render_allowance() {
    let song = parse_song("bpm 60\ngate 1\ntail 0.25\ntrack a\nC4:1\n").unwrap();
    let mut frames = render_offline(&song, 48000.0);
    let total = (1.25 * 48000.0) as usize;
    assert_eq!(frames.len(), total);
    assert_eq!(frames.peak_voices(), 0);
    assert!(frames.next().is_some());
    assert_eq!(frames.peak_voices(), 1);
    assert_eq!(frames.len(), total - 1);
    assert_eq!(frames.by_ref().count(), total - 1);
    assert_eq!(frames.size_hint(), (0, Some(0)));
    assert_eq!(frames.next(), None);
    assert_eq!(frames.next(), None);
    assert!((song.tail_seconds - 0.25).abs() < f64::EPSILON);
    assert!(parse_song("tail -1\ntrack a\nC4\n").is_err());
}

#[test]
fn automation() {
    let events = parse_song("bpm 60\ntrack a\nC4:8\nautomate cutoff\n400 R:2 8000:4@exp\n")
        .unwrap()
        .events;
    let params: Vec<(f64, f32)> = events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param {
                param: Param::Cutoff,
                value,
                channel: 0,
            } => Some((e.time, value)),
            _ => None,
        })
        .collect();
    // initial set at t=0, then 4 beats * 32 steps of ramp
    assert_eq!(params.len(), 1 + 128);
    assert_eq!(params[0], (0.0, 400.0));
    // ramp starts after the 2-beat hold (t=2s at 60 bpm) and ends at t=6s
    assert!(params[1].0 > 2.0);
    let last = params.last().unwrap();
    assert_eq!(last.0, 6.0);
    assert!((last.1 - 8000.0).abs() < 0.5);
    // geometric ramp is monotonically increasing
    assert!(params.windows(2).all(|w| w[1].1 > w[0].1));
}

#[test]
fn tempo_lane_can_accelerate_continuously_into_audio_rate() {
    let song = parse_song(
        "bpm 56\ngate 1\ntrack arp\n(C4:0.75 E4:0.75 G4:0.75 B4:0.75)x26\n\
             automate bpm\n56 21600:78@exp\n",
    )
    .unwrap();
    let onsets: Vec<_> = song
        .events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::NoteOn { .. } => Some(event.time),
            _ => None,
        })
        .collect();
    let gaps: Vec<_> = onsets.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(gaps.windows(2).all(|pair| pair[1] < pair[0]));
    assert!(gaps.first().unwrap() > &0.7);
    assert!(gaps.last().unwrap() < &0.003);
    assert!(parse_song("track a\nC4\nautomate bpm\n120 24001:1\n").is_err());
}

/// A ritardando that goes on after the last note does not hurry to be done
/// by then: a note far behind it changes nothing for the ones before.
#[test]
fn a_tempo_ramp_longer_than_the_song_keeps_its_pace() {
    let ons = |more: &str| -> Vec<f64> {
        let song = parse_song(&format!("bpm 120\ntrack a\nC4:1 D4:1 E4:1 F4:1\n{more}automate bpm\n120 60:64\n")).unwrap();
        song.events.iter().filter(|e| matches!(e.kind, EventKind::NoteOn { .. })).map(|e| e.time).collect()
    };
    let (short, long) = (ons(""), ons("track b\nR:64 C4:1\n"));
    assert_eq!((short.len(), long.len()), (4, 5));
    assert_eq!(short, long[..4]);
}

/// The tempo's points count where they stand in the song, not in the file:
/// for the notes, and for the clocks the engine is told.
#[test]
fn a_tempo_lane_may_be_written_in_any_order() {
    let song = |lane: &str| parse_song(&format!("bpm 100\ntrack a\n(C4:1)x6\nautomate bpm\n{lane}\n")).unwrap();
    let all = |song: &Song| -> Vec<(f64, String)> { song.events.iter().map(|e| (e.time, format!("{:?}", e.kind))).collect() };
    let forwards = song(">0 120 >4 60");
    let ons: Vec<f64> = forwards.events.iter().filter(|e| matches!(e.kind, EventKind::NoteOn { .. })).map(|e| e.time).collect();
    assert!((ons[5] - ons[4] - 1.0).abs() < 1e-9);
    assert!(forwards.events.iter().any(|e| matches!(e.kind, EventKind::Clock { .. })));
    assert_eq!(all(&song(">4 60 >0 120")), all(&forwards));
}

/// `automate <track>.phase` warps exactly that track's notes by the
/// lane's offset in beats, evaluated exactly at each note: a linear
/// ramp is a constant-rate phase (Reich), a hold is a lock. Other
/// tracks, a kit track sharing the laned track's board, and every
/// automation lane stay on the song clock.
#[test]
fn phase_lane_warps_only_its_track() {
    let ons = |song: &Song, ch: u16| -> Vec<f64> {
        song.events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn { channel, .. } if channel == ch => Some(e.time),
                _ => None,
            })
            .collect()
    };
    let channel = |song: &Song, name: &str| {
        song.tracks.iter().find(|(t, _)| t == name).unwrap().1
    };
    let song = parse_song(
        "bpm 60\ntrack a\n(C4:1)x8\ntrack b\n(E4:1)x8\n\
             automate a.cutoff\n500 R:4 900\n\
             automate a.phase\n0 R:2 0.5:4 R:2\n",
    )
    .unwrap();
    let a = ons(&song, channel(&song, "a"));
    let want = [0.0, 1.0, 2.0, 3.125, 4.25, 5.375, 6.5, 7.5];
    assert_eq!(a.len(), want.len());
    for (got, want) in a.iter().zip(want) {
        assert!((got - want).abs() < 1e-6, "a: {a:?}");
    }
    assert_eq!(
        ons(&song, channel(&song, "b")),
        [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]
    );
    // the cutoff step is still at beat 4, not warped
    let cut = song.events.iter().find(|e| {
        matches!(e.kind, EventKind::Param { param: Param::Cutoff, value, .. } if value == 900.0)
    });
    assert!((cut.unwrap().time - 4.0).abs() < 1e-9);
    // note-offs travel with their notes: the fifth note still ends
    // inside its own (warped) slot
    let off = song
        .events
        .iter()
        .filter(|e| {
            matches!(e.kind, EventKind::NoteOff { channel: c, .. } if c == channel(&song, "a"))
        })
        .nth(4)
        .unwrap()
        .time;
    assert!(off > 4.25 && off < 5.375, "off {off}");

    // h plays k's board (one channel); only h's hats move
    let song = parse_song(
        "bpm 60\ntrack k kit=909\n(BD)x4\ntrack h kit=k\n(CH)x4\n\
             automate h.phase\n0.25\n",
    )
    .unwrap();
    assert_eq!(channel(&song, "k"), channel(&song, "h"));
    let mut hits = ons(&song, channel(&song, "k"));
    hits.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(hits, [0.0, 0.25, 1.0, 1.25, 2.0, 2.25, 3.0, 3.25]);
}

/// A note ends after it starts, also when the lane pulls it ahead of the
/// song's first beat or jumps back inside it: its end used to come first,
/// and the note rang on.
#[test]
fn phase_lane_leaves_no_note_ringing() {
    let held = |notes: &str, lane: &str| -> Vec<(f64, f64)> {
        let text = format!("bpm 60\ngate 1\ntrack a\n{notes}\nautomate a.phase\n{lane}\n");
        let song = parse_song(&text).unwrap();
        let ends = |key: u8| {
            song.events.iter().find(|e| matches!(e.kind, EventKind::NoteOff { note, .. } if note == key))
        };
        let on = |e: &SongEvent| match e.kind {
            EventKind::NoteOn { note, .. } => Some((e.time, ends(note).unwrap().time)),
            _ => None,
        };
        song.events.iter().filter_map(on).collect()
    };
    let near = |got: Vec<(f64, f64)>, want: &[(f64, f64)]| {
        let close = |(g, w): (&(f64, f64), &(f64, f64))| (g.0 - w.0).abs() + (g.1 - w.1).abs() < 1e-6;
        assert!(got.len() == want.len() && got.iter().zip(want).all(close), "{got:?}, not {want:?}");
    };
    near(held("C4:0.25 E4:1", "-0.5"), &[(0.0, 0.25), (0.0, 0.75)]);
    let jump = held("C4:1 D4:0.5 E4:0.5 F4:1", "1 R:2 0");
    near(jump, &[(1.0, 2.0), (2.0, 2.5), (2.0, 3.0), (2.5, 3.0)]);
}

/// A bend rides its warped note: it starts with the note-on and
/// glides over the note's warped length.
#[test]
fn phase_lane_carries_bends() {
    let song = parse_song("bpm 60\ngate 1\ntrack a\nR C4:2>G3\nautomate a.phase\n0 1:4\n")
        .unwrap();
    let on = song
        .events
        .iter()
        .find(|e| matches!(e.kind, EventKind::NoteOn { .. }))
        .unwrap()
        .time;
    let off = song
        .events
        .iter()
        .find(|e| matches!(e.kind, EventKind::NoteOff { .. }))
        .unwrap()
        .time;
    let (at, secs) = song
        .events
        .iter()
        .find_map(|e| match e.kind {
            EventKind::Bend { seconds, .. } => Some((e.time, seconds)),
            _ => None,
        })
        .unwrap();
    // written 1..3; the lane adds b/4: 1.25..3.75
    assert!((on - 1.25).abs() < 1e-6 && (off - 3.75).abs() < 1e-6, "{on} {off}");
    assert!((at - on).abs() < 1e-9, "bend at {at}, note at {on}");
    assert!((secs - 2.5).abs() < 1e-6, "bend length {secs}");
}

#[test]
fn phase_lane_rejects_what_it_cannot_mean() {
    let e = |text: &str| parse_song(text).err().expect("should not parse");
    assert!(e("track a\nC4\nautomate phase\n0\n").contains("automate <track>.phase"));
    assert!(e("track a\nC4\nautomate b.phase\n0\n").contains("no track named 'b'"));
    assert!(e("track a\nC4\nautomate a.phase: 0 during X\n").contains("following lines"));
    assert!(e("track a\nC4\nautomate a.phase\n-0.5:4\n").contains("plain value"));
    // falling one beat per beat stops time; faster reverses it
    assert!(e("track a\n(C4)x8\nautomate a.phase\n0 -4:4\n").contains("must stay above -1"));
    assert!(e("track a\n(C4)x8\nautomate a.phase\n0 -3:4@smooth\n").contains("above -1"));
    // steep but legal, and jumps (step / plain values) are allowed
    assert!(parse_song("track a\n(C4)x8\nautomate a.phase\n0 -3:4 R:1 0 2:1@step\n").is_ok());
}

#[test]
fn scoped_pitch_shift_automation_reaches_its_track() {
    let song = parse_song(
        "bpm 60\ntrack voice\nC4:4\nautomate voice.pitch_shift\n0 R:1 -12:2@smooth\n",
    )
    .unwrap();
    let spread: Vec<_> = song
        .events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Param {
                param: Param::PitchShift,
                channel,
                value,
            } => Some((channel, value)),
            _ => None,
        })
        .collect();
    assert!(!spread.is_empty());
    assert!(spread.iter().all(|(channel, _)| *channel == 1));
    assert!((spread.last().unwrap().1 + 12.0).abs() < 1e-6);
}

/// `set` is a one-value lane on one line: the same events, clamped and
/// refused alike, and the track it is written under goes on.
#[test]
fn set_is_a_lane_with_one_value() {
    let lanes = "track a\nC4 D4\nautomate reverb_wet\n0.2\nautomate a.cutoff\n900\n";
    let set = "track a\nC4\nset reverb_wet=0.2 a.cutoff=900\nD4\n";
    let events = |s: &str| format!("{:?}", parse_song(s).unwrap().events);
    assert_eq!(events(set), events(lanes));

    let song = parse_song("set cutoff=90000\ntrack a\nC4\n").unwrap();
    assert_eq!(song.warnings, ["line 1: cutoff 90000 clamped to 20000"]);
    for bad in ["set cutoff", "set cutoff=loud", "set wobble=1", "set a.cutoff=1", "set azimuth=9"] {
        let e = parse_song(bad).err().expect(bad);
        assert!(e.starts_with("line 1: set "), "{e}");
    }
    // what looks like a knob and is not says what to write
    for (bad, instead) in [("set bpm=90", "bpm 90"), ("track a\nC4\nset a.phase=0.1", "automate a.phase")] {
        let e = parse_song(bad).err().expect(bad);
        assert!(e.ends_with(instead), "{e}");
    }
}

/// `automate eq_high` without a track turns the panel's strip, which no
/// track plays through, so it says so, once.
#[test]
fn a_strip_knob_without_a_track_says_it_turns_nothing() {
    let warnings = |lane: &str| {
        let text = format!("bpm 120\ntrack lead\nA3:4\nautomate {lane}\n-6\n>4 0:4@lin\n");
        parse_song(&text).unwrap().warnings
    };
    let lost = warnings("eq_high");
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(lost[0].contains("line 4: ") && lost[0].contains("automate TRACK.eq_high"), "{lost:?}");
    // a track's own knob, and one that belongs to the whole mix
    assert!(warnings("lead.eq_high").is_empty());
    assert!(warnings("comp_threshold").is_empty());
}

#[test]
fn automation_errors() {
    // ramp before a starting value
    assert!(parse_song("automate cutoff\n8000:4@exp\n").is_err());
    // unknown parameter and unknown shape
    assert!(parse_song("automate flanger\n1 2:1\n").is_err());
    assert!(parse_song("automate cutoff\n400 800:4@bounce\n").is_err());
}

/// Vox tracks: `vox` routes notes to the voice channel, `=lyric`
/// suffixes emit VoxLead events ahead of their note-ons (the vowel
/// owns the beat), and the whole path — DSL to voice box to vocoder
/// to bus — makes sound.
#[test]
fn vox_tracks_sing() {
    use crate::vox::{Phoneme, VOX_CHANNEL};
    let song = parse_song(
        "bpm 120\n\
             track choir vox vel=0.9\n\
             R:1 [A2 E3]:2=HH-EH R:1 A2:1=S-IH-NG-Z:200@0.8\n",
    )
    .unwrap();
    let lyrics: Vec<_> = song
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::VoxLead {
                syl,
                note,
                velocity,
                next,
                ..
            } => Some((e.time, &syl.phones, *note, *velocity, *next)),
            _ => None,
        })
        .collect();
    assert_eq!(lyrics.len(), 2);
    assert_eq!(
        lyrics[0].2, 45,
        "the onset approaches the chord's lowest note (A2)"
    );
    assert!((lyrics[0].3 - 0.9).abs() < 1e-6);
    assert!((lyrics[0].4 as f64 - (lyrics[1].0 - lyrics[0].0)).abs() < 1e-6, "when the second word is due");
    assert_eq!(lyrics[1].4, f32::INFINITY);
    assert_eq!(lyrics[0].1[0].ph, Phoneme::HH);
    assert_eq!(lyrics[0].1[1].ph, Phoneme::EH);
    // per-phoneme overrides survive the trip
    let z = lyrics[1].1.last().unwrap();
    assert_eq!(z.ph, Phoneme::Z);
    assert_eq!(z.ms, Some(200.0));
    assert!((z.amp - 0.8).abs() < 1e-6);
    // the lyric leads its note-on by exactly the onset length
    let first_on = song
        .events
        .iter()
        .find(|e| matches!(e.kind, EventKind::NoteOn { .. }))
        .unwrap();
    let lead = crate::vox::onset_lead_ms(&crate::vox::parse_lyric("HH-EH").unwrap());
    // event times are seconds; constant tempo maps the lead exactly
    let expect = first_on.time - lead as f64 * 0.001;
    assert!(
        (lyrics[0].0 - expect).abs() < 1e-9 && lead > 0.0,
        "VoxLead at {} should lead the note-on at {} by {} ms",
        lyrics[0].0,
        first_on.time,
        lead
    );
    assert!(
        matches!(first_on.kind, EventKind::NoteOn { channel, .. } if channel == VOX_CHANNEL)
    );

    // lyric grammar errors
    assert!(
        parse_song("bpm 120\ntrack a\nC4=AA\n").is_err(),
        "lyrics need a vox track"
    );
    assert!(
        parse_song("bpm 120\ntrack a vox\nR:2=AA\n").is_err(),
        "no lyric on a rest"
    );
    assert!(
        parse_song("bpm 120\ntrack a vox\nC4=QX\n").is_err(),
        "unknown phoneme"
    );
}

/// `words=wait` keeps a word back until the glide before it is over; without
/// it the word is there with its note.
#[test]
fn words_wait_only_when_asked() {
    let hiss = |option: &str| -> f32 {
        let text = format!("bpm 60\ntrack v vox {option}\nA2:1=OW R:0.13 A2:1=S-AA\nautomate vox_level\n0\nautomate vox_dry\n1\n");
        let y: Vec<f32> = render_offline(&parse_song(&text).unwrap(), 48000.0).map(|f| f.0).collect();
        // the S speaks 105 ms before its note, so from 1.025 s on: how much
        // of 1.045 to 1.075 s is hiss
        let part = &y[50160..51600];
        let steps: f32 = part.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        (steps / part.iter().map(|v| v * v).sum::<f32>()).sqrt()
    };
    let (now, waits) = (hiss(""), hiss("words=wait"));
    assert!(now > 2.0 * waits, "the S is on time: {now}, and waits when asked: {waits}");
    for bad in ["track v vox words=late\nA2=OW\n", "track v words=wait\nA2\n"] {
        assert!(parse_song(bad).err().unwrap().contains("words="), "{bad:?}");
    }
}

/// The full render path: a vox chord singing a vowel must be audible
/// through the offline bounce (voice -> vocoder -> bus -> effects).
#[test]
fn vox_song_renders_audibly() {
    let song = parse_song(
        "bpm 120\n\
             track choir vox\n\
             [A2 E3 A3]:6=AA\n",
    )
    .unwrap();
    let frames: Vec<_> = render_offline(&song, 48000.0).collect();
    let peak = frames
        .iter()
        .fold(0.0f32, |a, &(l, r)| a.max(l.abs()).max(r.abs()));
    assert!(peak > 0.05, "the choir should be audible, peak={peak}");
    assert!(frames.iter().all(|&(l, r)| l.is_finite() && r.is_finite()));
}

/// The vowel owns the beat: a lyric's onset consonants are scheduled
/// ahead of the note (VoxLead), so the sung nucleus opens the
/// vocoder AT the note-on, with the onset audible before it.
#[test]
fn vox_vowel_lands_on_the_beat() {
    let sr = 48000.0;
    let song = parse_song(
        "bpm 120\n\
             track choir vox\n\
             R:2 [A2]:4=S-T-R-AA\n",
    )
    .unwrap();
    // The lead event must sit before the beat-2 note-on
    let lead = song
        .events
        .iter()
        .find(|e| matches!(e.kind, EventKind::VoxLead { .. }))
        .expect("a lyric compiles to a VoxLead event");
    assert!(
        lead.time < 1.0 && lead.time > 0.5,
        "VoxLead fires ahead of its 1.0 s note-on: {} s",
        lead.time
    );
    let frames: Vec<_> = render_offline(&song, sr).collect();
    let mono: Vec<f32> = frames.iter().map(|&(l, r)| (l + r) * 0.5).collect();
    // 120 bpm: the note-on is at 1.0 s
    let win = |a: f32, b: f32| {
        let s = &mono[(a * sr) as usize..(b * sr) as usize];
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    };
    let vowel = win(1.05, 1.6);
    assert!(
        win(1.0, 1.06) > 0.5 * vowel,
        "the nucleus must be open right at the beat: {} vs vowel {}",
        win(1.0, 1.06),
        vowel
    );
    assert!(
        win(0.8, 0.99) > 0.02 * vowel,
        "the onset consonants must speak before the beat, rms={}",
        win(0.8, 0.99)
    );
    assert!(
        win(0.2, 0.7) < 0.05 * vowel,
        "silence before the syllable starts, rms={}",
        win(0.2, 0.7)
    );
}

/// Write a small PCM16 mono WAV to the temp dir for sampler tests.
fn write_test_wav(name: &str) -> String {
    let rate = 22050u32;
    let n = rate as usize / 2; // half a second of 440 Hz
    let mut data = Vec::with_capacity(44 + n * 2);
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&(36 + n as u32 * 2).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 1] {
        data.extend_from_slice(&v.to_le_bytes()); // PCM, mono
    }
    data.extend_from_slice(&rate.to_le_bytes());
    data.extend_from_slice(&(rate * 2).to_le_bytes());
    for v in [2u16, 16] {
        data.extend_from_slice(&v.to_le_bytes()); // block align, bits
    }
    data.extend_from_slice(b"data");
    data.extend_from_slice(&(n as u32 * 2).to_le_bytes());
    let w = std::f32::consts::TAU * 440.0 / rate as f32;
    for i in 0..n {
        let s = ((i as f32 * w).sin() * 0.5 * 32767.0) as i16;
        data.extend_from_slice(&s.to_le_bytes());
    }
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, data).unwrap();
    path.to_string_lossy().into_owned()
}

/// The throat options parse into the slot, and a smp_formant lane on a
/// slot with none of them still reaches it: the lane alone makes the
/// slot a formant slot at load, so +12 moves its sound up.
#[test]
fn throat_options_and_lanes_reach_the_slot() {
    let wav = write_test_wav("patina-throat-test.wav");
    let song = parse_song(&format!(
        "track a sample={wav} formant\nC4\n\
             track b sample={wav} formant=-5 formant_keep=0.5\nC4\n\
             track c sample={wav}\nC4\n"
    ))
    .unwrap();
    let cfg = |i: usize| song.samplers[i].cfg;
    assert!(cfg(0).formant && cfg(0).formant_keep == 1.0 && cfg(0).formant_semis == 0.0);
    assert!(cfg(1).formant && cfg(1).formant_keep == 0.5 && cfg(1).formant_semis == -5.0);
    assert!(!cfg(2).formant);
    let centroid = |lane: &str| {
        let song = parse_song(&format!(
            "track keys sample={wav} root=C4 loop\nC4:2\nautomate keys.{lane}\n"
        ))
        .unwrap();
        let x: Vec<f32> = render_offline(&song, 48000.0).map(|(l, _)| l).collect();
        let seg = &x[24000..24000 + 4096];
        let (mut num, mut den) = (0.0f64, 0.0f64);
        for k in 1..400 {
            let f = k as f64 * 20.0;
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in seg.iter().enumerate() {
                let ph = std::f64::consts::TAU * f * i as f64 / 48000.0;
                re += v as f64 * ph.cos();
                im += v as f64 * ph.sin();
            }
            num += f * (re * re + im * im);
            den += re * re + im * im;
        }
        num / den
    };
    let (plain, moved) = (centroid("smp_gain\n0.8"), centroid("smp_formant\n12"));
    assert!(moved > 1.4 * plain, "a +12 throat lane: centroid {plain:.0} -> {moved:.0} Hz");
}

/// The glitch lanes follow the song's tempo: at 150 bpm a track's
/// 1/16 stutter repeats every 0.1 s (a rising sine, which never
/// repeats by itself, correlates with itself one repeat back), and an
/// unscoped tape stop over a beat leaves the whole mix silent.
#[test]
fn glitch_lanes_follow_the_tempo_on_a_track_and_the_bus() {
    let render = |lanes: &str| -> Vec<f32> {
        let song = parse_song(&format!(
            "bpm 150\ngate 1\nautomate reverb_wet\n0\n\
                 track a\nA3:4>A5\nautomate a.waveform\n0\n{lanes}"
        ))
        .unwrap();
        render_offline(&song, 48000.0).map(|(l, _)| l).collect()
    };
    // normalized correlation of x[k] and x[k - lag] over a window
    let corr = |x: &[f32], at: usize, lag: usize| {
        let (mut xy, mut xx, mut yy) = (0.0f64, 0.0f64, 0.0f64);
        for k in at..at + 9600 {
            let (a, b) = (x[k] as f64, x[k - lag] as f64);
            xy += a * b;
            xx += a * a;
            yy += b * b;
        }
        xy / (xx * yy).sqrt().max(1e-30)
    };
    // beat 1 is 0.4 s (sample 19200); a 1/16 is 4800 samples
    let plain = render("");
    let stut = render("automate a.stutter\n0 >1 16\n");
    assert!(corr(&plain, 30000, 4800) < 0.5, "the sweep alone repeats");
    assert!(
        corr(&stut, 30000, 4800) > 0.99,
        "a 1/16 stutter at 150 bpm: correlation {:.3} one repeat back",
        corr(&stut, 30000, 4800)
    );
    // the bus: a one-beat stop from beat 1 is over by beat 2 (0.8 s)
    let rms = |x: &[f32], a: usize, b: usize| {
        (x[a..b].iter().map(|v| (v * v) as f64).sum::<f64>() / (b - a) as f64).sqrt()
    };
    let stop = render("automate tape_stop\n0 >1 1\n");
    assert!(rms(&plain, 42000, 72000) > 0.01);
    assert!(rms(&stop, 42000, 72000) < 1e-4, "a stopped bus: rms {:.6}", rms(&stop, 42000, 72000));
    // before it engages, the mix is untouched
    assert_eq!(&stop[..19000], &plain[..19000]);
    // a reverse lane's opening 0 sets the reverser listening, so its
    // first slice (beat 1 to 2) is beat 0 to 1 played backwards
    let rev = render("automate a.reverse\n0 >1 4\n");
    let (mut xy, mut xx, mut yy) = (0.0f64, 0.0f64, 0.0f64);
    for u in 500..18700 {
        let (a, b) = (rev[19200 + u] as f64, plain[19199 - u] as f64);
        xy += a * b;
        xx += a * a;
        yy += b * b;
    }
    let c = xy / (xx * yy).sqrt().max(1e-30);
    assert!(c > 0.95, "the first reversed slice against beat 0-1 backwards: {c:.3}");
}

/// The granular engine from the song format, on a track and on the
/// bus. A track's cloud frozen during its first note (A4) keeps
/// sounding A4 after the track has moved on to E5, which never gets
/// into the frozen buffer; an unscoped engine an octave up moves the
/// whole mix to 880 Hz.
#[test]
fn granular_lanes_reach_a_track_and_the_bus() {
    let render = |opts: &str, lanes: &str| -> Vec<f32> {
        let song = parse_song(&format!(
            "bpm 120\ngate 1\nautomate reverb_wet\n0\n\
                 track a {opts}\nA4:2 E5:2\nautomate a.waveform\n0\n{lanes}"
        ))
        .unwrap();
        render_offline(&song, 48000.0).map(|(l, _)| l).collect()
    };
    // a sinusoid's amplitude near f: Hann-windowed 1024-sample blocks
    let band = |x: &[f32], f: f64| -> f64 {
        let n = 1024;
        let blocks = x.len() / n;
        let mut sum = 0.0;
        for b in 0..blocks {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for i in 0..n {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                let ph = std::f64::consts::TAU * f * i as f64 / 48000.0;
                re += x[b * n + i] as f64 * w * ph.cos();
                im += x[b * n + i] as f64 * w * ph.sin();
            }
            sum += (re * re + im * im).sqrt() / (0.25 * n as f64);
        }
        sum / blocks as f64
    };
    let cloud = "gran=1 gran_size=80 gran_density=50 gran_pos=0.2 gran_spray=0.1";
    // beat 2 is 1 s (48000); the E5 plays 1-2 s
    let live = render(cloud, "");
    let frozen = render(cloud, "automate a.gran_freeze\n0 >1.5 1\n");
    let (lt, ft) = (&live[60000..90000], &frozen[60000..90000]);
    assert!(band(lt, 659.26) > 5.0 * band(lt, 440.0), "live, the cloud follows the track");
    assert!(
        band(ft, 440.0) > 20.0 * band(ft, 659.26),
        "frozen at beat 1.5: A4 {:.4}, E5 {:.4}",
        band(ft, 440.0),
        band(ft, 659.26)
    );
    // the bus engine, an octave up, grains in phase (a 1200-sample
    // clock is 11 cycles of 440 Hz)
    let bus = render(
        "",
        "automate gran\n1\nautomate gran_pitch\n12\nautomate gran_size\n60\n\
             automate gran_density\n40\n",
    );
    let b = &bus[20000..44000];
    assert!(band(b, 880.0) > 10.0 * band(b, 440.0), "the whole mix an octave up");
    // and a song that never touches it builds none: the plain track
    let plain = render("", "");
    let wire = render("gran=0", "");
    assert_eq!(plain.len(), wire.len());
    let worst = plain.iter().zip(&wire).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-6, "gran=0 is a wire on the strip: {worst}");
}

/// The granular send from the song format: a track's `gran_send=`
/// feeds the send engine, whose `grains` line puts every grain an
/// octave up (a one-interval pitch set), so 880 Hz appears in the mix
/// beside the track's own 440; a track that sends nothing stays out of
/// the cloud; and with no send there is no cloud at all.
#[test]
fn the_granular_send_hears_only_what_is_sent() {
    let render = |text: &str| -> Vec<f32> {
        let song = parse_song(&format!(
            "bpm 120\ngate 1\nautomate reverb_wet\n0\n\
                 grains gran_size=60 gran_density=40 gran_pos=0.2 gran_pitches=12\n{text}"
        ))
        .unwrap();
        render_offline(&song, 48000.0).map(|(l, _)| l).collect()
    };
    let band = |x: &[f32], f: f64| -> f64 {
        let n = 1024;
        let blocks = x.len() / n;
        let mut sum = 0.0;
        for b in 0..blocks {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for i in 0..n {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                let ph = std::f64::consts::TAU * f * i as f64 / 48000.0;
                re += x[b * n + i] as f64 * w * ph.cos();
                im += x[b * n + i] as f64 * w * ph.sin();
            }
            sum += (re * re + im * im).sqrt() / (0.25 * n as f64);
        }
        sum / blocks as f64
    };
    let tracks = |send: &str| {
        format!(
            "track a {send}\nA4:4\nautomate a.waveform\n0\n\
                 track b\nC5:4\nautomate b.waveform\n0\n"
        )
    };
    let sent = render(&tracks("gran_send=1"));
    let dry = render(&tracks("gran_send=0"));
    let (s, d) = (&sent[30000..80000], &dry[30000..80000]);
    let c6 = 2.0 * 523.25;
    assert!(band(s, 880.0) > 0.3 * band(s, 440.0), "the send's octave: {:.4}", band(s, 880.0));
    assert!(band(s, c6) < 0.05 * band(s, 880.0), "b sent nothing: {:.4}", band(s, c6));
    assert!(
        band(s, 880.0) > 20.0 * band(d, 880.0),
        "no send, no cloud: 880 Hz {:.5} sent, {:.5} not",
        band(s, 880.0),
        band(d, 880.0)
    );
    // the dry tracks are untouched by the send's presence
    assert!((band(s, 440.0) / band(d, 440.0) - 1.0).abs() < 0.05);
    // a lane on the send, and the refusals
    assert!(parse_song("track a gran_send=1\nA4\nautomate grains.gran_density\n10 80:4\n").is_ok());
    for bad in [
        "track grains\nA4\n",
        "track a\nA4\nautomate grains.cutoff\n100\n",
        "track a gran_pitches=30\nA4\n",
        "track a gran_pitches=0,x\nA4\n",
        "gran_pitches\ntrack a\nA4\n",
        // a set with no engine to draw it
        "track a gran_pitches=0,12\nA4\n",
        "gran_pitches 0,12\ntrack a\nA4\n",
        "grains gran_pitches=0,12\ntrack a\nA4\n",
        "grains cutoff=100\ntrack a\nA4\n",
    ] {
        assert!(parse_song(bad).is_err(), "accepted: {bad:?}");
    }
}

/// spec_freeze holds a frame on any track: a synth, a 909 kit and a
/// string instrument, each frozen mid-note, keep sounding long after
/// the dry track has gone quiet.
#[test]
fn spectral_freeze_works_on_any_track() {
    let tail = |track: &str, freeze: bool| -> f64 {
        let lane = if freeze { "automate t.spec_freeze\n0 >0.25 1\n" } else { "" };
        let song = parse_song(&format!(
            "bpm 120\ngate 1\ntail 2\nautomate reverb_wet\n0\n{track}\n{lane}"
        ))
        .unwrap();
        render_offline(&song, 48000.0).skip(72000).take(24000).map(|(l, r)| (l * l + r * r) as f64).sum()
    };
    for track in ["track t\nA4:0.5", "track t kit=909\nBD:0.5", "track t string\nA3:0.5"] {
        let (held, dry) = (tail(track, true), tail(track, false));
        assert!(held > 1000.0 * dry.max(1e-12), "{track}: frozen {held:.3e}, dry {dry:.3e}");
    }
}

/// The spectral inserts from the song format. A track frozen during
/// its first note (A4) holds A4 after moving on to E5, which never
/// gets through; a track morphed fully toward a muted track (`gain=0`
/// keeps feeding the morph) sounds as that track; an unscoped pitch
/// lane moves the whole mix an octave.
#[test]
fn spectral_lanes_reach_a_track_a_source_and_the_bus() {
    let render = |text: &str| -> Vec<f32> {
        let song = parse_song(&format!("bpm 120\ngate 1\nautomate reverb_wet\n0\n{text}")).unwrap();
        render_offline(&song, 48000.0).map(|(l, _)| l).collect()
    };
    let band = |x: &[f32], f: f64| -> f64 {
        let n = 4096;
        let blocks = x.len() / n;
        let mut sum = 0.0;
        for b in 0..blocks {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for i in 0..n {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                let ph = std::f64::consts::TAU * f * i as f64 / 48000.0;
                re += x[b * n + i] as f64 * w * ph.cos();
                im += x[b * n + i] as f64 * w * ph.sin();
            }
            sum += (re * re + im * im).sqrt() / (0.25 * n as f64);
        }
        sum / blocks as f64
    };
    let sines = "automate a.waveform\n0\n";
    // the E5 plays 1-2 s
    let frozen = render(&format!("track a\nA4:2 E5:2\n{sines}automate a.spec_freeze\n0 >1.5 1\n"));
    let f = &frozen[60000..90000];
    assert!(
        band(f, 440.0) > 50.0 * band(f, 659.26),
        "frozen at beat 1.5: A4 {:.4}, E5 {:.4}",
        band(f, 440.0),
        band(f, 659.26)
    );
    let morph = render(&format!(
        "track b gain=0\nE5:4\nautomate b.waveform\n0\n\
             track a spec_from=b spec_morph=1\nA4:4\n{sines}"
    ));
    let m = &morph[30000..80000];
    assert!(band(m, 659.26) > 50.0 * band(m, 440.0), "morphed all the way to the muted E5");
    assert!(band(m, 659.26) > 0.01, "the morph is too quiet: {:.4}", band(m, 659.26));
    let bus = render(&format!("track a\nA4:4\n{sines}automate spec_pitch\n12\n"));
    let b = &bus[30000..80000];
    assert!(band(b, 880.0) > 30.0 * band(b, 440.0), "the whole mix an octave up");
    assert!(parse_song("track a spec_from=nope\nA4\n").is_err());
    assert!(parse_song("track a spec_from=a\nA4\n").is_err());
}

/// Bodies from the song format: a short note inside a cathedral rings
/// on for seconds where the dry note has stopped, on a track and across
/// the bus alike; a morph from a room to the cathedral rings longer the
/// further it goes; and a body lane with no body to turn is refused.
#[test]
fn body_lanes_put_a_track_inside_a_body() {
    let tail = |text: &str| -> f64 {
        let song = parse_song(&format!("bpm 120\ngate 1\ntail 3\nautomate reverb_wet\n0\n{text}")).unwrap();
        let out = render_offline(&song, 48000.0);
        out.skip(72000).take(48000).map(|(l, r)| (l * l + r * r) as f64).sum()
    };
    let dry = tail("track a\nA4:0.5\n");
    let inside = tail("track a body=cathedral\nA4:0.5\n");
    let bus = tail("body cathedral\ntrack a\nA4:0.5\n");
    assert!(inside > 1000.0 * dry.max(1e-9), "the cathedral rings on: {inside:.3e} against {dry:.3e} dry");
    assert!(bus > 1000.0 * dry.max(1e-9), "the bus cathedral rings on: {bus:.3e}");
    let room = tail("track a body=room..cathedral\nA4:0.5\n");
    let half = tail("track a body=room..cathedral body_morph=0.5\nA4:0.5\n");
    let full = tail("track a body=room..cathedral body_morph=1\nA4:0.5\n");
    assert!(room < half && half < full, "the morph lengthens the ring: {room:.3e} {half:.3e} {full:.3e}");
    assert!(parse_song("track a body=nope\nA4\n").is_err());
    assert!(parse_song("track a\nA4\nautomate a.body_mix\n0.5\n").is_err());
    assert!(parse_song("track a\nA4\nautomate body_morph\n0.5\n").is_err());
    assert!(parse_song("body\ntrack a\nA4\n").is_err());
}

/// Binaural placement from the song format: a lane sweeping a track
/// from the left (-90) to the right (+90) moves the louder ear with it,
/// a track-line `azimuth=90` leads in the right ear, and a placement
/// with no track is refused.
#[test]
fn binaural_lanes_place_a_track() {
    let render = |text: &str| -> (Vec<f32>, Vec<f32>) {
        let song = parse_song(&format!("bpm 120\ngate 1\nautomate reverb_wet\n0\n{text}")).unwrap();
        render_offline(&song, 48000.0).unzip()
    };
    let rms = |x: &[f32]| (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len() as f64).sqrt();
    let (l, r) = render("track a\nA4:8\nautomate a.azimuth\n-90 R:2 90:2 R:4\n");
    // beats 0-2 left (0-1 s), beats 4-8 right (2-4 s)
    let early = 20.0 * (rms(&l[12000..44000]) / rms(&r[12000..44000])).log10();
    let late = 20.0 * (rms(&r[110000..180000]) / rms(&l[110000..180000])).log10();
    assert!(early > 3.0, "at -90 the left ear is louder by {early:.1} dB");
    assert!(late > 3.0, "at +90 the right ear is louder by {late:.1} dB");
    // the right ear hears a click first: cross-correlate the two ears
    let (l, r) = render("track a azimuth=90 distance=2\nA4:2\n");
    let lag = (-60i32..=60)
        .max_by(|&a, &b| {
            let c = |k: i32| -> f64 {
                (20000..40000).map(|n| l[n] as f64 * r[(n as i32 - k) as usize] as f64).sum()
            };
            c(a).total_cmp(&c(b))
        })
        .unwrap();
    assert!((25..=38).contains(&lag), "the left ear lags the right by {lag} samples");
    assert!(parse_song("track a\nA4\nautomate azimuth\n90\n").is_err());
}

/// A `sample=` track becomes a sampler slot on its own channel, its
/// notes route there, `automate <track>.smp_*` follows, and the whole
/// path — DSL to tape deck to bus — makes sound.
#[test]
fn sampler_tracks_play_the_tape_deck() {
    use crate::sampler::SAMPLER_CHANNEL_BASE;
    let wav = write_test_wav("patina-sampler-test.wav");
    let song = parse_song(&format!(
        "bpm 120\n\
             track keys sample={wav} root=C4 loop xfade=0.02 attack=0.01 release=0.3\n\
             C4:2 G4:2\n\
             automate keys.smp_pitch\n\
             0 -12:2@lin\n"
    ))
    .unwrap();
    assert_eq!(song.samplers.len(), 1);
    assert_eq!(song.samplers[0].cfg.root, 60);
    assert!(song.samplers[0].cfg.loop_pts.is_some());

    let ons: Vec<u16> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::NoteOn { channel, .. } => Some(channel),
            _ => None,
        })
        .collect();
    assert_eq!(ons, vec![SAMPLER_CHANNEL_BASE, SAMPLER_CHANNEL_BASE]);
    assert!(song.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Param { param: Param::SmpPitch, channel, .. }
            if channel == SAMPLER_CHANNEL_BASE
    )));

    let frames: Vec<_> = render_offline(&song, 48000.0).collect();
    let peak = frames
        .iter()
        .fold(0.0f32, |a, &(l, r)| a.max(l.abs()).max(r.abs()));
    assert!(peak > 0.05, "the tape deck should be audible, peak={peak}");
    assert!(frames.iter().all(|&(l, r)| l.is_finite() && r.is_finite()));

    // Vintage converters, tempo-fit, and the slot filter parse into
    // the slot config; beats= solves the varispeed for the tempo
    let song = parse_song(&format!(
        "bpm 120\n\
             track chop sample={wav} chop=4 bits=12 rate=26040 cutoff=1200 res=0.4 beats=1\n\
             C4:1\n"
    ))
    .unwrap();
    let cfg = &song.samplers[0].cfg;
    assert!(cfg.zoh, "bits=/rate= should enable the ZOH DAC");
    assert_eq!(song.samplers[0].data.rate, 26040);
    assert!((cfg.cutoff - 1200.0).abs() < 1e-3);
    assert!((cfg.res - 0.4).abs() < 1e-3);
    // reel is 0.5 s; 1 beat at 120 bpm is 0.5 s -> unity speed
    assert!(
        (cfg.speed - 1.0).abs() < 0.02,
        "beats fit speed {}",
        cfg.speed
    );

    // grammar errors
    assert!(
        parse_song("bpm 120\ntrack a root=C3\nC4\n").is_err(),
        "sampler options need sample="
    );
    assert!(
        parse_song(&format!("bpm 120\ntrack a sample={wav} bits=2\nC4\n")).is_err(),
        "bits out of range"
    );
    assert!(
        parse_song(&format!("bpm 120\ntrack a sample={wav} loop=0.5:0.1\nC4\n")).is_err(),
        "backwards loop points"
    );
    assert!(
        parse_song(&format!("bpm 120\ntrack a sample={wav} mode=maybe\nC4\n")).is_err(),
        "unknown play mode"
    );
}

#[test]
fn bundled_songs_parse() {
    for text in [
        include_str!("../../songs/vox-humana.song"),
        include_str!("../../songs/ferris-wheel.song"),
        include_str!("../../songs/grid-runner.song"),
        include_str!("../../songs/tide-engine.song"),
        include_str!("../../songs/polaris.song"),
        include_str!("../../songs/pressure-lines.song"),
    ] {
        let events = parse_song(text).unwrap().events;
        assert!(events.iter().any(|e| matches!(e.kind, EventKind::NoteOn { .. })));
        for pair in events.windows(2) {
            assert!(pair[0].time <= pair[1].time);
        }
    }
}

/// Whether a song's text has a note, a hit or a phrase under a `track` line.
fn has_notes(text: &str) -> bool {
    let rest = |token: &str| {
        let token = token.trim_start_matches('(');
        token.starts_with(['|', '.', '>'])
            || token.strip_prefix('R').is_some_and(|t| !t.starts_with(char::is_alphabetic))
    };
    let mut on_track = false;
    text.lines().any(|line| {
        let line = strip_comment(line);
        match line.split_whitespace().next() {
            Some("track") => on_track = true,
            Some("automate" | "set" | "section" | "bus" | "bounce" | "bpm" | "gate" | "tail") => {
                on_track = false
            }
            _ => return on_track && line.split_whitespace().any(|token| !rest(token)),
        }
        false
    })
}

/// Every song in songs/ has notes. Two of them had lost theirs for months:
/// a knob that moves is an event too, so they still loaded. This one only
/// reads, and so covers the songs whose recordings are not in the repo.
#[test]
fn no_song_is_without_notes() {
    let mut songs = 0;
    for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/songs")).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|e| e == "song") {
            assert!(has_notes(&std::fs::read_to_string(&path).unwrap()), "{path:?} has no notes");
            songs += 1;
        }
    }
    assert!(songs > 50, "{songs} songs");
    assert!(!has_notes("track a\nR:4 | (R)x2 # C4\nautomate cutoff\n900 300:4\n"));
    assert!(has_notes("track a kit=909\nR:4 RS\n"));
}

#[test]
fn sharps_survive_comment_stripping() {
    // F#4 must not be truncated as a comment; trailing comments after
    // whitespace still work
    let events = parse_song("bpm 120\ntrack a\nF#4 [G2 F#3]:2 # a comment\n")
        .unwrap()
        .events;
    let ons = events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
        .count();
    assert_eq!(ons, 3);
}

/// Cards rendered on several threads and summed in voice order must be
/// the serial render, sample for sample: the pool is a speedup, never a
/// different instrument.
#[test]
fn parallel_cards_are_bit_identical() {
    let song = parse_song(
        "bpm 120\ntail 0.5\n\
             track pad patch=tidewater\n[C3 E3 G3 B3]:4 [F3 A3 C4]:4\n\
             track lead patch=init echo_send=0.3\n(C5:0.5 G4:0.5 E5:1)x4\n\
             automate cutoff\n400 3000:8@exp\n",
    )
    .unwrap();
    let serial: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
    let parallel: Vec<(f32, f32)> =
        render_offline(&song, 48000.0).with_card_lanes(3).collect();
    // after a stall the owner renders alone for a while, then hands the
    // cards back to the lanes: still the same render
    let stalled: Vec<(f32, f32)> = render_offline(&song, 48000.0)
        .with_card_lanes(3)
        .with_stalled_lanes(50_000)
        .collect();
    for (name, other) in [("parallel", &parallel), ("after a stall", &stalled)] {
        assert_eq!(serial.len(), other.len());
        for (i, (s, p)) in serial.iter().zip(other.iter()).enumerate() {
            assert!(
                s.0.to_bits() == p.0.to_bits() && s.1.to_bits() == p.1.to_bits(),
                "sample {i}: serial {s:?} vs {name} {p:?}"
            );
        }
    }
}

/// `spread_mode=1` fans a chord out from its bass the same way every
/// time it is struck: the lowest note in the middle, then right, left,
/// right and left again a step wider each pair; a note let go frees
/// its slot for the next; `spread_card=` starts a track further out.
#[test]
fn a_fan_track_spreads_each_chord_from_its_bass() {
    // L/R balance (dB, + = left) of the partial at `hz` over 0.5..1.5 s
    let balance = |text: &str, hz: f32| -> f32 {
        let song = parse_song(text).unwrap();
        let out: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
        let (mut l, mut r) = ((0.0f64, 0.0f64), (0.0f64, 0.0f64));
        for (i, (a, b)) in out[24000..72000].iter().enumerate() {
            let ph = std::f64::consts::TAU * hz as f64 * (24000 + i) as f64 / 48000.0;
            let (c, s) = (ph.cos(), ph.sin());
            l = (l.0 + *a as f64 * c, l.1 + *a as f64 * s);
            r = (r.0 + *b as f64 * c, r.1 + *b as f64 * s);
        }
        (10.0 * ((l.0 * l.0 + l.1 * l.1) / (r.0 * r.0 + r.1 * r.1)).log10()) as f32
    };
    // a fan track: spread 0.8, its notes from slot `card` on
    let fan = |name: &str, card: u32, notes: &str| {
        format!(
            "track {name} patch=init\n{notes}\nautomate {name}.spread\n0.8\n\
                 automate {name}.spread_mode\n1\nautomate {name}.spread_card\n{card}\n"
        )
    };
    let song = |tracks: String| format!("bpm 120\ntail 0\nautomate reverb_wet\n0\n{tracks}");
    // slot 1 at a quarter of 0.85 * spread to the right: L/R -2.34 dB
    let theta = (1.0 + 0.25 * 0.85 * 0.8f32) * std::f32::consts::FRAC_PI_4;
    let step = 20.0 * (theta.sin() / theta.cos()).log10();
    let chord = song(fan("pad", 0, "[C3 E3 G3]:4"));
    let (c, e, g) = (
        balance(&chord, 130.81),
        balance(&chord, 164.81),
        balance(&chord, 196.0),
    );
    assert!(c.abs() < 0.1, "the bass sits in the middle: {c:.2} dB");
    assert!((e + step).abs() < 0.2, "the second note sits right: {e:.2} dB");
    assert!((g - step).abs() < 0.2, "the third note sits left: {g:.2} dB");
    // struck after a four-note chord, the same chord lands the same way
    let again = song(fan("pad", 0, "[C2 D3 F3 A3]:1 [C3 E3 G3]:4"));
    let e_again = balance(&again, 164.81);
    assert!((e_again - e).abs() < 0.05, "E3 moved: {e:.2} then {e_again:.2} dB");
    let held = song(fan("pad", 0, "C3:6") + &fan("pad2", 2, "E3:6"));
    let (c2, e2) = (balance(&held, 130.81), balance(&held, 164.81));
    assert!(c2.abs() < 0.1, "a track's own first note is its slot 0: {c2:.2} dB");
    assert!(
        (e2 - step).abs() < 0.2,
        "spread_card=2 puts the part's first note on slot 2: {e2:.2} dB"
    );
}

/// A card one track let go of starts the next track's note from that
/// track's patch at rest: a driven, key-synced analog sine (kick808)
/// that takes over a bright digital pad's idle cards attacks as
/// cleanly as it does alone (the stale open filter and coupling charge
/// made a click 50 dB over the note's own top end).
#[test]
fn a_card_that_changes_hands_carries_nothing_over() {
    let pad = "track pad patch=init\n([C3 G3 C4 E4 B4]:0.25 R:1.75)x4\n\
                   automate pad.circuit\n2\nautomate pad.cutoff\n20000\n\
                   automate pad.release\n0.01\n";
    let kick = "track k patch=kick808\n(R:1 C2:0.5 R:0.5)x4\n";
    let top_end = |text: &str, solo: u16| -> Vec<f32> {
        let song = parse_song(text).unwrap();
        let out: Vec<(f32, f32)> = render_offline_solo(&song, 48000.0, Some(solo)).collect();
        // a 4-pole 3 kHz high-pass (two cascaded 2-pole RBJ sections)
        let (w, q) = (
            std::f32::consts::TAU * 3000.0 / 48000.0,
            std::f32::consts::FRAC_1_SQRT_2,
        );
        let (cw, al) = (w.cos(), w.sin() / (2.0 * q));
        let a0 = 1.0 + al;
        let b = [
            (1.0 + cw) / 2.0 / a0,
            -(1.0 + cw) / a0,
            (1.0 + cw) / 2.0 / a0,
        ];
        let a = [-2.0 * cw / a0, (1.0 - al) / a0];
        let mut x: Vec<f32> = out.iter().map(|f| 0.5 * (f.0 + f.1)).collect();
        for _ in 0..2 {
            let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0, 0.0, 0.0);
            for v in x.iter_mut() {
                let y = b[0] * *v + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
                (x2, x1, y2, y1) = (x1, *v, y1, y);
                *v = y;
            }
        }
        // each kick's first 20 ms (beats 1, 3, 5, 7 at 120 bpm)
        (0..4)
            .map(|k| {
                let a = (0.5 + k as f32) * 48000.0;
                let a = a as usize;
                x[a..a + 960].iter().fold(0.0f32, |m, v| m.max(v.abs()))
            })
            .collect()
    };
    let alone = top_end(&format!("bpm 120\ntail 0\n{kick}"), 1);
    let after_pad = top_end(&format!("bpm 120\ntail 0\n{pad}{kick}"), 2);
    for (k, (a, p)) in alone.iter().zip(&after_pad).enumerate() {
        let db = 20.0 * (p / a.max(1e-9)).log10();
        assert!(
            db.abs() < 6.0,
            "kick {k}: top end {db:.1} dB off its solo render ({p} vs {a})"
        );
    }
}

/// `( ... )xN` groups expand to N repetitions; `>B` seeks the track
/// cursor to absolute beat B, in both note and automation tracks.
#[test]
fn repeat_groups_and_seek_tokens() {
    let song = parse_song("bpm 120\ntrack a\n(C4:1)x4\n>10 E4:1\n").unwrap();
    let ons: Vec<(f64, u8)> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::NoteOn { note, .. } => Some((e.time, note)),
            _ => None,
        })
        .collect();
    assert_eq!(ons.len(), 5);
    assert_eq!(ons[0], (0.0, 60));
    assert_eq!(ons[3], (1.5, 60)); // beat 3 at 120 bpm
    assert_eq!(ons[4], (5.0, 64)); // sought to beat 10
                                   // nesting expands innermost-first
    let song = parse_song("bpm 120\ntrack a\n((C4:1)x2 D4:1)x2\n").unwrap();
    let pitches: Vec<u8> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::NoteOn { note, .. } => Some(note),
            _ => None,
        })
        .collect();
    assert_eq!(pitches, vec![60, 60, 62, 60, 60, 62]);
    // seek works in automation too
    let song = parse_song("bpm 60\ntrack a\nC4:20\nautomate cutoff\n400 >16 800:2\n").unwrap();
    let last = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param {
                param: Param::Cutoff,
                value,
                ..
            } => Some((e.time, value)),
            _ => None,
        })
        .last()
        .unwrap();
    assert_eq!(last.0, 18.0); // ramp ends at beat 18 = 18 s at 60 bpm
    assert!((last.1 - 800.0).abs() < 0.5);
    assert!(parse_song("track a\n(C4:1\n").is_err());
}

/// Channel patches build on the NEUTRAL base — nothing inherited from
/// the live panel's musical defaults — and `waveform` acts as the
/// same all-three-oscillators macro it is everywhere else.
#[test]
fn patch_base_is_neutral_and_waveform_is_a_macro() {
    let p = params_from_patch("waveform 0\n").unwrap();
    assert_eq!(p.osc2_level, 0.0, "no inherited second oscillator");
    assert_eq!(p.osc3_level, 0.0);
    assert_eq!(p.detune, 0.0);
    assert_eq!(p.sub, 0.0);
    assert_eq!(p.saturation, 0.0, "no inherited saturation stage");
    assert!(matches!(p.waveform, Waveform::Sine));
    assert!(
        matches!(p.osc2_wave, Waveform::Sine),
        "macro sets all three"
    );
    assert!(matches!(p.osc3_wave, Waveform::Sine));
    // per-osc override after the macro still wins
    let p = params_from_patch("waveform 0\nosc2_wave 2\n").unwrap();
    assert!(matches!(p.osc2_wave, Waveform::Sawtooth));
}

/// Per-track patches: `patch=` gives the track its own channel with a
/// parameter snapshot, and `automate <track>.<param>` targets it.
#[test]
fn per_track_patches_and_dotted_automation() {
    let song = parse_song(
        "bpm 120\n\
             track lead vel=0.9 patch=init\n\
             C5:2\n\
             track pad\n\
             [C3 G3]:4\n\
             automate lead.cutoff\n\
             400 4000:2@exp\n\
             automate cutoff\n\
             2000\n",
    )
    .unwrap();
    // patch track -> channel 1; the bare pad now gets its own
    // private channel too (2) instead of squatting on the panel
    assert_eq!(song.channels.len(), 2, "patch channel + bare-track channel");
    // lead notes carry channel 1, pad notes channel 0
    let lead_on = song.events.iter().any(|e| {
        matches!(
            e.kind,
            EventKind::NoteOn {
                note: 72,
                channel: 1,
                ..
            }
        )
    });
    let pad_on = song.events.iter().any(|e| {
        matches!(
            e.kind,
            EventKind::NoteOn {
                note: 48,
                channel: 2,
                ..
            }
        )
    });
    assert!(lead_on && pad_on);
    // dotted automation tagged to channel 1, plain to channel 0
    let tagged = song.events.iter().any(|e| {
        matches!(
            e.kind,
            EventKind::Param {
                param: Param::Cutoff,
                channel: 1,
                ..
            }
        )
    });
    let global = song.events.iter().any(|e| {
        matches!(
            e.kind,
            EventKind::Param {
                param: Param::Cutoff,
                channel: 0,
                ..
            }
        )
    });
    assert!(tagged && global);
    // unknown track name in dotted automation is an error
    assert!(parse_song("track a\nC4\nautomate ghost.cutoff\n400\n").is_err());
}

/// A guitar track: chords strum, notes pluck, spans become seconds,
/// knobs and track options parse, mistakes name the token.
#[test]
fn guitar_track_parses() {
    use crate::guitar::GtrEvent;
    let song = parse_song(
        "bpm 120\n\
             track g guitar=nylon capo=2 tune=dropd grid=0.25 gtr_pos=0.12 gtr_strum=0.03 vel=0.7\n\
             C:4=d.du.udud.du.udu | G:4 | (3/5:0.5s7:0.5 2/8b2:1r:1)x2\n\
             >20 X:1 [E2 B2 E3]\n\
             automate g.gtr_palm\n0 1:4\n",
    )
    .unwrap();
    let gtr: Vec<(f64, &GtrEvent)> = song
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Guitar { ev, channel, .. } => {
                assert!(*channel >= crate::physical::INSTRUMENT_CHANNEL_BASE);
                Some((e.at(), ev))
            }
            _ => None,
        })
        .collect();
    assert!(gtr.iter().any(|(_, e)| matches!(e, GtrEvent::Strum { .. })));
    assert!(!gtr.iter().any(|(_, e)| matches!(e, GtrEvent::Nop)));
    // the bend's span: 1 beat at 120 bpm = 0.5 s
    assert!(gtr.iter().any(|(_, e)| matches!(e, GtrEvent::Bend { semis, secs, .. }
        if *semis == 2.0 && (*secs - 0.5).abs() < 1e-9)));
    // the slide's event carries half its segment, 0.25 beat at 120 bpm
    // = 0.125 s (the instrument caps it at gtr_slide, 0.12 s)
    assert!(gtr.iter().any(|(_, e)| matches!(e, GtrEvent::Slide { secs, .. }
        if (*secs - 0.125).abs() < 1e-6)));
    // the stop at beat 20 = 10 s
    assert!(gtr.iter().any(|(t, e)| (*t - 10.0).abs() < 1e-9
        && matches!(e, GtrEvent::Damp { s: 255, .. })));
    // sorted: within a beat, damps before frets before plucks
    assert!(song.events.windows(2).all(|w| w[0].time <= w[1].time));
    for (song, want) in [
        ("track g guitar\n7/3\n", "token '7/3'"),
        ("track g guitar\nC:2=d.du.udu\n", "longer than"),
        ("track g guitar=banjo\nC\n", "guitar=banjo"),
        ("track g guitar\n6/0'thumb\n", "no stroke called 'thumb'"),
        ("stroke finger=0.6\n", "needs a name"),
        ("stroke thumb loss=0.2\n", "'loss=0.2' is not finger="),
        ("stroke thumb pos=0.2\nstroke thumb pos=0.3\n", "defined twice"),
        ("track g guitar capo=13\nC\n", "capo=13"),
        ("track g capo=2\nC4\n", "belong to a guitar"),
        ("track g string gtr_pos=0.2\nC4\n", "gtr_pos"),
    ] {
        match parse_song(song) {
            Ok(_) => panic!("{song:?} parsed"),
            Err(e) => assert!(e.contains(want), "{song:?}: {e}"),
        }
    }
}

/// A slack string under a stepped `gtr_action` lane (the report: five
/// strings let down to A1, a 96/s plectrum tremolo, the action stepped
/// 0.2 <-> 1.2 or 0.2 <-> 2.0 at 27 Hz) used to blow up: a raw peak
/// pinned at full scale, then silence for the rest of the song. Each
/// passage stays finite, within 2.5x the peak of the same tremolo with
/// the action held at either end, and still sounds in its last half
/// second.
#[test]
fn stepped_action_on_slack_strings_stays_bounded() {
    let order = [6, 2, 4, 1, 5, 3];
    let render = |lane: &str| -> Vec<f32> {
        let picks: Vec<String> = (0..288).map(|k| format!("{}/0:0.0104167@1.000", order[k % 6])).collect();
        let text = format!(
            "bpm 60\ntail 0.5\n\
                 track g guitar=steel tune=A1,A1+9c,A1-13c,A1+22c,A1-6c,A2+16c gtr_finger=0 gtr_pos=0.08 gtr_human=0.3\n\
                 {}\nautomate g.gtr_action\n{lane}\n",
            picks.join(" ")
        );
        let song = parse_song(&text).unwrap();
        render_offline(&song, 48000.0).map(|(l, r)| l.abs().max(r.abs())).collect()
    };
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |a, &v| a.max(v));
    let rms = |x: &[f32]| (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
    // the last half second of the tremolo (it runs 3 s)
    let end = |x: &[f32]| x[(2.5 * 48000.0) as usize..(3.0 * 48000.0) as usize].to_vec();
    // the references: the same tremolo with the action held at either end
    let held = |a: f64| {
        let x = render(&format!("{a} {a}:3"));
        assert!(x.iter().all(|v| v.is_finite()) && peak(&x) > 0.0);
        (peak(&x), rms(&end(&x)))
    };
    let low = held(0.2);
    for hi in [1.2, 2.0] {
        let high = held(hi);
        let (p0, r0) = (low.0.max(high.0), low.1.min(high.1));
        let x = render(&format!("{{0.2 + {}*(0.5 + 0.5*square(27*s))}}:3@1024", hi - 0.2));
        let (p, r) = (peak(&x), rms(&end(&x)));
        println!("action 0.2 <-> {hi} at 27 Hz: peak {p:.3} (held {p0:.3}), last 0.5 s rms {r:.4} (held {r0:.4})");
        assert!(x.iter().all(|v| v.is_finite()), "0.2 <-> {hi}: not finite");
        assert!(p < 2.5 * p0, "0.2 <-> {hi}: peak {p} against {p0} held");
        assert!(r > 0.3 * r0, "0.2 <-> {hi}: silent at the end (rms {r} against {r0} held)");
    }
}

/// Velocity response and mono mode are voice-level patch lines: the
/// neutral base keeps the original response, a patch sets them, a
/// saved patch carries them, and per-track automation reaches them.
#[test]
fn velocity_and_mono_are_patch_lines() {
    let p = params_from_patch("").unwrap();
    assert_eq!((p.vel_amp, p.vel_filter, p.mono), (0.7, 0.8, false));
    let p = params_from_patch("vel_amp 0.25\nvel_filter 2.5\nmono 1\n").unwrap();
    assert_eq!((p.vel_amp, p.vel_filter, p.mono), (0.25, 2.5, true));
    let back = params_from_patch(&crate::patch::serialize(&p)).unwrap();
    assert_eq!(
        (back.vel_amp, back.vel_filter, back.mono),
        (0.25, 2.5, true)
    );

    let song = parse_song(
        "bpm 120\n\
             track lead\n\
             C4 D4\n\
             automate lead.mono\n\
             1\n\
             automate lead.vel_filter\n\
             2\n",
    )
    .unwrap();
    let lead = song.tracks.iter().find(|(n, _)| n == "lead").unwrap().1;
    for want in [Param::MonoSel, Param::VelFilter] {
        assert!(
            song.events.iter().any(|e| matches!(
                e.kind,
                EventKind::Param { param, channel, .. } if param == want && channel == lead
            )),
            "`automate lead.{}` did not land on the track",
            want.name()
        );
    }
}

/// What a song asks for and does not get is said, with its line and what
/// to write instead. It plays all the same, as it always has.
#[test]
fn typos_do_not_vanish() {
    for (text, line, hint) in [
        ("track a\nC4\nautomate cutoff 500 7000:16\n", 3, "next one"),
        ("track a\nC4\nautomate a.cutoff: 500\n", 3, "next one"),
        ("track a\nC4\nautomate bpm 90\n", 3, "next one"),
        ("track a\nC4\nautomate cutoff {500 + 100 * sine(4)}\n", 3, "next one"),
        ("track kit=909\nC4\n", 1, "track NAME kit=909"),
        ("track a\nC4\nautomate cutoff\n500 600@smooth\n", 4, "600:4@smooth"),
        ("track a\nC4\nautomate bpm\n90 100@exp\n", 4, "100:4@exp"),
        ("section A 0..4 B 4..8\ntrack a\nC4\n", 1, "'B'"),
        ("bpm 90\ntrack a\nC4\nbpm 140\n", 4, "line 1"),
        ("section 1 4..8\ntrack a\nC4\n", 1, "beat 1"),
        ("track a\nC4\ntrack a\nE4\n", 3, "'a' already"),
    ] {
        let song = parse_song(text).unwrap_or_else(|e| panic!("{text:?} no longer plays: {e}"));
        let w = song.warnings.join("\n");
        assert!(w.contains(&format!("line {line}:")) && w.contains(hint), "{text:?}: {w}");
    }
    let quiet = "\u{feff}bpm 90\ntrack a\nC4\nautomate cutoff\n500 600@step 700:4@smooth\n";
    assert_eq!(parse_song(quiet).unwrap().warnings, Vec::<String>::new());
    // (this one never played)
    let e = parse_song("track a\nC4 :2\n").err().unwrap();
    assert!(e.starts_with("line 2:") && e.contains("no note here"), "{e}");
}

/// One wrong byte in a long song, and one can still find it.
#[test]
fn a_byte_that_is_no_text_is_found_by_its_line() {
    let path = std::env::temp_dir().join(format!("patina-byte-{}.song", std::process::id()));
    let says = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        load_song(path.to_str().unwrap()).err().unwrap()
    };
    let after = says(b"bpm 120\ntrack a\nC4 D4 # caf\xe9\nE4\n");
    assert!(after.contains(": line 3: what follows `C4 D4 # caf` is no text"), "{after}");
    let first = says(b"bpm 120\n\xfftrack a\nC4\n");
    assert!(first.contains(": line 2: its beginning is no text"), "{first}");
    std::fs::remove_file(&path).unwrap();
    assert!(load_song(path.to_str().unwrap()).is_err());
}

#[test]
fn parse_errors() {
    assert!(parse_song("track a\nnot_a_note\n").is_err());
    assert!(parse_song("C4\n").is_err()); // notes before any track
    assert!(parse_song("bpm 100\n").is_err()); // no events at all
    assert!(parse_song("bpm 100\nround 8 bars\n").is_ok());
}

/// Drum tracks: `kit=` routes the track to the rhythm section, drum
/// names parse to GM notes, and the whole path — DSL to board to bus —
/// produces audio through the ordinary offline render.
#[test]
fn drum_tracks_trigger_the_rhythm_section() {
    let song = parse_song(
        "bpm 120\n\
             track beat kit=909 len=0.5\n\
             BD CH SD [BD OH]@1 | RS CP BD:1\n",
    )
    .unwrap();
    // Every note event carries the drum channel
    let all_drum = song.events.iter().all(|e| match e.kind {
        EventKind::NoteOn { channel, .. } | EventKind::NoteOff { channel, .. } => {
            channel == crate::drums::DRUM_CHANNEL
        }
        _ => true,
    });
    assert!(all_drum, "kit= tracks must route every note to the board");
    // Drum names outside a kit= track stay errors
    // (a grid is for a kit, and whoever writes one for a synth hears what to write)
    let synth = "synth s\n  out = sine(pitch)\ntrack a synth=s";
    for (track, row) in [("track a", "BD"), ("track a", "BD=x...x..."), (synth, "HH=x.x.")] {
        let why = parse_song(&format!("bpm 120\n{track}\n{row}\n")).err().unwrap();
        assert!(why.contains("this track has no kit") && why.contains("(C2:0.25 R:0.75)x4"), "{row}: {why}");
    }
    // Another kit name is refused, not ignored
    assert!(parse_song("bpm 120\ntrack beat kit=808\nBD\n").is_err());

    let frames: Vec<_> = render_offline(&song, 48000.0).collect();
    let peak = frames
        .iter()
        .fold(0.0f32, |a, &(l, r)| a.max(l.abs()).max(r.abs()));
    assert!(peak > 0.05, "the beat should be audible, peak={peak}");
}

/// Drum knobs are ordinary parameters: unscoped automation lands on
/// the live panel (and every kit's board) like a patch line or a knob.
#[test]
fn drum_params_automate_globally() {
    let song = parse_song(
        "bpm 120\n\
             track beat kit=909\n\
             BD:8\n\
             automate bd_drive\n\
             0.1 0.9:4@lin\n",
    )
    .unwrap();
    let mut vm = VoiceManager::new(48000.0, 4);
    for e in &song.events {
        dispatch(&mut vm, &e.kind);
    }
    assert!(
        (vm.params.bd_drive - 0.9).abs() < 1e-3,
        "bd_drive automation should land on the shared panel, got {}",
        vm.params.bd_drive
    );
}

/// `kit=break` plays its seven drums from a grid, with 1 to 9 as strengths and
/// CC as the crash's other name, beside a 909 that keeps every bit. It has no
/// toms, and a song that wants one is told so.
#[test]
fn a_break_kit_plays_its_own_drums() {
    let song = |tracks: &str| parse_song(&format!("bpm 156\ntail 0.5\n{tracks}")).unwrap();
    let grid = "BD=9.5.....\nSD=....9.2.\nCH=7.4.6...\nOH=......5.\nPH=.......5\nRD=3...3...\nCC=9.......\n";
    let stem = |s: &Song, track: &str| stem_bits(s, channel_of(s, track));
    let alone = song("track a kit=909\nBD SD CH\n");
    let both = song(&format!("track a kit=909\nBD SD CH\ntrack b kit=break\n{grid}"));
    let (a, b) = (stem(&alone, "a"), stem(&both, "a"));
    let n = a.len().min(b.len());
    assert!(a[..n] == b[..n], "the 909 beside a break kit changed");
    assert!(energy_of(&stem_of(&both, "b")) > 1.0, "the break kit is silent");
    for (kit, fine) in [("909", true), ("break", false)] {
        assert_eq!(parse_song(&format!("track a kit={kit}\nLT\n")).is_ok(), fine, "{kit}");
        let duck = format!("track a kit={kit}\nBD\ntrack b duck=0.5 duck_from=a.LT\nC4\n");
        assert_eq!(parse_song(&duck).is_ok(), fine, "{kit}");
    }
    assert!(parse_song("track a kit=break\nRD CC\ntrack b duck=0.5 duck_from=a.RD\nC4\n").is_ok());
}

/// `kit=909-first` is Patina's first 909, on a board of its own beside any
/// other kit. It has no pedal, and the engine's next song is rid of it.
#[test]
fn the_first_909_plays_where_a_track_asks_for_it() {
    let text = |a: &str, b: &str| {
        format!("bpm 120\ntail 0.5\ntrack a kit={a}\nBD SD CP OH\ntrack b kit={b}\nSD CH BD CP\n")
    };
    let stems = |a: &str, b: &str| {
        let song = parse_song(&text(a, b)).unwrap();
        ["a", "b"].map(|track| stem_bits(&song, channel_of(&song, track)))
    };
    let [a, b] = stems("909", "909");
    let [first, beside] = stems("909-first", "909");
    assert!(first != a && beside == b);
    let [beside, first] = stems("909", "909-first");
    assert!(first != b && beside == a);
    assert!(parse_song("track a kit=909-first\nBD PH\n").is_err());

    let play = |songs: &[String]| -> Vec<(u32, u32)> {
        let mut vm = VoiceManager::new(48000.0, 4);
        let mut players: Vec<Player> = songs.iter().map(|s| Player::new(&mut vm, parse_song(s).unwrap())).collect();
        let mut player = players.pop().unwrap();
        let frames = (0..((LEAD_IN_S + 2.0) * 48000.0) as usize).map(|_| {
            player.step(&mut vm);
            vm.render_next()
        });
        frames.map(|(l, r)| (l.to_bits(), r.to_bits())).collect()
    };
    let (old, new) = (text("909-first", "909-first"), text("909", "909"));
    assert!(play(&[old.clone()]) != play(&[new.clone()]));
    assert!(play(&[old, new.clone()]) == play(&[new]), "the first 909 stayed for the next song");
}

/// `kit=909-first-kick` is today's 909 but for the kick, which is the first
/// 909's to the bit, and the engine's next song is rid of it.
#[test]
fn the_first_kick_plays_alone_where_a_track_asks_for_it() {
    let stem = |kit: &str, hits: &str| {
        let song = parse_song(&format!("bpm 120\ntail 0.5\ntrack a kit={kit}\n{hits}\n")).unwrap();
        stem_bits(&song, channel_of(&song, "a"))
    };
    let kicks = "BD BD@0.4 BD";
    assert!(stem("909-first-kick", kicks) == stem("909-first", kicks));
    assert!(stem("909-first-kick", kicks) != stem("909", kicks));
    let rest = "SD CP CH OH PH RS LT CR RD";
    assert!(stem("909-first-kick", rest) == stem("909", rest));

    let song = |kit: &str| parse_song(&format!("track a kit={kit}\nBD BD\n")).unwrap();
    let mut vm = VoiceManager::new(48000.0, 4);
    drop(Player::new(&mut vm, song("909-first-kick")));
    let mut used = Player::new(&mut vm, song("909"));
    let mut fresh_vm = VoiceManager::new(48000.0, 4);
    let mut fresh = Player::new(&mut fresh_vm, song("909"));
    for _ in 0..48000 {
        used.step(&mut vm);
        fresh.step(&mut fresh_vm);
        assert!(vm.render_next() == fresh_vm.render_next(), "the first kick stayed for the next song");
    }
}

/// The bank's kits put the drums on the keys. A track with one as its patch
/// would play the synth behind it, so the error names the kit to write.
#[test]
fn a_kit_from_the_bank_on_a_track_names_its_kit() {
    for (file, kit) in
        [("909-kit", "909"), ("hard-909-kit", "909"), ("break-kit", "break"), ("dusty-break-kit", "break")]
    {
        let said = parse_song(&format!("track a patch={file}\nC1\n")).err().expect(file);
        assert!(said.ends_with(&format!("kit={kit}")), "{file}: {said}");
    }
}

/// `kit=909` is a 909 even where the panel, or a patch, left the switch on
/// BREAK: on the panel's own board and on one built for the song.
#[test]
fn a_909_track_is_a_909_whatever_the_panel_says() {
    let play = |panel: f32, song: &str| -> Vec<(u32, u32)> {
        let mut vm = VoiceManager::new(48000.0, 4);
        Param::DrumKit.apply(&mut vm, panel);
        let mut player = Player::new(&mut vm, parse_song(song).unwrap());
        // a live song's lead-in, and then a second of it
        let frames = (0..((LEAD_IN_S + 1.0) * 48000.0) as usize).map(|_| {
            player.step(&mut vm);
            vm.render_next()
        });
        frames.map(|(l, r)| (l.to_bits(), r.to_bits())).collect()
    };
    for song in ["track a kit=909\nBD SD CH\n", "track a kit=909\nBD SD CH\ntrack b kit=909\nSD BD OH\n"] {
        let fresh = play(0.0, song);
        assert!(fresh.iter().any(|x| f32::from_bits(x.0).abs() > 0.01), "silent: {song}");
        assert!(fresh == play(1.0, song), "the panel's kit played: {song}");
    }
}

/// Kick glide controls (`bd_sweep_time`, `bd_sweep_curve`) automate both
/// globally and scoped per kit track without leaking across boards.
#[test]
fn kick_sweep_glide_automates_globally_and_per_kit() {
    let song = parse_song(
        "bpm 120
             tail 0.6
             track stock kit=909
             BD:4
             track glide kit=909
             BD:4
             automate glide.bd_sweep
0.72
             automate glide.bd_sweep_time
0.18
             automate glide.bd_sweep_curve
0.25
             automate glide.bd_attack
0.0
             automate glide.bd_drive
0.0
",
    )
    .unwrap();
    let mut vm = VoiceManager::new(48000.0, 4);
    register_channels(&mut vm, &song);
    for e in &song.events {
        dispatch(&mut vm, &e.kind);
    }
    // Scoped automation on board 1 must not move board 0's panel.
    assert_eq!(vm.params.bd_sweep_time, 0.0);
    assert_eq!(vm.params.bd_sweep_curve, 0.0);
    // Board 1's stem must actually differ from board 0's stock kick.
    let stock_stem = stem_bits(&song, channel_of(&song, "stock"));
    let glide_stem = stem_bits(&song, channel_of(&song, "glide"));
    assert_ne!(stock_stem, glide_stem);

    // Unscoped automation lands on the shared panel.
    let global = parse_song(
        "bpm 120
             track beat kit=909
             BD:4
             automate bd_sweep_time
0.22
             automate bd_sweep_curve
-0.3
",
    )
    .unwrap();
    let mut vm2 = VoiceManager::new(48000.0, 4);
    for e in &global.events {
        dispatch(&mut vm2, &e.kind);
    }
    assert!((vm2.params.bd_sweep_time - 0.22).abs() < 1e-4);
    assert!((vm2.params.bd_sweep_curve - (-0.3)).abs() < 1e-4);
}


/// One stem's samples, bit for bit: `channel` soloed through the
/// full engine.
fn stem_bits(song: &Song, channel: u16) -> Vec<(u32, u32)> {
    render_offline_solo(song, 48000.0, Some(channel))
        .map(|(l, r)| (l.to_bits(), r.to_bits()))
        .collect()
}

fn channel_of(song: &Song, track: &str) -> u16 {
    song.tracks.iter().find(|(t, _)| t == track).unwrap().1
}

fn stem_of(song: &Song, track: &str) -> Vec<(f32, f32)> {
    render_offline_solo(song, 48000.0, Some(channel_of(song, track))).collect()
}

fn energy_of(x: &[(f32, f32)]) -> f64 {
    x.iter().map(|&(l, r)| (l * l + r * r) as f64).sum()
}

/// Additive tracks: the harmonic voice and a `partials` table of the
/// song's own, knobs on the track line and automated per track. A
/// held note sits within 3 dB of a synth note at the same velocity.
#[test]
fn additive_tracks_parse_and_sound() {
    let song = parse_song(
        "automate reverb_wet\n0\ntail 0.1\n\
             partials organ 1 2:0.5 3:0.3:-0.5 4.2:0.2:0.5\n\
             track synth vel=1\nC3:4\n\
             track pad additive vel=1 attack=0.01 add_partials=128\nC3:4\n\
             track org additive=organ add_tilt=0 add_width=0.5\n[C3 G3]:4\n\
             automate pad.add_comb_depth\n0.8\n\
             automate pad.add_comb_phase\n0 30:4\n",
    )
    .unwrap();
    let rms = |t: &str| {
        let x = stem_of(&song, t);
        let seg = &x[24000..72000];
        10.0 * (energy_of(seg) / (2.0 * seg.len() as f64)).log10()
    };
    let (synth, pad) = (rms("synth"), rms("pad"));
    assert!((pad - synth).abs() < 3.0, "pad {pad:.1} dB vs synth {synth:.1} dB");
    assert!(rms("org") > synth - 10.0);
    // the organ table's 4.2 partial sounds on the right of C3
    let org: Vec<f32> = stem_of(&song, "org").iter().map(|s| s.1).collect();
    let c3 = crate::tuning::equal_hz(48.0, 440.0);
    let f = crate::physical::tests::measure_hz(&org, 48000.0, 4.2 * c3, 0.3, 1.2);
    assert!((f / (4.2 * c3) - 1.0).abs() < 1e-4, "{f}");
    for bad in [
        "track s string add_tilt=1\nC4\n",
        "track a additive str_decay=1\nC4\n",
        "track a additive=nope\nC4\n",
        "track d kit=909\nBD\ntrack a additive excite=d\nC4\n",
        "track a additive excite_gain=2\nC4\n",
        "partials x 1:2:3\n",
        "partials x\n",
        "partials x 1\npartials x 2\n",
        "track a additive\nC4\nautomate a.str_decay\n0\n",
        "track a additive modal=bell\nC4\n",
    ] {
        assert!(parse_song(bad).is_err(), "accepted: {bad:?}");
    }
}

/// A growl stands beside a synth, knows how long its notes are and what the
/// tempo is, and its letters are grl_path and grl_walk at the note's beat, in
/// phrases too; a word the track line doesn't have joins the others.
#[test]
fn growl_tracks_parse_and_sound() {
    let song = parse_song(
        "automate reverb_wet\n0\ntail 0.1\ntrack synth vel=1\nC2:4\n\
         track beast growl vel=1 attack=0.01\nC2:4\n",
    )
    .unwrap();
    let rms = |t: &str| {
        let x = stem_of(&song, t);
        10.0 * (energy_of(&x[24000..72000]) / 96000.0).log10()
    };
    let (synth, beast) = (rms("synth"), rms("beast"));
    println!("a growl at {beast:.1} dB beside a synth at {synth:.1} dB");
    assert!((beast - synth).abs() < 3.0, "growl {beast:.1} dB vs synth {synth:.1} dB");

    let lanes = "bpm 90\ntrack beast growl=roar,wow,mia\nR:1 E1:2@0.5 G1:1 [E1 B1]:1>-12 E1\n\
                 automate beast.grl_path\n>1 1 >3 2 >4 3 >5 2\nautomate beast.grl_walk\n>1 0 >3 3 >4 -2.5 >5 0\n";
    let lanes = parse_song(lanes).unwrap();
    let written = parse_song(
        "bpm 90\nphrase p\nE1:2@0.5=roar G1:1=wow*3 [E1 B1]:1>-12=mia*-2.5 E1=wow\n\
         track beast growl\nR:1 p\n",
    )
    .unwrap();
    // (only the order within a beat differs)
    let sorted = |song: &Song| {
        let mut all: Vec<String> = song.events.iter().map(|e| format!("{e:?}")).collect();
        all.sort();
        all
    };
    assert_eq!(sorted(&written), sorted(&lanes));
    assert_eq!(written.instruments, lanes.instruments);
    let lengths = written.events.iter().filter(|e| matches!(e.kind, EventKind::Length { .. })).count();
    assert_eq!(lengths, 5);

    for (song, said) in [
        ("track a growl\nC2=rawr!", "line 2: token 'C2=rawr!': 'rawr!': a growl walks by"),
        ("track a growl\nC2=roar*fast", "line 2: token 'C2=roar*fast': '*fast' is not"),
        ("track a growl\nC2=roar*99", "line 2: token 'C2=roar*99': '*99' is not"),
        ("track a growl\nR:2=roar", "line 2: token 'R:2=roar': a rest has nothing"),
        ("track a growl=grr\nC2", "line 1: growl=grr: 'grr': a growl walks by"),
        ("track a string grl_open=1\nC2", "line 1: grl_open= belongs to a growl track"),
    ] {
        let e = parse_song(song).err().unwrap_or_else(|| panic!("{song:?} was accepted"));
        assert!(e.starts_with(said), "{song:?}: {e}");
    }
    for bad in ["track a growl additive\nC2\n", "track d kit=909\nBD\ntrack a growl excite=d\nC2\n"] {
        assert!(parse_song(bad).is_err(), "accepted: {bad:?}");
    }
}

/// String and modal tracks, a `modes` body of the song's own and an
/// excited body: each plays on its own instrument channel and sounds
/// in its own stem.
#[test]
fn instrument_tracks_parse_and_sound() {
    let song = parse_song(
        "automate reverb_wet\n0\ntail 0.5\n\
             modes chime 1 2.76:2 5.4:1:0.5\n\
             track drums kit=909\nBD SD BD SD\n\
             track wire string str_decay=6 str_stiff=0.0004\nA2:2 E3:2\n\
             track bell modal=bell modal_bright=0.3\nC4:4\n\
             track chime modal=chime\nG5:4\n\
             track plate modal=plate excite=drums excite_gain=2\nC3:4\n",
    )
    .unwrap();
    assert!(song.warnings.is_empty(), "{:?}", song.warnings);
    assert_eq!(song.instruments.len(), 4);
    assert_eq!(song.instruments[3].excite, Some(channel_of(&song, "drums")));
    for (i, name) in ["wire", "bell", "chime", "plate"].iter().enumerate() {
        assert_eq!(
            channel_of(&song, name),
            crate::physical::INSTRUMENT_CHANNEL_BASE + i as u16
        );
        let e = energy_of(&stem_of(&song, name));
        assert!(e > 1.0, "{name} is silent: {e}");
    }
}

#[test]
fn instrument_options_are_checked() {
    let bad = [
        "track a modal=nonsense\nC4\n",
        "track a modal=bell str_decay=2\nC4\n",
        "track a string modal_damp=2\nC4\n",
        "track a str_decay=2\nC4\n",
        "track a string string\nC4\n",
        "track a string=pick\nC4\n",
        "track a string kit=909\nBD\n",
        "track a string excite=nobody\nC4\n",
        "track a string excite=a\nC4\n",
        "track a excite=b\nC4\ntrack b\nC4\n",
        "track a string fm_from=a\nC4\n",
        "track a modal=bell\nC4\nautomate a.str_decay\n2\n",
        "modes bar 1 2\n",
        "modes w 1 2\nmodes w 1 3\n",
        "modes w\n",
        "modes w 1:0\n",
    ];
    for text in bad {
        assert!(parse_song(text).is_err(), "accepted: {text:?}");
    }
    // unscoped, an instrument knob turns every instrument that has it
    assert!(parse_song("track a string\nC4\nautomate str_decay\n2 8:4\n").is_ok());
    assert!(parse_song("track a modal=glass\nC4\nautomate a.modal_decay\n1 0.2:4\n").is_ok());
    // an excited body that plays no notes never opens: a warning
    let quiet = parse_song("track d kit=909\nBD\ntrack p modal=plate excite=d\nR:4\n").unwrap();
    assert!(quiet.warnings.iter().any(|w| w.contains("plays no notes")), "{:?}", quiet.warnings);
}

/// An excited body hears its source's own output, before the source's
/// strip: a source at gain=0 is silent in the mix yet still rings the
/// body, and the body is silent where its notes do not hold it open.
#[test]
fn an_excite_track_drives_the_body_while_its_notes_hold() {
    let take = |notes: &str| {
        parse_song(&format!(
            "automate reverb_wet\n0\ntail 0.2\n\
                 track src gain=0 vel=1\nC3:8\n\
                 track body modal=string excite=src\n{notes}\n"
        ))
        .unwrap()
    };
    let held = take("C3:8");
    assert!(energy_of(&stem_of(&held, "src")) < 1e-12);
    let e_held = energy_of(&stem_of(&held, "body"));
    assert!(e_held > 1.0, "{e_held}");
    // held for the first half only: the second half rings down from
    // the release, far below the first
    let half = take("C3:4 R:4");
    let x = stem_of(&half, "body");
    let n = x.len();
    let (a, b) = (energy_of(&x[..n / 3]), energy_of(&x[2 * n / 3..]));
    assert!(b < 1e-3 * a, "kept ringing with the gate shut: {a} then {b}");
}

/// A body excited by a bus hears it, unless it is on that bus itself.
#[test]
fn a_bus_excites_a_body_that_is_not_on_it() {
    let take = |excite: &str, on: &str| {
        parse_song(&format!(
            "automate reverb_wet\n0\ntail 0.2\n\
                 track src vel=1\nC3:8\n\
                 track body modal=string excite={excite}\nC3:8\n\
                 bus group tracks={on}\nbus mix gain=1\n"
        ))
        .unwrap()
    };
    let song = take("group", "src");
    assert!(song.warnings.is_empty(), "{:?}", song.warnings);
    let e = energy_of(&stem_of(&song, "body"));
    assert!(e > 1.0, "the bus does not reach the body: {e}");
    for (excite, on) in [("group", "src,body"), ("mix", "src")] {
        let song = take(excite, on);
        assert!(song.warnings.iter().any(|w| w.contains("cannot excite itself")), "{:?}", song.warnings);
        let e = energy_of(&stem_of(&song, "body"));
        assert!(e < 1e-12, "excite={excite}: it rings itself: {e}");
    }
}

/// Two bodies, each excited by the bus the other one is on, and a kick to set
/// them off: a loop. It howls while its notes hold both bodies open, stays
/// under the ceiling every instrument has, and dies away once they are over.
#[test]
fn two_bodies_that_excite_each_other_stay_bounded() {
    let song = parse_song(
        "bpm 120\nautomate reverb_wet\n0\ntail 6\n\
             track kick kit=909\nBD\n\
             track a modal=plate excite=two\nC3:4\n\
             track b string excite=one\nC3:4\n\
             bus one tracks=a,kick\nbus two tracks=b\n",
    )
    .unwrap();
    assert!(song.warnings.len() == 1 && song.warnings[0].contains("in a circle"), "{:?}", song.warnings);
    let x = stem_of(&song, "a");
    assert!(x.iter().all(|s| s.0.is_finite() && s.1.is_finite()));
    // (the ceiling, 16 times a note's level, is 5.6 at the default volume)
    let peak = x.iter().fold(0.0f32, |p, s| p.max(s.0.abs()).max(s.1.abs()));
    assert!(peak < 8.0, "it runs away: {peak}");
    // two seconds of notes, six of tail
    let n = x.len();
    assert!(n > 7 * 48_000, "{n}");
    let (held, over) = (energy_of(&x[..n / 4]), energy_of(&x[3 * n / 4..]));
    assert!(held > 1e-3, "nothing goes around: {held}");
    assert!(over < 1e-3 * held, "it goes on without its notes: {held}, then {over}");
}

/// Bodies that excite each other in a circle are told so, once and by name. A
/// chain that doesn't close is no circle, nor is the bus a body is on itself.
#[test]
fn a_circle_of_bodies_is_told_so() {
    let told = |lines: &str| -> Vec<String> {
        let song = parse_song(&format!("bpm 120\ntrack kick kit=909\nBD\n{lines}")).unwrap();
        song.warnings.into_iter().filter(|w| w.contains("in a circle")).collect()
    };
    let (a, b, c) = ("track a modal=plate", "track b string", "track c modal=bell");
    for (lines, names) in [
        (format!("{a} excite=b\nC3:4\n{b} excite=a\nC3:4\n"), "'a' and 'b' excite"),
        (
            format!("{a} excite=two\nC3:4\n{b} excite=one\nC3:4\nbus one tracks=a,kick\nbus two tracks=b\n"),
            "'a' and 'b' excite",
        ),
        (format!("{a} excite=b\nC3:4\n{b} excite=c\nC3:4\n{c} excite=a\nC3:4\n"), "'a' and 'b' and 'c' excite"),
        // (c only listens)
        (format!("{a} excite=b\nC3:4\n{b} excite=a\nC3:4\n{c} excite=a\nC3:4\n"), "'a' and 'b' excite"),
    ] {
        let told = told(&lines);
        assert!(told.len() == 1 && told[0].starts_with(names), "{lines}{told:?}");
    }
    for lines in [
        format!("{a} excite=b\nC3:4\n{b} excite=kick\nC3:4\n"),
        format!("{a} excite=one\nC3:4\n{b} excite=a\nC3:4\nbus one tracks=a,b\n"),
    ] {
        assert!(told(&lines).is_empty(), "{lines}{:?}", told(&lines));
    }
}

fn tunes_of(song: &Song) -> Vec<(u8, f32)> {
    song.events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Tune { note, cents, .. } => Some((note, cents)),
            _ => None,
        })
        .collect()
}

/// Every note-on's key and the frequency it plays (its tune, if any).
fn played(song: &Song) -> Vec<(u8, f64)> {
    let mut pending = std::collections::HashMap::new();
    let mut out = Vec::new();
    for e in &song.events {
        match e.kind {
            EventKind::Tune {
                note,
                channel,
                cents,
            } => {
                pending.insert((channel, note), cents);
            }
            EventKind::NoteOn { note, channel, .. } => {
                let cents = pending.remove(&(channel, note)).unwrap_or(0.0) as f64;
                out.push((note, crate::tuning::equal_hz(note as f64, 440.0) * (cents / 1200.0).exp2()));
            }
            _ => {}
        }
    }
    out
}

fn pitch_of_stem(song: &Song, track: &str, guess: f64) -> f64 {
    let x: Vec<f32> = stem_of(song, track).iter().map(|&(l, _)| l).collect();
    crate::physical::tests::measure_hz(&x, 48000.0, guess, 0.3, 1.2)
}

fn cents_off(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

/// `A3+13.7c` and `233.5hz` play exactly that pitch: the parser sends
/// the key and its cents, and a string tuned by them sounds there.
#[test]
fn cents_and_hz_notes_play_exact_pitches() {
    let head = "automate reverb_wet\n0\ntail 0.1\ntrack s string str_decay=8\n";
    let song = parse_song(&format!("{head}A3+13.7c:4\n")).unwrap();
    assert_eq!(tunes_of(&song), vec![(57, 13.7)]);
    let want = 220.0 * (13.7f64 / 1200.0).exp2();
    let got = pitch_of_stem(&song, "s", want);
    assert!(cents_off(got, want).abs() < 0.05, "{got} vs {want}");

    let song = parse_song(&format!("{head}233.5hz:4\n")).unwrap();
    let (key, cents) = tunes_of(&song)[0];
    assert_eq!(key, 58);
    let exact = 1200.0 * (233.5 / crate::tuning::equal_hz(58.0, 440.0)).log2();
    assert!((cents as f64 - exact).abs() < 1e-4, "{cents} vs {exact}");
    let got = pitch_of_stem(&song, "s", 233.5);
    assert!(cents_off(got, 233.5).abs() < 0.05, "{got}");

    // a synth card moves by the cents too (its analog tracking error
    // is the same at both pitches, so the interval is exact)
    let synth = |note: &str| {
        parse_song(&format!(
            "automate reverb_wet\n0\ntail 0.1\ntrack s patch=deepsine\n{note}:4\n"
        ))
        .unwrap()
    };
    let a = pitch_of_stem(&synth("C4"), "s", 261.6);
    let b = pitch_of_stem(&synth("C4+35c"), "s", 261.6 * (35f64 / 1200.0).exp2());
    assert!((cents_off(b, a) - 35.0).abs() < 0.2, "{a} -> {b}: {}", cents_off(b, a));
    // drum hits have no pitch
    assert!(parse_song("track d kit=909\nBD+10c\n").is_err());
    // a token ending in a wide character is an error, not a panic
    for bad in ["C\u{266F}4", "A4\u{266F}", "C4+3\u{00E7}", "\u{00E9}hz"] {
        assert!(parse_song(&format!("track s\n{bad}\n")).is_err(), "{bad}");
    }
    assert!(parse_song("track d kit=909 tuning=just\nBD\n").is_err());
}

/// A tuning table retunes the track's keys: just intonation on D puts
/// F#4 at 5/4 over D4; edo19 runs a 19-step octave up the keyboard,
/// each tuned note on a key of its own; 12-TET songs carry no tunes.
#[test]
fn tuning_tables_retune_their_tracks() {
    let song = parse_song(
        "automate reverb_wet\n0\ntail 0.1\ntuning dj just root=D4\n\
             track s string tuning=dj str_decay=8\nF#4:4\n",
    )
    .unwrap();
    let want = crate::tuning::equal_hz(62.0, 440.0) * 1.25;
    let got = pitch_of_stem(&song, "s", want);
    assert!(cents_off(got, want).abs() < 0.05, "{got} vs {want}");

    let song = parse_song("track s tuning=edo19\n[C4 C#4 D4 D#4]:2 [C4 C#4]\n").unwrap();
    assert_keys_alternate(&song);
    let p = played(&song);
    let step = 1200.0 / 19.0;
    let c4 = crate::tuning::equal_hz(60.0, 440.0);
    for (i, &(key, hz)) in p.iter().take(4).enumerate() {
        let want = c4 * (i as f64 * step / 1200.0).exp2();
        assert!(cents_off(hz, want).abs() < 1e-3, "step {i}: key {key} {hz} Hz");
    }
    let keys: std::collections::HashSet<u8> = p.iter().take(4).map(|t| t.0).collect();
    assert_eq!(keys.len(), 4, "{p:?}");
    // two pitches near one key take two keys, and once the chord lets
    // go the nearest key is free again
    let c4_30 = c4 * (30.0f64 / 1200.0).exp2();
    let song = parse_song("track s\n[C4 C4+30c]:2 C4+30c\n").unwrap();
    let p = played(&song);
    assert_eq!(p[0], (60, c4));
    assert_ne!(p[1].0, 60);
    assert!(cents_off(p[1].1, c4_30).abs() < 1e-3);
    assert_eq!(p[2].0, 60);
    assert!(cents_off(p[2].1, c4_30).abs() < 1e-3);
    assert_keys_alternate(&song);
    // a plain C4 under a held C4+30c moves to another key, in tune
    let song = parse_song("track s\n[C4+30c C4]:2\n").unwrap();
    let p = played(&song);
    assert_ne!(p[0].0, p[1].0);
    assert!(cents_off(p[0].1, c4_30).abs() < 1e-3);
    assert!(cents_off(p[1].1, c4).abs() < 1e-3, "{p:?}");
    assert_keys_alternate(&song);
    // ... but not under another track's, and a pitch on its own key
    // (12tet named outright) sends no tune
    let song = parse_song("track s\nC4+30c:4\ntrack s2 tuning=12tet\nC4\n").unwrap();
    assert_eq!(tunes_of(&song).len(), 1);
    // plain 12-TET: no tune events at all
    let plain = parse_song("track s\n[C4 E4 G4]:2 A4\ntrack t string\nC2\n").unwrap();
    assert!(tunes_of(&plain).is_empty());
    // tuning lines are checked
    for bad in [
        "tuning just\ntrack s\nC4\n",
        "tuning x\n",
        "tuning x wobble\n",
        "tuning x just\ntuning x edo19\n",
        "track s tuning=nope\nC4\n",
        "track k kit=909 tuning=just\nBD\n",
    ] {
        assert!(parse_song(bad).is_err(), "accepted: {bad:?}");
    }
    // slice picks are not pitches
    let slices = "track k kit=909\nBD BD BD BD\nbounce b from 0..4 tracks=k\n\
                      track m sample=@b slice=4 TUNE\n>4 0\n";
    assert!(parse_song(&slices.replace("TUNE", "")).is_ok());
    let e = parse_song(&slices.replace("TUNE", "tuning=just")).err().unwrap_or_default();
    assert!(e.contains("slice picks"), "{e}");
}

/// A string track sounds its note's pitch through the whole engine.
#[test]
fn a_string_track_plays_in_tune() {
    let song = parse_song(
        "automate reverb_wet\n0\ntail 0.1\ntrack s string str_decay=8\nA3:4\n",
    )
    .unwrap();
    let x: Vec<f32> = stem_of(&song, "s").iter().map(|&(l, _)| l).collect();
    let hz = crate::physical::tests::measure_hz(&x, 48000.0, 220.0, 0.3, 1.2);
    assert!((1200.0 * (hz / 220.0).log2()).abs() < 0.1, "{hz}");
}

/// Every `kit=909` track is a 909 board of its own: the first on the
/// drum channel, the next on the kit block. A track's drum knob
/// automation, pan and level reach its own board and strip and no
/// other: track b's hat tuning leaves track a's stem bit-identical,
/// while unscoped automation still turns every board.
#[test]
fn each_kit_track_owns_its_board_and_strip() {
    let song = |a_tune: f32, b_tune: f32, b_gain: f32, unscoped: Option<f32>| {
        let mut text = format!(
            "bpm 120\ntail 0.5\n\
                 track a kit=909 len=0.25 pan=-0.8\nR (CH CH OH CH)x4\n\
                 track b kit=909 len=0.25 pan=0.8 gain={b_gain}\nR (CH CH OH CH)x4\n\
                 automate a.hh_tune\n{a_tune}\n\
                 automate b.hh_tune\n{b_tune}\n"
        );
        if let Some(v) = unscoped {
            text += &format!("automate hh_tune\n{v}\n");
        }
        parse_song(&text).unwrap()
    };
    let base = song(0.2, 0.2, 1.0, None);
    let (a, b) = (channel_of(&base, "a"), channel_of(&base, "b"));
    assert_eq!(a, crate::drums::DRUM_CHANNEL, "the first kit plays board 0");
    assert_eq!(
        b,
        crate::drums::kit_channel(1),
        "the second kit has a board of its own"
    );
    // Each track's notes and knob lane carry its own channel
    for e in &base.events {
        match e.kind {
            EventKind::Param {
                param: Param::HhTune,
                channel,
                ..
            } => {
                assert!(channel == a || channel == b)
            }
            EventKind::NoteOn { channel, .. } => assert!(channel == a || channel == b),
            _ => {}
        }
    }
    let retuned_b = song(0.2, 0.9, 1.0, None);
    let retuned_a = song(0.9, 0.2, 1.0, None);
    assert!(
        stem_bits(&base, a) == stem_bits(&retuned_b, a),
        "b.hh_tune reached track a's board"
    );
    assert!(
        stem_bits(&base, b) != stem_bits(&retuned_b, b),
        "b.hh_tune did not retune track b"
    );
    assert!(
        stem_bits(&base, a) != stem_bits(&retuned_a, a),
        "a.hh_tune did not retune track a"
    );
    assert!(
        stem_bits(&base, b) == stem_bits(&retuned_a, b),
        "a.hh_tune reached track b's board"
    );
    // Two kits tuned apart render a different mix than the swap
    let mix = |s: &Song| -> Vec<(u32, u32)> {
        render_offline(s, 48000.0)
            .map(|(l, r)| (l.to_bits(), r.to_bits()))
            .collect()
    };
    assert!(mix(&retuned_a) != mix(&retuned_b));
    // Unscoped hh_tune turns both boards (it lands after the scoped
    // lanes at beat 0, so both stems move)
    let global = song(0.2, 0.2, 1.0, Some(0.9));
    assert!(stem_bits(&base, a) != stem_bits(&global, a));
    assert!(stem_bits(&base, b) != stem_bits(&global, b));
    // Pan and level are the track's own: a sits left, b right, and
    // b's gain=0 silences b alone
    let balance = |bits: &[(u32, u32)]| {
        bits.iter().fold((0.0f64, 0.0f64), |(l, r), &(x, y)| {
            let (x, y) = (f32::from_bits(x) as f64, f32::from_bits(y) as f64);
            (l + x * x, r + y * y)
        })
    };
    let (al, ar) = balance(&stem_bits(&base, a));
    let (bl, br) = balance(&stem_bits(&base, b));
    assert!(al > 4.0 * ar, "track a should sit left: L {al} R {ar}");
    assert!(br > 4.0 * bl, "track b should sit right: L {bl} R {br}");
    let muted = song(0.2, 0.2, 0.0, None);
    let (ml, mr) = balance(&stem_bits(&muted, b));
    assert!(
        ml + mr < (bl + br) * 1e-4,
        "gain=0 must silence track b: {}",
        ml + mr
    );
    assert!(
        stem_bits(&muted, a) == stem_bits(&base, a),
        "b's gain reached track a"
    );
}

/// Board 0 is the live panel's board: a knob addressed to the first
/// kit shows on the panel, one addressed to a later kit does not, and
/// an unaddressed knob moves the panel and every board.
#[test]
fn kit_knobs_reach_the_panel_only_from_board_zero() {
    let mut vm = VoiceManager::new(48000.0, 4);
    let second = crate::drums::kit_channel(1);
    vm.add_kit(second);
    vm.set_channel_param(second, Param::BdTune, 0.9);
    assert_eq!(
        vm.params.bd_tune, 0.35,
        "a later kit's knob moved the panel"
    );
    vm.set_channel_param(crate::drums::DRUM_CHANNEL, Param::BdTune, 0.7);
    assert_eq!(vm.params.bd_tune, 0.7);
    Param::BdTune.apply(&mut vm, 0.1);
    assert_eq!(vm.params.bd_tune, 0.1);
    assert_eq!(vm.kit_boards(), 2);
}

/// A one-kit song is the old single shared board: its kit plays board
/// 0 on the drum channel, no further board is built, and the render is
/// bit-identical to sending all its drum-knob automation unscoped (on
/// the shared board, scoped and unscoped were the same knob).
#[test]
fn a_one_kit_song_renders_as_the_one_shared_board() {
    let text = "bpm 118\ntail 1\n\
             track bass len=0.5 duck=0.6\n(C2 C2 Eb2 G2)x4\n\
             track beat kit=909 len=0.25 gain=0.8 pan=0.3 reverb_send=0.35 echo_send=0.2 comp=-18\n\
             (BD CH CH CH SD CH [CH BD] OH RS CH CH CP SD CH OH CH)x2\n\
             automate beat.bd_tune\n0.2 0.8:8@lin\n\
             automate beat.oh_decay\n0.3 0.9:8@smooth\n\
             automate beat.pan\n0.3 -0.3:8@lin\n\
             automate dr_drive\n0.0 0.6:8@lin\n";
    let song = parse_song(text).unwrap();
    assert_eq!(channel_of(&song, "beat"), crate::drums::DRUM_CHANNEL);
    let mut vm = VoiceManager::new(48000.0, 8);
    register_channels(&mut vm, &song);
    assert_eq!(vm.kit_boards(), 1, "a one-kit song built a second board");
    let unscoped = parse_song(
        &text
            .replace("automate beat.bd_tune", "automate bd_tune")
            .replace("automate beat.oh_decay", "automate oh_decay"),
    )
    .unwrap();
    let mix = |s: &Song| -> Vec<(u32, u32)> {
        render_offline(s, 48000.0)
            .map(|(l, r)| (l.to_bits(), r.to_bits()))
            .collect()
    };
    let scoped = mix(&song);
    assert!(scoped.iter().any(|&(l, _)| f32::from_bits(l).abs() > 1e-3));
    assert!(
        scoped == mix(&unscoped),
        "the one kit no longer sounds like the shared board"
    );
}

/// What the old shared board did, `kit=<track>` still does: a sharing
/// track's strip options land on the one shared strip (wherever they
/// are written, the render is the same), and a closed hat on one track
/// chokes the open hat ringing on the other. On separate boards the
/// open hat rings on through the closed hit.
#[test]
fn a_shared_board_keeps_the_strip_and_the_hat_choke() {
    let mix = |text: &str| -> Vec<(u32, u32)> {
        render_offline(&parse_song(text).unwrap(), 48000.0)
            .map(|(l, r)| (l.to_bits(), r.to_bits()))
            .collect()
    };
    let on_second = mix("bpm 120\ntail 0.5\ntrack a kit=909\nBD R\n\
                             track b kit=a reverb_send=0.3 pan=0.4\nR SD\n");
    let on_first = mix(
        "bpm 120\ntail 0.5\ntrack a kit=909 reverb_send=0.3 pan=0.4\nBD R\n\
             track b kit=a\nR SD\n",
    );
    assert!(
        on_second == on_first,
        "a sharing track's strip options missed the shared strip"
    );
    // A long open hat at 0 on one track, a short closed hat at 0.1 s
    // on another, the reverb dry: 0.2-0.5 s holds whatever the open
    // hat still rings
    let tail = |second: &str| {
        let song = parse_song(&format!(
            "bpm 120\ntail 0.5\nautomate reverb_wet\n0\nautomate oh_decay\n1\n\
                 automate ch_decay\n0\ntrack open kit=909\nOH:2\n\
                 track closed {second}\nR:0.2 CH:1.8\n"
        ))
        .unwrap();
        render_offline(&song, 48000.0)
            .skip(9600)
            .take(14400)
            .map(|(l, r)| (l as f64).powi(2) + (r as f64).powi(2))
            .sum::<f64>()
    };
    let (choked, ringing) = (tail("kit=open"), tail("kit=909"));
    assert!(
        ringing > 100.0 * choked,
        "the closed hat should choke the shared board's open hat: \
             choked {choked:.3e} vs separate boards {ringing:.3e}"
    );
}

/// `kit=<track>` plays an earlier kit track's board: same channel (so
/// the closed hat on one track still chokes the open hat on the
/// other), one strip, one stem. It must name a kit track above.
#[test]
fn kit_names_an_earlier_kit_track_to_share_its_board() {
    let song = parse_song(
        "bpm 120\ntrack hats kit=909 len=0.25\nCH CH CH CH\n\
             track lead\nC4\n\
             track open kit=hats len=0.5\nR OH\n\
             track perc kit=909\nRS\n",
    )
    .unwrap();
    assert_eq!(channel_of(&song, "open"), channel_of(&song, "hats"));
    assert_eq!(channel_of(&song, "perc"), crate::drums::kit_channel(1));
    assert!(
        parse_song("bpm 120\ntrack open kit=hats\nOH\n").is_err(),
        "no such track"
    );
    assert!(
        parse_song("bpm 120\ntrack lead\nC4\ntrack open kit=lead\nOH\n").is_err(),
        "lead is not a kit track"
    );
    // Sixteen boards, then a clear refusal
    let many: String = (0..crate::drums::MAX_KITS)
        .map(|i| format!("track k{i} kit=909\nBD\n"))
        .collect();
    assert!(parse_song(&format!("bpm 120\n{many}")).is_ok());
    let err = parse_song(&format!("bpm 120\n{many}track one_more kit=909\nBD\n"))
        .err()
        .unwrap();
    assert!(err.contains("too many kit=909 tracks"), "{err}");
}

/// Write a WAV fixture (PCM16 or float32, mono) to the temp dir.
fn write_fixture_wav(name: &str, rate: u32, float32: bool, samples: &[f32]) -> String {
    let bytes_per: usize = if float32 { 4 } else { 2 };
    let n = samples.len();
    let mut d = Vec::with_capacity(44 + n * bytes_per);
    d.extend_from_slice(b"RIFF");
    d.extend_from_slice(&(36 + (n * bytes_per) as u32).to_le_bytes());
    d.extend_from_slice(b"WAVE");
    d.extend_from_slice(b"fmt ");
    d.extend_from_slice(&16u32.to_le_bytes());
    d.extend_from_slice(&(if float32 { 3u16 } else { 1u16 }).to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&rate.to_le_bytes());
    d.extend_from_slice(&(rate * bytes_per as u32).to_le_bytes());
    d.extend_from_slice(&(bytes_per as u16).to_le_bytes());
    d.extend_from_slice(&(if float32 { 32u16 } else { 16u16 }).to_le_bytes());
    d.extend_from_slice(b"data");
    d.extend_from_slice(&((n * bytes_per) as u32).to_le_bytes());
    for &s in samples {
        if float32 {
            d.extend_from_slice(&s.to_le_bytes());
        } else {
            d.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, d).unwrap();
    path.to_string_lossy().into_owned()
}

fn frames_rms(frames: &[(f32, f32)], t0: f64, t1: f64, sr: f64) -> f32 {
    let a = (t0 * sr) as usize;
    let b = ((t1 * sr) as usize).min(frames.len());
    let ms = frames[a..b]
        .iter()
        .map(|&(l, r)| {
            let m = (l + r) * 0.5;
            m * m
        })
        .sum::<f32>()
        / (b - a).max(1) as f32;
    ms.sqrt()
}

/// `wav_at=` makes the vox recording's clock explicit: the anchor
/// must MATCH the first vox note-on at parse time, and in a render
/// the recording's first sample lands at exactly that beat.
#[test]
fn wav_at_anchors_the_vox_clock() {
    // A modulator with energy from its very first sample
    let sq: Vec<f32> = (0..48000)
        .map(|i| {
            if (i as f32 * 200.0 / 48000.0) % 1.0 < 0.5 {
                0.8
            } else {
                -0.8
            }
        })
        .collect();
    let wav = write_fixture_wav("patina-wavat.wav", 48000, false, &sq);

    let song = parse_song(&format!(
        "bpm 120\ntrack v vox wav={wav} wav_at=4\n>4 A2:4\n"
    ))
    .unwrap();
    let first_on = song
        .events
        .iter()
        .find(|e| matches!(e.kind, EventKind::NoteOn { .. }))
        .unwrap();
    assert_eq!(first_on.time, 2.0, "beat 4 at 120 bpm");

    // The render: silence until the anchored beat, the recording
    // articulating the carrier right on it
    let frames: Vec<_> = render_offline(&song, 48000.0).collect();
    let before = frames_rms(&frames, 0.0, 1.9, 48000.0);
    let after = frames_rms(&frames, 2.0, 2.3, 48000.0);
    assert!(
        after > 0.01,
        "the recording should speak at its beat, rms={after}"
    );
    assert!(
        before < 0.1 * after,
        "nothing may sound before the anchor: before={before}, after={after}"
    );

    // A moved first note is exactly the 4.8-second-silent-shift bug:
    // it must fail loudly at parse time, naming both beats
    let e = parse_song(&format!(
        "bpm 120\ntrack v vox wav={wav} wav_at=4\n>3 A2:4\n"
    ))
    .err()
    .unwrap();
    assert!(e.contains("wav_at=4") && e.contains("beat 3"), "{e}");
    // An anchor with no recording is meaningless
    assert!(parse_song("bpm 120\ntrack v vox wav_at=4\n>4 A2:1=AA\n")
        .err()
        .unwrap()
        .contains("wav_at"));
}

/// `pitch=` curves carry MIDI note numbers, so they must be float32:
/// a PCM16 curve would decode normalized to ±1 and silently transpose
/// the melody to nonsense.
#[test]
fn pitch_curves_must_be_float32() {
    let sq: Vec<f32> = (0..24000)
        .map(|i| {
            if (i as f32 * 200.0 / 48000.0) % 1.0 < 0.5 {
                0.8
            } else {
                -0.8
            }
        })
        .collect();
    let modwav = write_fixture_wav("patina-pitch-mod.wav", 48000, false, &sq);
    let curve = vec![62.0f32; 24000];
    let f32wav = write_fixture_wav("patina-pitch-f32.wav", 48000, true, &curve);
    let pcmwav = write_fixture_wav("patina-pitch-pcm.wav", 48000, false, &curve);

    let song = parse_song(&format!(
        "bpm 120\ntrack v vox wav={modwav} pitch={f32wav} wav_at=0\nA2:2\n"
    ))
    .unwrap();
    let (samples, _) = song.vox_pitch.as_deref().unwrap();
    assert!(
        (samples[100] - 62.0).abs() < 1e-3,
        "values pass through unnormalized"
    );

    let e = parse_song(&format!(
        "bpm 120\ntrack v vox wav={modwav} pitch={pcmwav}\nA2:2\n"
    ))
    .err()
    .unwrap();
    assert!(e.contains("float32"), "{e}");
}

/// A pitch line in hertz plays far over what anyone hears. The song says so
/// and plays on; one that stays within the MIDI notes is no matter.
#[test]
fn a_pitch_line_in_hertz_is_told_so() {
    let said = |name: &str, line: &[f32]| {
        let file = write_fixture_wav(name, 48000, true, line);
        let song = parse_song(&format!("bpm 120\ntrack v vox pitch={file}\nA2:1\n")).unwrap();
        song.warnings.join("\n")
    };
    let hertz = said("patina-pitch-hertz.wav", &[0.0, 196.0, 220.0]);
    for word in ["line 2", "patina-pitch-hertz.wav", "220", "MIDI"] {
        assert!(hertz.contains(word), "no {word} in: {hertz}");
    }
    let notes = said("patina-pitch-notes.wav", &[0.0, 55.0, 127.0]);
    assert!(!notes.contains("MIDI"), "{notes}");
}

/// gate carves "a small separation": proportional on short notes,
/// capped at 80 ms on long ones — gate 0.9 on a 64-beat pad must not
/// cut 6.4 beats of held keys.
#[test]
fn gate_gap_is_proportional_short_and_capped_long() {
    let song = parse_song("bpm 120\ngate 0.9\ntrack a\nC4:64 C4:1\n").unwrap();
    let offs: Vec<f64> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::NoteOff { .. } => Some(e.time),
            _ => None,
        })
        .collect();
    // long note: the gap is 80 ms (0.16 beats at 120), not 6.4 beats
    assert!(
        (offs[0] - (64.0 - 0.16) * 0.5).abs() < 1e-6,
        "long-note gap must cap at 80 ms, off at {}",
        offs[0]
    );
    // short note: the proportional 0.1-beat gap is under the cap
    assert!(
        (offs[1] - (65.0 - 0.1) * 0.5).abs() < 1e-6,
        "short-note gap stays proportional, off at {}",
        offs[1]
    );
}

/// Sections make the beat arithmetic the parser's job: `>NAME` and
/// `>NAME.end` seek any track, and one-line `during` automation
/// brackets sections with set/restore pairs.
#[test]
fn sections_name_the_arithmetic() {
    let song = parse_song(
        "bpm 120\n\
             section A 8..12\n\
             track t\n\
             >A C4:1 >A.end D4:1\n\
             automate vox_mode: 1 during A base 0\n",
    )
    .unwrap();
    let ons: Vec<(f64, u8)> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::NoteOn { note, .. } => Some((e.time, note)),
            _ => None,
        })
        .collect();
    assert_eq!(
        ons,
        vec![(4.0, 60), (6.0, 62)],
        "section seeks land on its edges"
    );
    let modes: Vec<(f64, f32)> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param {
                param: Param::VoxModeSel,
                value,
                ..
            } => Some((e.time, value)),
            _ => None,
        })
        .collect();
    assert_eq!(
        modes,
        vec![(0.0, 0.0), (4.0, 1.0), (6.0, 0.0)],
        "during = base at 0, value at start, base restored at end"
    );

    // grammar errors: backwards range, unknown section in seek and during
    assert!(parse_song("bpm 120\nsection A 8..4\ntrack t\nC4\n").is_err());
    assert!(parse_song("bpm 120\ntrack t\n>NOPE C4\n").is_err());
    assert!(parse_song("bpm 120\ntrack t\nC4\nautomate cutoff: 1 during NOPE\n").is_err());
    assert!(parse_song("bpm 120\ntrack t\nC4\nautomate bpm: 1 during A\n").is_err());
}

/// `base` is a knob's value outside its sections, whichever line it is on.
/// A second line used to put its base at beat 0 over a first section that
/// starts there, and a section's end could do it to the next one's start.
#[test]
fn a_base_stays_out_of_the_other_sections() {
    let sung = |lines: &str| {
        let song = parse_song(&format!(
            "bpm 60\nsection VERSE 0..8\nsection CHORUS 8..16\nsection FILL 4..6\n\
             section LATE 12..20\ntrack t\nC4:24\n{lines}"
        ))
        .unwrap();
        let events = lane(&song, Param::VoxModeSel, 0);
        // (a beat is a second)
        [1.0, 5.0, 7.0, 9.0, 13.0, 17.0, 21.0]
            .map(|at| events.iter().filter(|e| e.0 <= at).last().map_or(-1.0, |e| e.1))
    };
    let line = |value: &str, name: &str| format!("automate vox_mode: {value} during {name} base 0\n");
    let (verse, chorus) = (line("1", "VERSE"), line("2", "CHORUS"));
    let song = [1.0, 1.0, 1.0, 2.0, 2.0, 0.0, 0.0];
    assert_eq!(sung(&(verse.clone() + &chorus)), song);
    assert_eq!(sung(&(chorus.clone() + &verse)), song);
    assert_eq!(sung(&(chorus.clone() + &line("{1}", "VERSE"))), song);
    // one line, its sections out of order
    assert_eq!(sung(&line("3", "CHORUS,VERSE")), [3.0, 3.0, 3.0, 3.0, 3.0, 0.0, 0.0]);
    // a section inside another, and one that outlasts it
    let filled = [1.0, 3.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    assert_eq!(sung(&(verse + &line("3", "FILL"))), filled);
    // (an expression that holds its value sends it once)
    assert_eq!(sung(&(line("{1}", "VERSE") + &line("3", "FILL"))), filled);
    assert_eq!(sung(&(line("3", "LATE") + &chorus)), [0.0, 0.0, 0.0, 2.0, 3.0, 3.0, 0.0]);
}

/// The "no silently clamped params" sweep: every parameter in THE
/// table, driven to both documented extremes, must actually land in
/// the engine. This is the test that would have caught the historic
/// vox_mode clamp (stuck at 1.0 while the range said 3.0, silently
/// rerouting circuits 2 and 3 for weeks) and the vox_level 0..2
/// extension needing edits in three places.
#[test]
fn no_silently_clamped_params() {
    let mut vm = VoiceManager::new(48000.0, 4);
    for def in PARAM_DEFS {
        let (lo, hi, _) = def.param.range();
        for target in [lo, hi] {
            def.param.apply(&mut vm, target);
            if let Some(got) = def.param.read(&vm.params) {
                assert!(
                    (got - target).abs() < 1e-4,
                    "param '{}' set to {} but the engine recorded {} — a stale clamp?",
                    def.name,
                    target,
                    got
                );
            }
        }
    }
    // The enum-valued selectors, by hand: their range tops must
    // reach the last variant
    Param::WaveformSel.apply(&mut vm, 3.0);
    assert!(matches!(vm.params.waveform, Waveform::Triangle));
    Param::ChorusModeSel.apply(&mut vm, 4.0);
    assert!(matches!(vm.params.chorus_mode, ChorusMode::IV));
    Param::CircuitSel.apply(&mut vm, 1.0);
    assert!(matches!(
        vm.params.circuit,
        crate::oscillator::CircuitModel::Arp
    ));
    Param::SyncSel.apply(&mut vm, 1.0);
    assert!(vm.params.sync);
    // ...and every table name must round-trip through the parser
    for def in PARAM_DEFS {
        assert_eq!(Param::from_name(def.name), Some(def.param), "{}", def.name);
        assert_eq!(def.param.name(), def.name);
        if let Some(cc) = def.cc {
            assert_eq!(Param::from_cc(cc), Some(def.param), "cc {}", cc);
        }
    }
}

/// The render-side word-audibility check, as a Rust test: every
/// sung syllable must be audible in the offline bounce, standing
/// clear of the gaps between notes.
#[test]
fn every_syllable_lands_audibly() {
    let song = parse_song(
        "bpm 120\n\
             track v vox\n\
             A2:1=S-AH R:1 A2:1=B-AA R:1 A2:1=M-IY\n\
             automate reverb_wet\n\
             0\n",
    )
    .unwrap();
    let frames: Vec<_> = render_offline(&song, 48000.0).collect();
    for k in 0..3 {
        let on = k as f64; // notes at beats 0, 2, 4 -> 0, 1, 2 s
        let sung = frames_rms(&frames, on + 0.05, on + 0.4, 48000.0);
        let gap = frames_rms(&frames, on + 0.7, on + 0.95, 48000.0);
        // Absolute floor sized to the engine's un-normalized gain
        // staging (a dark vowel like M-IY sits near 0.008 rms)
        assert!(sung > 0.004, "syllable {k} must be audible, rms={sung}");
        assert!(
            sung > 3.0 * gap,
            "syllable {k} must stand clear of the gap: {sung} vs {gap}"
        );
    }
}

#[test]
fn bare_tracks_get_private_channels() {
    // Two bare synth tracks must not share the live panel (channel
    // 0) — per-track automation must land on a private channel.
    let src = "bpm 120\ntrack a vel=0.8\n  C4:1\ntrack b vel=0.8\n  E4:1\n";
    let dir = std::env::temp_dir().join("patina_bare_ch_test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.song");
    std::fs::write(&path, src).unwrap();
    let song = load_song(path.to_str().unwrap()).unwrap();
    let mut chans: Vec<u16> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::NoteOn { channel, .. } => Some(channel),
            _ => None,
        })
        .collect();
    chans.sort_unstable();
    chans.dedup();
    assert_eq!(chans.len(), 2, "two tracks, two channels: {chans:?}");
    assert!(
        !chans.contains(&0),
        "no bare track may sit on the live panel"
    );
    assert_eq!(song.channels.len(), 2);
}

/// A song's every sample, to compare to the bit.
fn samples(text: &str) -> Vec<(u32, u32)> {
    let song = parse_song(text).unwrap_or_else(|e| panic!("{e}"));
    render_offline(&song, 48000.0).map(|(l, r)| (l.to_bits(), r.to_bits())).collect()
}

/// A voice knob's lane with no track name plays every track without a
/// patch, as if it had been written out for each. Such a lane used to be
/// undone by the next note.
#[test]
fn a_lane_without_a_track_plays_the_tracks_without_a_patch() {
    let song = parse_song("track lead\nC4:8\nautomate cutoff\n500 7000:4@exp\n").unwrap();
    let opens = lane(&song, Param::Cutoff, channel_of(&song, "lead"));
    assert_eq!(opens[0], (0.0, 500.0));
    assert!(opens.iter().any(|&(_, v)| (v - 7000.0).abs() < 1.0));

    let notes = "bpm 120\ntail 0.2\ntrack lead\n(C4:0.5 G4:0.5)x4\ntrack pad\n[C3 E3]:2 [D3 F3]:2\n";
    let lanes = [
        ("waveform", "0"),
        ("cutoff", "300 4000:3@exp"),
        ("attack", "0.2"),
        ("lfo_rate", "6"),
        ("lfo_filter", "0 2:3"),
    ];
    let (mut once, mut each) = (notes.to_string(), notes.to_string());
    for (knob, values) in lanes {
        once += &format!("automate {knob}\n{values}\n");
        for track in ["lead", "pad"] {
            each += &format!("automate {track}.{knob}\n{values}\n");
        }
    }
    let heard = samples(&once);
    assert!(heard == samples(&each), "not the lanes written out");
    assert!(heard != samples(notes), "the lanes do nothing");
}

/// Every other track goes on as if the lane were not there: one with a
/// patch or a lane of its own for the knob, a kit, an instrument. A note
/// that was sounding used to be bent until the track's next one.
#[test]
fn a_lane_without_a_track_leaves_the_other_tracks_alone() {
    let song = "bpm 120\ntail 0.2\ntrack pad patch=tidewater\n[C3 E3]:4\n\
                track lead\nC4:4\nautomate lead.cutoff\n500 1500:3@exp\nautomate lead.drive\n1\n\
                track beat kit=909\nBD SD BD SD\ntrack bell modal=bell\nG4:4\n";
    let lanes = "automate cutoff\n3000 200:3@exp\nautomate drive\n0.5 3:3\n";
    assert!(samples(song) == samples(&format!("{song}{lanes}")));
}

#[test]
fn sampler_tracks_have_independent_strips() {
    // Two sample tracks; the second at gain=0 must be silent while
    // the first sounds — per-slot strips, not one strip per deck.
    let dir = std::env::temp_dir().join("patina_slotstrip_test");
    std::fs::create_dir_all(&dir).unwrap();
    // a tiny mono wav: 0.2s of 440 Hz
    let n = 9600usize;
    let mut bytes: Vec<u8> = Vec::new();
    let data_len = (n * 2) as u32;
    bytes.extend(b"RIFF");
    bytes.extend((36 + data_len).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(48000u32.to_le_bytes());
    bytes.extend(96000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data_len.to_le_bytes());
    for i in 0..n {
        let s = (std::f32::consts::TAU * 440.0 * i as f32 / 48000.0).sin();
        bytes.extend(((s * 20000.0) as i16).to_le_bytes());
    }
    let wav = dir.join("tone.wav");
    std::fs::write(&wav, bytes).unwrap();
    let song_src = format!(
        "bpm 120\ntrack a sample={p} root=C3 mode=oneshot gain=1\n  C3:1\n\
             track b sample={p} root=C3 mode=oneshot gain=0\n  C3:1\n",
        p = wav.display()
    );
    let sp = dir.join("t.song");
    std::fs::write(&sp, song_src).unwrap();
    let song = load_song(sp.to_str().unwrap()).unwrap();
    let mut vm = crate::voice_manager::VoiceManager::new(48000.0, 8);
    register_channels(&mut vm, &song);
    // fire both notes and render a beat; then solo channel of track b
    use crate::sampler::SAMPLER_CHANNEL_BASE;
    for e in &song.events {
        if e.time <= 0.0 {
            dispatch(&mut vm, &e.kind);
        }
    }
    for (slot, _) in song.samplers.iter().enumerate() {
        vm.sampler.note_on(slot, 48, 1.0);
    }
    let mut a_rms = 0.0f64;
    for _ in 0..24000 {
        let (l, _r) = vm.render_next();
        a_rms += (l as f64) * (l as f64);
    }
    let combined = (a_rms / 24000.0).sqrt();
    assert!(combined > 1e-4, "track a must sound: {combined}");
    // now solo track b's channel on a FRESH engine (no reverb tail
    // from phase one): must be (near) silent
    let mut vm = crate::voice_manager::VoiceManager::new(48000.0, 8);
    register_channels(&mut vm, &song);
    for e in &song.events {
        if e.time <= 0.0 {
            dispatch(&mut vm, &e.kind);
        }
    }
    vm.set_solo(Some(SAMPLER_CHANNEL_BASE + 1));
    for (slot, _) in song.samplers.iter().enumerate() {
        vm.sampler.note_on(slot, 48, 1.0);
    }
    let mut b_rms = 0.0f64;
    for _ in 0..24000 {
        let (l, _r) = vm.render_next();
        b_rms += (l as f64) * (l as f64);
    }
    let solo_b = (b_rms / 24000.0).sqrt();
    // a third engine, soloing track a (gain=1) for the reference:
    // idle voice-card bleed (-60 dB VCA floor, volts) is common to
    // both solos, so the RATIO is the honest strip test
    let mut vm = crate::voice_manager::VoiceManager::new(48000.0, 8);
    register_channels(&mut vm, &song);
    for e in &song.events {
        if e.time <= 0.0 {
            dispatch(&mut vm, &e.kind);
        }
    }
    vm.set_solo(Some(SAMPLER_CHANNEL_BASE));
    for (slot, _) in song.samplers.iter().enumerate() {
        vm.sampler.note_on(slot, 48, 1.0);
    }
    let mut a2 = 0.0f64;
    for _ in 0..24000 {
        let (l, _r) = vm.render_next();
        a2 += (l as f64) * (l as f64);
    }
    let solo_a = (a2 / 24000.0).sqrt();
    assert!(
        solo_b < solo_a * 0.35,
        "gain=0 track must be far quieter than gain=1 track through \
             per-slot strips: b={solo_b} a={solo_a}"
    );
}


/// The peak of each of a render's hits, `every` seconds apart.
fn hit_peaks(frames: &[(f32, f32)], every: f64, hits: usize) -> Vec<f32> {
    let w = (every * 48000.0) as usize;
    (0..hits)
        .map(|k| {
            frames[k * w..((k + 1) * w).min(frames.len())]
                .iter()
                .fold(0f32, |m, &(l, r)| m.max(l.abs()).max(r.abs()))
        })
        .collect()
}

/// Reported once: a kit track's `gain` barely moved its level
/// (G=0 -14.5 dBFS, G=0.2 -14.4, G=1 -13.1). The fader itself was
/// linear; the strip was born at unity and glided to G over ~26 ms,
/// and a drum's peak lives in its first millisecond, so the first hit
/// always played at full level and set the song's peak. A strip set
/// before its channel's first note now starts where it is set.
#[test]
fn kit_gain_is_a_true_fader_from_the_first_hit() {
    let take = |gain: &str| {
        let text = format!(
            "automate reverb_wet\n0\nautomate echo\n0\n\
                 track s kit=909 gain={gain}\n(SD:0.25@0.8)x8\n"
        );
        let song = parse_song(&text).unwrap();
        let frames: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
        hit_peaks(&frames, 0.125, 8)
    };
    let unity = take("1");
    let db = |x: f32, r: f32| 20.0 * (x / r).log10();
    for (g, want) in [("0.2", -13.98f32), ("0.5", -6.02)] {
        let peaks = take(g);
        for (k, (&p, &u)) in peaks.iter().zip(&unity).enumerate() {
            assert!(
                (db(p, u) - want).abs() < 0.3,
                "gain={g}, hit {k}: {:.2} dB from unity, want {want}",
                db(p, u)
            );
        }
    }
    // 0 mutes, the first hit included
    assert!(take("0").iter().all(|&p| p == 0.0), "gain=0 must mute");
    // and the lane form: a ramp from 0.2 to 2 spans 20 dB, first hit on
    let text = "automate reverb_wet\n0\nautomate echo\n0\ntrack s kit=909\n\
                    (SD:0.25@0.8)x17\nautomate s.gain\n0.2 2:4\n";
    let frames: Vec<(f32, f32)> =
        render_offline(&parse_song(text).unwrap(), 48000.0).collect();
    let peaks = hit_peaks(&frames, 0.125, 17);
    let span = db(peaks[16], peaks[0]);
    // the master's tanh soft limit takes ~0.5 dB off the loudest hit
    assert!(span > 19.0, "a 0.2 -> 2 gain lane moved the hits {span:.1} dB");
}

/// A strip first set after its channel has played still glides there
/// from unity, as it always did: no step under a sounding note.
#[test]
fn a_fader_set_mid_note_still_glides() {
    let text = "track a\nC4:4\nautomate a.gain\n>1 0.25\n";
    let song = parse_song(text).unwrap();
    let frames: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
    // 1 beat at 120 bpm = 0.5 s; for the first 8 ms after the move
    // the strip is still near unity, not already at a quarter
    let before = frames_rms(&frames, 0.40, 0.5, 48000.0);
    let just_after = frames_rms(&frames, 0.5, 0.508, 48000.0);
    let later = frames_rms(&frames, 0.7, 0.75, 48000.0);
    assert!(just_after > 0.6 * before, "the fader stepped: {just_after} vs {before}");
    assert!(later < 0.35 * before, "the fader never arrived: {later} vs {before}");
}

/// The range is 0..4 now (+12 dB), and anything outside a parameter's
/// range is clamped with a warning that names the line.
#[test]
fn out_of_range_values_are_clamped_with_a_warning() {
    let text = "track a gain=5 pan=-3\nC4\nautomate a.gain\n0 6:4 3.8:2\n\
                    automate detune\n40\nautomate cutoff\n90000\n";
    let song = parse_song(text).unwrap();
    assert_eq!(
        song.warnings,
        vec![
            "line 1: gain 5 clamped to 4",
            "line 1: pan -3 clamped to -1",
            "line 4: gain 6 clamped to 4",
            "line 8: cutoff 90000 clamped to 20000",
        ],
        "detune 40 is inside its engine range (0..50) and stays quiet"
    );
    for e in &song.events {
        if let EventKind::Param { param, value, .. } = e.kind {
            let (lo, hi) = param.accepts();
            assert!((lo..=hi).contains(&value), "{} {}", param.name(), value);
        }
    }
    // a 3.8 swell reaches 3.8, not the old ceiling of 2
    let top = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param {
                param: Param::TrackGain,
                value,
                ..
            } => Some(value),
            _ => None,
        })
        .last()
        .unwrap();
    assert!((top - 3.8).abs() < 1e-6, "{top}");
    // sampler options warn the same way
    let wav = write_test_wav("clamp_warn");
    let song = parse_song(&format!("track k sample={wav} res=3\nC4\n")).unwrap();
    assert_eq!(song.warnings, vec!["line 1: res 3 clamped to 1"]);
    // values that are not table parameters but are clamped all the same:
    // the gate, a track's vel=, a note's @ velocity, sampler options
    let song = parse_song(&format!(
        "gate 1.5\ntrack a vel=1.3\nC4 D4@1.2 E4@0.5\ntrack k sample={wav} xfade=3 vel_amt=-1\nC4\n"
    ))
    .unwrap();
    assert_eq!(
        song.warnings,
        vec![
            "line 1: gate 1.5 clamped to 1",
            "line 2: vel 1.3 clamped to 1",
            "line 3: token 'D4@1.2': velocity 1.2 clamped to 1",
            "line 4: xfade 3 clamped to 2",
            "line 4: vel_amt -1 clamped to 0",
        ]
    );
    let a = channel_of(&song, "a");
    let vels: Vec<f32> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::NoteOn {
                velocity, channel, ..
            } if channel == a => Some(velocity),
            _ => None,
        })
        .collect();
    assert_eq!(vels, vec![1.0, 1.0, 0.5]);
}

/// The 909 voice levels reach 4 (+12 dB) from a song, the hats 16
/// (+24 dB), while a knob (a MIDI controller, the plugin's host
/// parameter, the app's panel) still turns the stock 0..1: CC 55 at
/// full is hh_level 1.
#[test]
fn drum_levels_reach_four_in_a_song_but_a_knob_turns_the_panel() {
    use Param::*;
    for p in [BdLevel, SdLevel, RsLevel, CpLevel, HhLevel, TomLevel, CrashLevel, RideLevel] {
        let top = if p == Param::HhLevel { crate::drums::HH_LEVEL_MAX } else { crate::drums::LEVEL_MAX };
        assert_eq!(p.range().1, top, "{}", p.name());
        assert_eq!(p.midi_value(1.0), 1.0, "{}", p.name());
        assert_eq!(p.knob_range().1, 1.0, "{}", p.name());
    }
    let song = parse_song("track d kit=909\nCH\nautomate d.hh_level\n16\n").unwrap();
    assert!(song.warnings.is_empty(), "{:?}", song.warnings);
    let song = parse_song("track d kit=909\nCH\nautomate d.hh_level\n20\n").unwrap();
    assert!(song.warnings.iter().any(|w| w.contains("hh_level 20 clamped to 16")), "{:?}", song.warnings);
    let song = parse_song("track d kit=909\nBD\nautomate d.bd_level\n16\n").unwrap();
    assert!(song.warnings.iter().any(|w| w.contains("bd_level 16 clamped to 4")), "{:?}", song.warnings);
}

/// Generated scores round tiny rests to `R:0`; those play as nothing.
#[test]
fn zero_length_rests_are_nothing() {
    let song = parse_song("track a\nC4 R:0 D4 .:0.0000004 R:-0.0000001 E4\n").unwrap();
    let ons: Vec<f64> = song
        .events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
        .map(|e| e.time)
        .collect();
    assert_eq!(ons, vec![0.0, 0.5, 1.0]);
    assert!(parse_song("track a\nC4\nautomate cutoff\n500 R:0 800:1\n").is_ok());
    assert!(parse_song("bpm 100\nautomate bpm\n100 R:0 90:4\ntrack a\nC4\n").is_ok());
    // real negative rests and zero-length notes are still errors
    assert!(parse_song("track a\nC4 R:-1 D4\n").is_err());
    assert!(parse_song("track a\nC4:0\n").is_err());
    assert!(parse_song("track a\nC4\nautomate cutoff\n500 R:-0.5\n").is_err());
}

#[test]
fn duck_from_keys_a_strip_off_another_track() {
    let text = "track pad duck=0.5 duck_from=kick\nC4:4\n\
                    track hats duck=0.3 duck_from=beat.CH\nC5\n\
                    track keyed duck=0.3 duck_from=lead.C4\nE4\n\
                    track kick kit=909\nBD\ntrack beat kit=909\nCH\ntrack lead\nC4\n";
    let song = parse_song(text).unwrap();
    use crate::voice_manager::{DuckKey, KeyFilter};
    let key = |t: &str| {
        song.mix
            .duck_keys
            .iter()
            .find(|(c, _)| *c == channel_of(&song, t))
            .unwrap()
            .1
    };
    assert_eq!(
        key("pad"),
        DuckKey {
            channel: channel_of(&song, "kick"),
            filter: KeyFilter::Any,
            depth: 1.0,
            band: None
        }
    );
    assert_eq!(
        key("hats").filter,
        KeyFilter::Drum(crate::drums::DrumVoice::ClosedHat)
    );
    assert_eq!(key("keyed").filter, KeyFilter::Note(60));
    assert!(parse_song("track pad duck_from=nobody\nC4\n").is_err());
    assert!(parse_song("track pad duck_from=lead.Q9\nC4\ntrack lead\nC4\n").is_err());
}

/// The duck keyed off a track dips the strip by exactly its depth
/// while it holds, in the bounce: duck=0.5 is -6 dB. Judged against
/// the same bounce unducked, since a detuned saw stack beats by a
/// couple of dB on its own.
#[test]
fn duck_from_dips_by_the_set_depth() {
    let take = |depth: &str| {
        let text = format!(
            "automate reverb_wet\n0\nautomate echo\n0\n\
                 track pad duck={depth} duck_from=key duck_hold=0.2 duck_release=0.05\n\
                 C4:8\ntrack key kit=909 gain=0\nR:2 SD\n"
        );
        let song = parse_song(&text).unwrap();
        let pad = channel_of(&song, "pad");
        render_offline_solo(&song, 48000.0, Some(pad)).collect::<Vec<(f32, f32)>>()
    };
    let (dry, ducked) = (take("0"), take("0.5"));
    let energy = |f: &[(f32, f32)], t0: f64, t1: f64| {
        f[(t0 * 48000.0) as usize..(t1 * 48000.0) as usize]
            .iter()
            .map(|&(l, r)| (l * l + r * r) as f64)
            .sum::<f64>()
    };
    let db = |t0: f64, t1: f64| {
        10.0 * (energy(&ducked, t0, t1) / energy(&dry, t0, t1)).log10()
    };
    // the key track's snare at beat 2 (1.0 s) keys it: full depth for
    // the 0.2 s hold, then a 50 ms release back to open
    assert!(db(0.5, 0.99).abs() < 0.05, "open before the key: {:.2} dB", db(0.5, 0.99));
    let held = db(1.001, 1.199);
    assert!((held + 6.02).abs() < 0.1, "duck=0.5 held at {held:.2} dB");
    assert!(db(1.6, 1.9).abs() < 0.05, "released: {:.2} dB", db(1.6, 1.9));
}

/// Two keys, each with its share of the strip's depth, in the bounce: a
/// kick at 0.95 leaves 0.05 of the pad (-26 dB), a snare at 0.6 leaves 0.4
/// (-8 dB), and a snare under a kick leaves what the kick leaves. On a
/// track's strip and on the whole mix.
#[test]
fn a_duck_has_a_depth_for_each_key() {
    for bus_mix in [false, true] {
        each_key_has_its_depth(bus_mix);
    }
}

fn each_key_has_its_depth(bus_mix: bool) {
    let take = |depth: &str| {
        let duck = format!(
            "duck={depth} duck_from=kick.BD@0.95,snare@.6 duck_hold=0.2 duck_release=0.05"
        );
        let (pad, mix) = match bus_mix {
            false => (duck, String::new()),
            true => (String::new(), format!("bus mix {duck}\n")),
        };
        let text = format!(
            "automate reverb_wet\n0\nautomate echo\n0\n\
             track pad {pad}\nC4:8\n\
             track kick kit=909 gain=0\nR:2 BD CH R BD\n\
             track snare kit=909 gain=0\nR:4 SD SD\n{mix}"
        );
        render_offline(&parse_song(&text).unwrap(), 48000.0).collect::<Vec<(f32, f32)>>()
    };
    let (dry, whole, half) = (take("0"), take("1"), take("0.5"));
    let db = |x: &[(f32, f32)], t: f64| {
        let rms = |x: &[(f32, f32)]| frames_rms(x, t + 0.001, t + 0.199, 48000.0);
        20.0 * (rms(x) / rms(&dry)).log10()
    };
    for (t, what, dip) in [
        (0.5, "nothing", 0.0f32),
        (1.0, "the kick", 0.95),
        (1.5, "a hat that keys nothing", 0.0),
        (2.0, "the snare", 0.6),
        (2.5, "both", 0.95),
    ] {
        for (x, duck) in [(&whole, 1.0), (&half, 0.5)] {
            let (got, want) = (db(x, t), 20.0 * (1.0 - duck * dip).log10());
            assert!(
                (got - want).abs() < 0.3,
                "{what}, duck={duck}, bus mix {bus_mix}: {got:.2} dB, not {want:.2}"
            );
        }
    }
}

/// What several keys may not say, each with its reason, and what they still
/// may: a later `duck_from=` stands in for the one before it.
#[test]
fn a_duck_key_says_what_is_wrong_with_it() {
    let base = "track kick kit=909\nBD\ntrack snare kit=909\nSD\n";
    let song = |opts: &str| parse_song(&format!("{base}track pad {opts}\nC4\n"));
    for (opts, want) in [
        ("duck=1 duck_from=kick@1.5", "'kick@1.5': '@1.5' is no share"),
        ("duck=1 duck_from=snare,kick.BD@0", "'kick.BD@0': '@0' is no share"),
        ("duck=1 duck_from=kick@", "'@' is no share"),
        ("duck=1 duck_from=kick@nan", "'@nan' is no share"),
        ("duck=1 duck_from=kick.BD,kick.BD@0.5", "'kick.BD@0.5' is there twice"),
        ("duck=1 duck_from=kick,snar@0.5", "no track named 'snar'"),
        ("duck=1 duck_from=kick,", "no track named ''"),
        ("duck=1 duck_from=kick:800-5000", "':800-5000' is no band"),
        ("duck=1 duck_from=kick:5000..800", "':5000..800' is no band"),
        ("duck=1 duck_from=kick:..", "':..' is no band"),
        ("duck=1 duck_from=kick:5..200", "':5..200' is no band"),
        ("duck=1 duck_from=kick:..200,kick:..200@0.5", "'kick:..200@0.5' is there twice"),
        ("duck=1 duck_from=kik:..200", "no track named 'kik'"),
        ("duck=1\nC4\nbus mix duck=1 duck_from=kick:..200\ntrack more", "bus mix ducks as a whole"),
    ] {
        let e = song(opts).err().expect(opts);
        assert!(e.contains(want), "{opts}: {e}");
    }
    let flat = song("duck_from=kick@0.9,snare@0.6").unwrap();
    assert_eq!(flat.warnings.len(), 1, "{:?}", flat.warnings);
    assert!(flat.warnings[0].contains("never sets duck="), "{:?}", flat.warnings);
    let bands = song("duck=1 duck_from=kick,kick:..200,kick.BD:5000..@0.5,kick.level:800..5000").unwrap();
    assert!(bands.warnings.is_empty(), "{:?}", bands.warnings);
    let bands: Vec<_> = bands.mix.duck_keys.iter().map(|(_, k)| (k.band, k.depth)).collect();
    let open = f32::INFINITY;
    let want = [(None, 1.0), (Some((0.0, 200.0)), 1.0), (Some((5000.0, open)), 0.5), (Some((800.0, 5000.0)), 1.0)];
    assert_eq!(bands, want);
    let colon = parse_song("track a:b kit=909\nBD\ntrack pad duck=1 duck_from=a:b.BD\nC4\n").unwrap();
    assert_eq!(colon.mix.duck_keys[0].1.band, None);
    let twice = song("duck=1 duck_from=kick duck_from=snare").unwrap();
    let keys: Vec<u16> = twice.mix.duck_keys.iter().map(|(_, k)| k.channel).collect();
    assert_eq!(keys, [channel_of(&twice, "snare")]);
}

/// (seconds, value) of every `param` event on `channel`.
fn lane(song: &Song, param: Param, channel: u16) -> Vec<(f64, f32)> {
    song.events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param { param: p, value, channel: c } if p == param && c == channel => {
                Some((e.time, value))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_generative_lane_follows_its_expression_at_control_rate() {
    let song = parse_song(
        "bpm 120\ntrack lead\nC4:16\nautomate lead.cutoff\n\
             500 R:4 {1000 + 500 * sin(tau * s / 4)}:8 R:2 3000:2\n",
    )
    .unwrap();
    let pts = lane(&song, Param::Cutoff, channel_of(&song, "lead"));
    // the start value, 8 beats at 128 steps a beat (both ends), then
    // the ramp from the expression's last value
    let gen: Vec<_> = pts.iter().filter(|(t, _)| (2.0..=6.0).contains(t)).collect();
    assert_eq!(gen.len(), 8 * 128 + 1);
    for (k, &&(t, v)) in gen.iter().enumerate() {
        let beat = 4.0 + k as f64 / 128.0;
        assert!((t - beat * 0.5).abs() < 1e-9);
        let want = 1000.0 + 500.0 * (std::f64::consts::TAU * (beat - 4.0) / 4.0).sin();
        assert!((v as f64 - want).abs() < 1e-3, "beat {beat}: {v} vs {want}");
    }
    // the ramp after it starts where the expression ended (1000 at s = 8)
    let ramp: Vec<_> = pts.iter().filter(|(t, _)| *t > 7.0).collect();
    assert!((ramp[0].1 - (1000.0 + 2000.0 / 64.0)).abs() < 1.0, "{:?}", ramp[0]);
    assert_eq!(ramp.last().unwrap().1, 3000.0);
}

#[test]
fn a_generative_lane_reads_seconds_through_a_tempo_lane_anywhere_in_the_file() {
    // the expression's lane comes first; the tempo lane that sets t is
    // below it (the scouting pass finds it)
    let song = parse_song(
        "track lead\nC4:16\nautomate lead.pan\n{t / 20}:16\n\
             automate bpm\n60 120:16\n",
    )
    .unwrap();
    let pts = lane(&song, Param::TrackPan, channel_of(&song, "lead"));
    // 16 beats from 60 to 120 bpm take 16 ln 2 = 11.09 s
    assert!((pts.last().unwrap().0 - 16.0 * 2f64.ln()).abs() < 0.01);
    for (secs, v) in pts {
        assert!((v as f64 - secs / 20.0).abs() < 1e-5, "t = {secs} read as {}", v * 20.0);
    }
    // `v` is the lane's value where the segment begins; `@N` is the
    // control rate in steps a beat
    let song = parse_song("track lead\nC4:4\nautomate lead.cutoff\n800 {v * (1 + p)}:4@4\n").unwrap();
    let pts = lane(&song, Param::Cutoff, channel_of(&song, "lead"));
    assert_eq!(pts.len(), 1 + 4 * 4 + 1);
    assert_eq!(pts[1].1, 800.0);
    assert_eq!(pts.last().unwrap().1, 1600.0);
}

#[test]
fn an_open_generative_segment_runs_to_the_end_and_chaos_is_repeatable() {
    let text = "track lead\nC4:24\nautomate lead.cutoff\n\
                    {2000 + 1500 * lorenz(t / 2)}\nautomate lead.resonance: \
                    {0.5 + 0.4 * logistic(b * 4, 3.9)} during B\nsection B 8..12\n";
    // the section is defined below its first use: refused, as always
    assert!(parse_song(text).is_err());
    let text = "section B 8..12\ntrack lead\nC4:24\nautomate lead.cutoff\n\
                    {2000 + 1500 * lorenz(t / 2)}\nautomate lead.resonance: \
                    {0.5 + 0.4 * logistic(b * 4, 3.9)} during B base 0\n";
    let (a, b) = (parse_song(text).unwrap(), parse_song(text).unwrap());
    let lead = channel_of(&a, "lead");
    let cut = lane(&a, Param::Cutoff, lead);
    assert_eq!(cut, lane(&b, Param::Cutoff, lead));
    // to the last note-off (beat 24 minus the gate's gap), the Lorenz
    // attractor's x inside its range
    let end = cut.last().unwrap().0;
    assert!(end > 11.5 && end <= 12.0, "ends at {end} s");
    assert!(cut.iter().all(|&(_, v)| (500.0..=3500.0).contains(&v)));
    let res = lane(&a, Param::Resonance, lead);
    // the map takes a new value each quarter beat; a held value sends
    // one event, so beats 8..12 carry about sixteen
    let inside: Vec<_> = res.iter().filter(|(t, _)| (4.0..6.0).contains(t)).collect();
    assert!((15..=20).contains(&inside.len()), "{} events", inside.len());
    assert!(inside.iter().all(|&&(_, v)| (0.5..=0.9).contains(&v)));
    assert_eq!(res.last().unwrap(), &(6.0, 0.0), "base comes back at the section's end");
}

#[test]
fn generative_lanes_refuse_what_they_cannot_do() {
    let bad = |text: &str, says: &str| {
        let e = parse_song(text).err().unwrap_or_default();
        assert!(e.contains(says), "{text:?} gave {e:?}");
    };
    bad("track a\nC4\nautomate a.cutoff\n{1000 + wobble(t)}:4\n", "unknown function");
    bad("track a\nC4\nautomate a.cutoff\n{1000 + t:4\n", "unmatched '{'");
    bad("track a\nC4\nautomate a.cutoff\n{v * 2}:4\n", "reads v");
    bad("track a\nC4\nautomate a.cutoff\n{1000} 500:4\n", "ends its lane");
    bad("track a\nC4\nautomate a.cutoff\n{log(b - 1)}:4\n", "at beat");
    bad("track a\nC4\nautomate bpm\n{100 + t}:4\n", "cannot read t");
    bad("track a\nC4\nautomate bpm\n{10}:4\n", "bpm must be");
    bad("track a\nC4\nautomate bpm\n{100 + b}\n", "needs a duration, e.g. {100 + b}:32");
    // out of range values clamp, with one warning for the segment
    let song = parse_song("track a\nC4\nautomate a.cutoff\n{30000 * p}:4\n").unwrap();
    assert_eq!(song.warnings.len(), 1, "{:?}", song.warnings);
    assert!(song.warnings[0].contains("clamped"));
    let top = lane(&song, Param::Cutoff, channel_of(&song, "a")).last().unwrap().1;
    assert_eq!(top, Param::Cutoff.accepts().1);
    // a phase lane takes one too: notes at beats 0..4 under a phase
    // of b / 16 play at 17/16 of their beats
    let song = parse_song("track a\nC4 C4 C4 C4 C4\nautomate a.phase\n{b / 16}:4\n").unwrap();
    let ons: Vec<f64> = song
        .events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
        .map(|e| e.time)
        .collect();
    for (k, on) in ons.iter().enumerate() {
        assert!((on - k as f64 * 0.5 * 17.0 / 16.0).abs() < 1e-6, "note {k} at {on} s");
    }
    bad("track a\nC4\nautomate a.phase\n{t / 8}:4\n", "cannot read t");
    bad("track a\nC4:8\nautomate a.phase\n{-2 * b}:4\n", "at beat");
    // the tempo itself can come from an expression of beats
    let song = parse_song("track a\nC4:8\nautomate bpm\n120 {120 + 60 * step(b - 4)}:8\n").unwrap();
    let off = song.events.iter().find(|e| matches!(e.kind, EventKind::NoteOff { .. })).unwrap();
    // 4 beats at 120 then about 4 at 180 (the gate's gap aside)
    assert!((off.time - (2.0 + 4.0 * 60.0 / 180.0)).abs() < 0.12, "note off at {}", off.time);
}

/// Every route at its extreme at once: FM 16 from a loud saw onto a
/// resonant saw, filter FM 8 octaves, a full ring modulator, and two
/// tracks feeding each other at gain 2 with no delay through full
/// drive and a 12 dB treble boost. Nothing goes non-finite and the mix
/// stays bounded (the feeds' own ceilings are xmod.rs's tests).
#[test]
fn every_route_at_its_extreme_stays_finite_and_bounded() {
    let song = parse_song(
        "track src vel=1 gain=0\nC3:4\n\
             track a fm_from=src fm=16 filter_fm_from=src filter_fm=8 \
             ringmod_from=src ringmod=1 feed_from=b feed=2 feed_time=0 dist=1 eq_high=12\nC4:4\n\
             track b filter_fm_from=a filter_fm=-8 feed_from=a feed=2 \
             feed_time=0 feed_limit=0 dist=1\nG4:4\n\
             automate src.waveform\n2\nautomate a.waveform\n2\nautomate b.waveform\n2\n\
             automate a.resonance\n4\nautomate b.resonance\n4\n",
    )
    .unwrap();
    let mut peak = 0.0f32;
    for (l, r) in render_offline(&song, 48_000.0) {
        assert!(l.is_finite() && r.is_finite());
        peak = peak.max(l.abs()).max(r.abs());
    }
    assert!(peak > 0.01 && peak < 4.0, "peak {peak}");
}

/// A fast lane on a track's gain (a 4 Hz sine at 120 bpm) moves in
/// 1/128-beat steps: the staircase would put sidebands 256 Hz either
/// side of the tone, and the knob smoothing leaves them far below the
/// lane's own 4 Hz sidebands.
#[test]
fn a_fast_generative_lane_leaves_no_zipper() {
    let song = parse_song(
        "bpm 120\ntrack a patch=deepsine vel=0.8\nA4:12\nautomate a.gain\n\
             {1 + 0.5 * sine(b * 2)}:12\n",
    )
    .unwrap();
    let sr = 48_000.0f64;
    let x: Vec<f32> = render_offline(&song, sr as f32).map(|(l, r)| 0.5 * (l + r)).collect();
    let seg = &x[(1.0 * sr) as usize..(5.0 * sr) as usize];
    let at = |f: f64| {
        let w = std::f64::consts::TAU * f / sr;
        let (c, mut s1, mut s2) = (2.0 * w.cos(), 0.0f64, 0.0f64);
        for (i, &v) in seg.iter().enumerate() {
            let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / seg.len() as f64).cos();
            let s0 = v as f64 * hann + c * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        s1 * s1 + s2 * s2 - c * s1 * s2
    };
    let carrier = at(440.0);
    let am = 10.0 * (at(444.0) / carrier).log10();
    let zipper = 10.0 * (at(440.0 + 256.0).max(at(440.0 - 256.0)) / carrier).log10();
    assert!(am > -20.0, "the lane's own sidebands should be strong: {am:.1} dB");
    assert!(zipper < -65.0, "zipper sidebands at {zipper:.1} dB");
}

#[test]
fn routes_resolve_by_name_and_refuse_what_cannot_be_driven() {
    use crate::xmod::{Dest, Route};
    // a source defined below its listener, and a track feeding itself
    let song = parse_song(
        "track lead fm_from=mod fm=2 feed_from=lead feed=0.5\nC4:4\n\
             track mod gain=0\nG2:4\n",
    )
    .unwrap();
    let (lead, modu) = (channel_of(&song, "lead"), channel_of(&song, "mod"));
    assert!(song.mix.routes.contains(&Route { dest: Dest::Fm, src: modu, dst: lead }));
    assert!(song.mix.routes.contains(&Route { dest: Dest::Feed, src: lead, dst: lead }));
    assert_eq!(song.mix.routes.len(), 2);
    // a kit board takes ring and feed, but has no oscillator to FM
    assert!(parse_song("track beat kit=909 ringmod_from=lead ringmod=1\nBD\ntrack lead\nC4\n").is_ok());
    assert!(parse_song("track beat kit=909 fm_from=lead\nBD\ntrack lead\nC4\n").is_err());
    assert!(parse_song("track lead fm_from=nobody\nC4\n").is_err());
    assert!(parse_song("track lead fm_from=lead fm_from=lead\nC4\n").is_err());
    // a depth with nothing to listen to, on the line or in a lane
    assert!(parse_song("track lead fm=2\nC4\n").is_err());
    assert!(parse_song("track lead\nC4\nautomate lead.feed\n0 1:4\n").is_err());
    assert!(parse_song("track lead fm_from=lead\nC4\nautomate lead.fm\n0 2:4\n").is_ok());
    // a route belongs to the track it drives, never the bus
    assert!(parse_song("track lead fm_from=lead\nC4\nautomate fm\n0 2:4\n").is_err());
}

#[test]
fn a_muted_modulator_is_heard_only_through_the_track_it_drives() {
    let take = |route: &str| {
        let text = format!(
            "automate reverb_wet\n0\ntail 0.1\n\
                 track mod gain=0\nD3:2\ntrack lead {route}\nA4:2\n"
        );
        parse_song(&text).unwrap()
    };
    let stem = |song: &Song, name: &str| {
        render_offline_solo(song, 48000.0, Some(channel_of(song, name))).collect::<Vec<(f32, f32)>>()
    };
    let energy = |x: &[(f32, f32)]| x.iter().map(|&(l, r)| (l * l + r * r) as f64).sum::<f64>();
    let (plain, fm) = (take(""), take("fm_from=mod fm=4"));
    // the modulator's own stem is silent, yet the lead's stem carries
    // its FM: a stem bounce keeps every route
    assert!(energy(&stem(&fm, "mod")) < 1e-9 * energy(&stem(&fm, "lead")));
    let (a, b) = (stem(&plain, "lead"), stem(&fm, "lead"));
    let diff: f64 = a.iter().zip(&b).map(|(x, y)| ((x.0 - y.0) as f64).powi(2)).sum();
    assert!(diff > 0.1 * energy(&a), "the FM barely moved the lead: {diff}");
}

/// A song has a tempo and the engine is told: once if it holds, and at every
/// step of the grid where it moves.
#[test]
fn every_song_sends_its_tempo() {
    let clocks = |text: &str| -> Vec<(f64, f64)> {
        let song = parse_song(text).unwrap();
        let clock = |e: &SongEvent| match e.kind {
            EventKind::Clock { beat, bpm } => Some((beat, bpm)),
            _ => None,
        };
        song.events.iter().filter_map(clock).collect()
    };
    assert_eq!(clocks("bpm 100\ntrack a\nC4:4\n"), [(0.0, 100.0)]);
    assert_eq!(clocks("bpm 100\ntrack a shape=x.\n>2 C4:4\n"), [(0.0, 100.0)]);
    // a beat at 100, a beat up to 140 in 32 steps, and 140 from there
    let ramp = clocks("bpm 100\nautomate bpm\n100 R:1 140:1\ntrack a\nC4:4\n");
    assert_eq!(ramp.len(), 1 + 32 + 1, "{ramp:?}");
    assert_eq!((ramp[0], ramp[33]), ((0.0, 100.0), (2.0, 140.0)));
    assert!(ramp.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
}

/// The clock slips in between a song's events and moves none of them: an off
/// that ends a key right before its re-strike stays behind the knobs of its
/// beat, where a sort would not leave it.
#[test]
fn the_clock_moves_no_other_event() {
    let off = EventKind::NoteOff { note: 60, channel: 1 };
    let on = |note| EventKind::NoteOn { note, velocity: 0.5, channel: 1 };
    let knob = EventKind::Param { param: Param::Cutoff, value: 900.0, channel: 1 };
    let events: Vec<RawEvent> =
        vec![(0.0, 2, on(60)), (1.0, 1, knob), (1.0, 2, on(64)), (1.0, 0, off), (1.0, 2, on(60)), (3.0, 0, on(1))];
    // 120 for a beat, then up to 121
    let grid: Vec<f32> = (0..200).map(|i| if i <= 32 { 120.0 } else { 121.0 }).collect();
    let all = with_tempo(events.clone(), &grid, 3.0);
    let is_clock = |e: &RawEvent| matches!(e.2, EventKind::Clock { .. });
    let at: Vec<usize> = (0..all.len()).filter(|&i| is_clock(&all[i])).collect();
    // at the downbeat, before the first note; at beat 1, behind the knob and
    // before the notes; and a step later, where the tempo has arrived
    assert_eq!(at, [0, 3, 7]);
    let rest: Vec<RawEvent> = all.into_iter().filter(|e| !is_clock(e)).collect();
    assert_eq!(format!("{rest:?}"), format!("{events:?}"));
}

#[test]
fn a_shape_is_checked() {
    assert!(parse_song("track a shape=x?\nC4\n").is_err());
    assert!(parse_song("track a shape_beats=2\nC4\n").is_err());
}

/// One swing a beat at 140 BPM: the filter is open in the middle of the
/// fourth beat and shut at its end. An engine that never heard the song's
/// tempo counts at 120 and has it the other way round.
#[test]
fn an_lfo_in_beats_keeps_the_tempo_of_the_song() {
    let text = "bpm 140\nautomate reverb_wet\n0\nautomate echo\n0\ntrack a\nC4:8\n\
                set a.sustain=1 a.cutoff=300 a.lfo_filter=4 a.lfo_per_beat=1\n";
    let song = parse_song(text).unwrap();
    let frames: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
    let around = |beat: f64| {
        let at = beat * 60.0 / 140.0;
        frames_rms(&frames, at - 0.02, at + 0.02, 48000.0)
    };
    let (open, shut) = (around(3.5), around(4.0));
    assert!(20.0 * (open / shut).log10() > 10.0, "open {open}, shut {shut}");
}

/// A patch with an LFO in beats, on the keys over a song that has nothing of
/// the kind, swings at the song's tempo.
#[test]
fn keys_over_a_song_keep_its_tempo() {
    let mut vm = VoiceManager::new(48_000.0, 4);
    let song = parse_song("bpm 140\ntrack a\n>12 C2:1\n").unwrap();
    let mut player = Player::new(&mut vm, song);
    for (param, value) in [
        (Param::ReverbWet, 0.0),
        (Param::Sustain, 1.0),
        (Param::Cutoff, 300.0),
        (Param::LfoFilter, 4.0),
        (Param::LfoPerBeat, 1.0),
    ] {
        param.apply(&mut vm, value);
    }
    // the silence before the downbeat, then a key with it
    for _ in 0..=(LEAD_IN_S * 48_000.0) as usize {
        player.step(&mut vm);
        vm.render_next();
    }
    vm.note_on(60, 0.8);
    let frames: Vec<(f32, f32)> = (0..2 * 48_000)
        .map(|_| {
            player.step(&mut vm);
            vm.render_next()
        })
        .collect();
    let around = |beat: f64| {
        let at = beat * 60.0 / 140.0;
        frames_rms(&frames, at - 0.02, at + 0.02, 48_000.0)
    };
    let (open, shut) = (around(3.5), around(4.0));
    assert!(20.0 * (open / shut).log10() > 10.0, "open {open}, shut {shut}");
}

/// A trance gate opens and shuts on the beat grid.
#[test]
fn a_trance_gate_follows_the_beat() {
    // 120 bpm: a sixteenth is 0.125 s; `x.` opens the first and shuts
    // the second of each pair
    let text = "automate reverb_wet\n0\nautomate echo\n0\ntrack a shape=x.\nC4:8\n";
    let song = parse_song(text).unwrap();
    let frames: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
    let open = frames_rms(&frames, 0.51, 0.62, 48000.0);
    let shut = frames_rms(&frames, 0.64, 0.74, 48000.0);
    assert!(
        20.0 * (shut / open).log10() < -40.0,
        "gate shut only {:.1} dB",
        20.0 * (shut / open).log10()
    );
}

#[test]
fn strip_inserts_and_the_strip_compressor_are_addressable() {
    let head = "track d kit=909 comp=-20 comp_ratio=2 comp_makeup=3 dist=0.3 dist_mode=2 \
                    eq_low=-4 eq_mid_freq=400\nBD\n";
    for lane in [
        "d.comp_ratio",
        "d.comp_attack",
        "d.dist",
        "d.eq_high",
        "d.flt_mode",
        "d.flt_cutoff",
        "d.flt_q",
        "d.flt_drive",
        "d.flt_mix",
        "d.shape_depth",
        "d.duck_hold",
    ] {
        assert!(
            parse_song(&format!("{head}automate {lane}\n1\n")).is_ok(),
            "{lane} refused"
        );
    }
    // the bus compressor's IN switch has no strip meaning
    assert!(parse_song(&format!("{head}automate d.comp_in\n1\n")).is_err());
    // unscoped, master controls
    assert!(parse_song(&format!("{head}automate limit\n-8\nautomate clip\n3\n")).is_ok());
}

/// A strip insert with memory hears the track's summed voices once a
/// sample. Run per voice card, a sample-rate reducer at 29.6 kHz held
/// one card's sample for all eight cards of a chord and raised the
/// track 2.5 dB; on the summed chord it is all but transparent, as it
/// is on one signal.
#[test]
fn strip_inserts_hear_the_whole_chord() {
    let take = |opts: &str| -> Vec<(f32, f32)> {
        let text = format!(
            "tail 0.1\nautomate reverb_wet\n0\nautomate echo\n0\n\
                 track p patch=superwall {opts}\n[F3 G#3 C4 F4]:4\n"
        );
        render_offline(&parse_song(&text).unwrap(), 48000.0).collect()
    };
    let rms = |f: &[(f32, f32)]| {
        (f.iter().map(|&(l, r)| (l * l + r * r) as f64).sum::<f64>() / f.len() as f64).sqrt()
    };
    let plain = rms(&take(""));
    let held = rms(&take("dist=0.1 dist_mode=4"));
    let db = 20.0 * (held / plain).log10();
    assert!(db.abs() < 0.2, "a near-transparent hold moved the chord {db:+.2} dB");
}

/// A strip's EQ on a chord is the plain chord put through that EQ once
/// a sample: the filter hears the channel's summed voice cards, not
/// each card in turn. Only the master's tanh, 40 dB down, separates the
/// two, over the first quarter second (later the supply's load, which
/// follows the output level, drifts the voices apart).
#[test]
fn a_strip_eq_on_a_chord_is_the_eq_run_once_on_the_sum() {
    use crate::inserts::{Eq3, EqKnob};
    let take = |opts: &str| -> Vec<(f32, f32)> {
        let text = format!(
            "automate reverb_wet\n0\nautomate echo\n0\n\
                 track p patch=superwall gain=0.1 chorus_send=0 {opts}\n[F3 G#3 C4 F4]:4\n"
        );
        render_offline(&parse_song(&text).unwrap(), 48000.0)
            .take(12_000)
            .collect()
    };
    let plain = take("");
    let heard = take("eq_low=-12 eq_mid=12 eq_mid_q=2 eq_high=9");
    let mut eq = Eq3::new(48000.0);
    eq.set(EqKnob::LowGain, -12.0);
    eq.set(EqKnob::MidGain, 12.0);
    eq.set(EqKnob::MidQ, 2.0);
    eq.set(EqKnob::HighGain, 9.0);
    let (mut err, mut sig) = (0f64, 0f64);
    for (&(l, r), &(hl, hr)) in plain.iter().zip(&heard) {
        let (el, er) = eq.process(l, r);
        err += ((hl - el) as f64).powi(2) + ((hr - er) as f64).powi(2);
        sig += (hl as f64).powi(2) + (hr as f64).powi(2);
    }
    let db = 10.0 * (err / sig).log10();
    assert!(
        sig > 0.0 && db < -50.0,
        "the chord's EQ is {db:.1} dB off one EQ on the sum"
    );
}

#[test]
fn strip_filter_cuts_drum_highs_and_bypasses_cleanly_at_mix_zero() {
    let take = |opts: &str| -> Vec<(f32, f32)> {
        let text = format!(
            "tail 0.05\nautomate reverb_wet\n0\nautomate echo\n0\n                 track d kit=909 {opts}\nOH:2\n"
        );
        render_offline(&parse_song(&text).unwrap(), 48000.0).collect()
    };
    let rms = |f: &[(f32, f32)]| {
        (f.iter().map(|&(l, r)| (l * l + r * r) as f64).sum::<f64>() / f.len() as f64).sqrt()
    };
    let plain = take("");
    let bypassed = take("flt_mode=0 flt_cutoff=800 flt_mix=0");
    assert_eq!(plain, bypassed, "flt_mix=0 must match untouched track bit-for-bit");
    let closed = take("flt_mode=0 flt_cutoff=1500 flt_q=0.707");
    let db = 20.0 * (rms(&closed) / rms(&plain)).log10();
    assert!(db < -15.0, "LP24 at 1.5 kHz only cut OH by {db:.1} dB");
}

/// The master limiter's ceiling is the bounce's true peak (it hears what
/// lies between the samples, the DC blocker runs before it and no tanh
/// after), it lowers a dense loop's
/// crest, and a threshold first set mid-song lands without a dropout:
/// the song is armed at its downbeat.
#[test]
fn the_master_limiter_holds_its_ceiling_in_a_bounce() {
    let body = "track k kit=909\n(BD)x16\ntrack h kit=909\n(R:0.5 OH:0.5)x16\n\
                    track b patch=deepsine gain=2\n(F1:0.5 F2:0.5)x16\n";
    let take = |head: &str| -> Vec<(f32, f32)> {
        let song = parse_song(&format!("bpm 128\ntail 0.2\n{head}{body}")).unwrap();
        render_offline(&song, 48000.0).collect()
    };
    let peak = |f: &[(f32, f32)]| f.iter().fold(0f32, |m, &(l, r)| m.max(l.abs()).max(r.abs()));
    let rms = |f: &[(f32, f32)]| {
        (f.iter().map(|&(l, r)| (l * l + r * r) as f64).sum::<f64>() / (2 * f.len()) as f64)
            .sqrt() as f32
    };
    let crest = |f: &[(f32, f32)]| 20.0 * (peak(f) / rms(f)).log10();
    let plain = take("");
    let limited = take("automate limit\n-16\nautomate limit_ceiling\n-2\n");
    let ceiling = 10f32.powf(-2.0 / 20.0);
    assert!(peak(&limited) <= ceiling, "peak {} over {ceiling}", peak(&limited));
    let mut reader = crate::limiter::PeakReader::new();
    let true_peak = limited.iter().fold(0f32, |m, &(l, r)| m.max(reader.read(l, r)));
    let over = 20.0 * (true_peak / ceiling).log10();
    assert!(over.abs() < 0.05, "true peak {over:+.2} dB from the ceiling");
    assert!(
        crest(&limited) < crest(&plain) - 4.0,
        "crest {:.1} -> {:.1}",
        crest(&plain),
        crest(&limited)
    );
    // set at beat 4 (1.875 s): no run of silence where it lands
    let late = take("automate limit\n0 R:4 -16:0.01@step\n");
    let at = (4.0 * 60.0 / 128.0 * 48000.0) as usize;
    let quiet = late[at - 200..at + 400]
        .windows(24)
        .any(|w| w.iter().all(|&(l, r)| l == 0.0 && r == 0.0));
    assert!(!quiet, "engaging the limiter dropped a run of silence into the mix");
}

/// `limit_holds samples` reaches the limiter, which then comes that much
/// sooner, and is refused where nothing limits.
#[test]
fn a_song_can_have_its_samples_held_only() {
    let song = |lines: &str| parse_song(&format!("bpm 120\ntail 0\n{lines}\ntrack k kit=909\nBD:1\n"));
    let starts = |lines: &str| {
        let song = song(lines).unwrap();
        let at = render_offline(&song, 48000.0).position(|(l, _)| l != 0.0);
        at.unwrap()
    };
    let limit = "automate limit\n-6";
    assert_eq!(starts(&format!("limit_holds samples\n{limit}")) + crate::limiter::LATE, starts(limit));
    // (a limiter that only an expression turns up is one)
    assert!(song("limit_holds samples\nautomate limit\n0 {-6}:1").is_ok());
    let refused = |lines: &str| song(lines).err().unwrap_or_default();
    assert!(refused("limit_holds samples").contains("nothing limits this song"));
    assert!(refused(&format!("limit_holds peaks\n{limit}")).contains("takes `samples`"));
}

/// A note that finds all 64 cards sounding cuts one, and the bounce
/// says so: once per track that lost sound, with the time.
#[test]
fn the_voice_cap_warns_once_per_track_with_the_time() {
    let notes: Vec<String> = (30..100).map(|n| n.to_string()).collect();
    let text = format!(
        "bpm 120\ntrack pad\n[{}]:2\ntrack lead\nR:1 C5:1\n",
        notes.join(" ")
    );
    let song = parse_song(&text).unwrap();
    let mut r = render_offline(&song, 48000.0);
    for _ in r.by_ref().take(48000) {}
    let w = r.steal_warnings();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].contains("track 'pad' lost a held note at 0.00 s")
            && w[0].contains("7 held notes"),
        "{}",
        w[0]
    );
    // a song inside the cap warns nothing
    let song = parse_song("track pad\n[C4 E4 G4]:2\n").unwrap();
    let mut r = render_offline(&song, 48000.0);
    for _ in r.by_ref().take(4800) {}
    assert!(r.steal_warnings().is_empty());
}

/// comp_ratio is the ratio N:1 with a real range, on a strip and on
/// the bus; values outside 1..20 are clamped with a warning.
#[test]
fn comp_ratio_is_the_ratio() {
    let song = parse_song(
        "track d kit=909 comp=-20 comp_ratio=6\nBD\nautomate comp_ratio\n20\n",
    )
    .unwrap();
    assert!(song.warnings.is_empty(), "{:?}", song.warnings);
    let ratios: Vec<f32> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param { param: Param::CompRatio, value, .. } => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(ratios, vec![6.0, 20.0]);
    let under = parse_song("track d kit=909\nBD\nautomate comp_ratio\n0\n").unwrap();
    assert_eq!(under.warnings.len(), 1);
    assert!(under.warnings[0].contains("comp_ratio 0 clamped to 1"), "{:?}", under.warnings);
    let over = parse_song("track d kit=909\nBD\nautomate comp_ratio\n30\n").unwrap();
    assert!(over.warnings[0].contains("comp_ratio 30 clamped to 20"), "{:?}", over.warnings);
}

/// A group bus sums its tracks' strips into a strip of its own: the
/// bus's fader moves the group and leaves other tracks alone; its
/// shaper gates the group on the sixteenths; a member's stem goes
/// through its bus and the bus's stem is the group.
#[test]
fn a_bus_carries_its_tracks_through_its_strip() {
    use crate::voice_manager::{BUS_CHANNEL_BASE, MIX_CHANNEL};
    let base = "bpm 120\ntail 0\ntrack pad\n[C4 E4 G4]:4\ntrack bass\nC2:4\n\
                    track lead\nC5:4\nautomate reverb_wet\n0\nautomate chorus_mix\n0\n";
    let render = |text: &str, solo: Option<u16>| -> Vec<(f32, f32)> {
        let song = parse_song(text).unwrap();
        render_offline_solo(&song, 48000.0, solo).take(96000).collect()
    };
    let plain = render(base, None);
    // unity bus: the same mix (summed in another order)
    let unity = render(&format!("{base}bus music tracks=pad,bass\n"), None);
    let err = plain
        .iter()
        .zip(&unity)
        .map(|(a, b)| (a.0 - b.0).abs().max((a.1 - b.1).abs()))
        .fold(0.0f32, f32::max);
    assert!(err < 1e-5, "unity bus off by {err}");
    // the bus fader at 0: only the lead is left, exactly its stem
    let song = parse_song(&format!("{base}bus music tracks=pad,bass gain=0\n")).unwrap();
    assert_eq!(song.mix.buses, vec![(BUS_CHANNEL_BASE, vec![1, 2])]);
    let shut = render(&format!("{base}bus music tracks=pad,bass gain=0\n"), None);
    let lead = render(base, Some(3));
    let err = shut
        .iter()
        .zip(&lead)
        .map(|(a, b)| (a.0 - b.0).abs())
        .fold(0.0f32, f32::max);
    assert!(err < 1e-6, "a muted bus leaves the lead alone: {err}");
    // a member's stem goes through its bus, and the bus's is the group
    let pad = render(&format!("{base}bus music tracks=pad,bass gain=0\n"), Some(1));
    assert!(pad.iter().all(|f| f.0 == 0.0), "the pad's stem is muted with its bus");
    let group = render(&format!("{base}bus music tracks=pad,bass\n"), Some(BUS_CHANNEL_BASE));
    // (the master chain is not linear, so the group is the mix with
    // the lead's fader down, not the sum of two stems)
    let pad_bass = render(&base.replace("track lead", "track lead gain=0"), None);
    let err = group
        .iter()
        .zip(&pad_bass)
        .map(|(a, b)| (a.0 - b.0).abs())
        .fold(0.0f32, f32::max);
    assert!(err < 1e-5, "the bus stem is its tracks: {err}");
    // a step gate on the bus: shut sixteenths drop to silence while
    // the lead plays on
    let gated = render(&format!("{base}bus music tracks=pad,bass shape=x.x.x.x.\n"), None);
    let open = frames_rms(&gated, 0.27, 0.36, 48000.0);
    let shut = frames_rms(&gated, 0.40, 0.48, 48000.0);
    let lead_shut = frames_rms(&lead, 0.40, 0.48, 48000.0);
    assert!(open > 2.0 * shut, "open {open} shut {shut}");
    assert!((shut - lead_shut).abs() < 0.05 * lead_shut, "shut {shut} lead {lead_shut}");
    // `bus mix` gates the whole two-track, lead included
    let mixed = render(&format!("{base}bus mix shape=x.x.x.x.\n"), None);
    assert!(frames_rms(&mixed, 0.40, 0.48, 48000.0) < 1e-4);
    assert!(frames_rms(&mixed, 0.27, 0.36, 48000.0) > 0.01);
    let song = parse_song(&format!("{base}bus mix shape=x.x.x.x.\n")).unwrap();
    assert_eq!(song.mix.buses, vec![(MIX_CHANNEL, vec![])]);
}

/// `automate mix.stutter` is the mix-bus glitch, the same insert as
/// unscoped `automate stutter`.
#[test]
fn the_mix_bus_takes_the_glitch_lanes() {
    let base = "bpm 120\ntail 0\ntrack pad\n[C4 E4 G4]:4\nbus mix\n";
    let a = parse_song(&format!("{base}automate stutter\n0 >1 16 >2 0\n")).unwrap();
    let b = parse_song(&format!("{base}automate mix.stutter\n0 >1 16 >2 0\n")).unwrap();
    let ra: Vec<(f32, f32)> = render_offline(&a, 48000.0).take(96000).collect();
    let rb: Vec<(f32, f32)> = render_offline(&b, 48000.0).take(96000).collect();
    assert!(ra == rb);
}

/// `bus mix eq_low=` is a track's own EQ across the finished mix: after
/// every effect, ahead of the output stage and of the mix's own gate. At
/// 0 dB it is out.
#[test]
fn the_mix_bus_has_an_eq() {
    // (with the tape driven: the last effect that bends the sound)
    let base = "bpm 120\ntail 0\nautomate tape_drive\n0.5\n\
                track bass gain=0.5\nC2:4\ntrack lead gain=0.5\nC6:4\n";
    let render = |tail: &str| -> Vec<(f32, f32)> {
        let song = parse_song(&format!("{base}{tail}")).unwrap();
        render_offline(&song, 48000.0).take(96000).collect()
    };
    let plain = render("");
    assert!(plain == render("bus mix eq_low=0 eq_high=0\n"), "at 0 dB it is out");
    // the finished mix, taken back from the output stage's tanh, through
    // the same EQ by hand
    let mut eq = crate::inserts::Eq3::new(48000.0);
    eq.set(crate::inserts::EqKnob::LowGain, -9.0);
    eq.set(crate::inserts::EqKnob::HighGain, 4.0);
    let set = render("bus mix eq_low=-9 eq_high=4\n");
    let ridden = render("bus mix\nautomate mix.eq_low\n-9\nautomate mix.eq_high\n4\n");
    let mut moved = 0.0f32;
    for (i, (p, s)) in plain.iter().zip(&set).enumerate() {
        let (l, r) = eq.process(p.0.atanh(), p.1.atanh());
        let off = (l.tanh() - s.0).abs().max((r.tanh() - s.1).abs());
        assert!(off < 1e-5, "sample {i}: off by {off}");
        moved = moved.max((p.0 - s.0).abs());
    }
    assert!(moved > 0.01, "and it does something: {moved}");
    assert!(set == ridden, "a lane turns the same knob");
    // a shut gate stays shut: at 30 Hz the EQ would ring on behind it
    let gated = render("bus mix eq_low=9 eq_low_freq=30 shape=x.x.x.x.\n");
    assert!(frames_rms(&gated, 0.40, 0.48, 48000.0) < 1e-4);
}

/// `ott=0` is out, `ott=` works ahead of the fader (so turning a track
/// down still turns it down), and a lane turns the same knob.
#[test]
fn ott_levels_a_track_ahead_of_its_fader() {
    let render = |options: &str, lane: &str| -> Vec<(f32, f32)> {
        let text = format!("bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack a {options}\nC2:4\n{lane}");
        render_offline(&parse_song(&text).unwrap(), 48000.0).take(96000).collect()
    };
    let level = |x: &[(f32, f32)]| 20.0 * frames_rms(x, 0.5, 1.5, 48000.0).log10();
    let plain = render("gain=0.1", "");
    assert!(plain == render("gain=0.1 ott=0", ""));
    let (up, down) = (render("gain=0.1 ott=1", ""), render("gain=0.05 ott=1", ""));
    assert!(up != plain);
    let fader = level(&up) - level(&down);
    assert!((fader - 6.02).abs() < 0.2, "half the fader is {fader:.2} dB");
    let ridden = render("gain=0.1", "automate a.ott\n1\n");
    assert!((level(&ridden) - level(&up)).abs() < 0.05);
}

/// `stereo_from=` keeps `stereo=` to the top of a track, or of a bus, and is
/// out at 0.
#[test]
fn stereo_from_reaches_a_track_and_a_bus() {
    let render = |track: &str, bus: &str| -> Vec<(f32, f32)> {
        let text = format!("bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack h kit=909 gain=0.2 {track}\nOH:2 OH:2\n{bus}");
        render_offline(&parse_song(&text).unwrap(), 48000.0).take(96000).collect()
    };
    let side = |x: &[(f32, f32)]| 10.0 * x.iter().map(|f| ((f.0 - f.1) as f64).powi(2)).sum::<f64>().log10();
    assert!(render("", "") == render("stereo_from=0", ""));
    let wide = render("stereo=1.3", "");
    assert!(wide == render("stereo=1.3 stereo_from=0", ""));
    let top = side(&render("stereo=1.3 stereo_from=9000", ""));
    let less = top - side(&wide);
    assert!((-20.0..-0.5).contains(&less), "the side fell by {less:.1} dB");
    let bus = side(&render("", "bus b tracks=h stereo=1.3 stereo_from=9000\n"));
    assert!((bus - top).abs() < 0.5, "a bus is {:.1} dB off", bus - top);
}

/// `deess=` turns a track down where it is sharp and leaves it where it is
/// not, and is out at 0.
#[test]
fn deess_reaches_the_strip() {
    let render = |track: &str, options: &str, notes: &str| -> Vec<(f32, f32)> {
        let text = format!("bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack a {track} gain=0.2 {options}\n{notes}\n");
        render_offline(&parse_song(&text).unwrap(), 48000.0).take(96000).collect()
    };
    let level = |x: &[(f32, f32)]| 20.0 * frames_rms(x, 0.0, 1.9, 48000.0).log10();
    let hats = render("kit=909", "", "OH:2 OH:2");
    assert!(hats == render("kit=909", "deess=0", "OH:2 OH:2"));
    let less = level(&render("kit=909", "deess=6", "OH:2 OH:2")) - level(&hats);
    assert!((-8.0..-4.0).contains(&less), "open hats: {less:.1} dB");
    let bass = level(&render("", "deess=9", "C2:4")) - level(&render("", "", "C2:4"));
    assert!(bass.abs() < 0.05, "a bass: {bass:.2} dB");
}

/// `mono_below=` narrows a wide track's low end, and is out at 0.
#[test]
fn mono_below_reaches_the_strip() {
    let render = |options: &str| -> Vec<(f32, f32)> {
        let text = format!("bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack a gain=0.2 stereo=2 {options}\nC2:4\n");
        render_offline(&parse_song(&text).unwrap(), 48000.0).take(96000).collect()
    };
    let side = |x: &[(f32, f32)]| x[24000..].iter().map(|f| ((f.0 - f.1) as f64).powi(2)).sum::<f64>();
    let wide = render("");
    assert!(wide == render("mono_below=0"));
    let less = 10.0 * (side(&render("mono_below=2000")) / side(&wide)).log10();
    assert!(less < -10.0, "the side fell by {less:.1} dB");
}

/// `mono_below=` switched in and out under a long bow: what it takes out of
/// the side comes and goes gradually. (A violin plays no notes as the desk
/// counts them, and its strip took every move for one before the first
/// sound. In numpy, the largest step is under 0.08 of the most it takes when
/// it glides, and over 0.24 when it jumps.)
#[test]
fn mono_below_moves_without_a_click_under_a_violin() {
    let side = |lane: &str| -> Vec<f32> {
        let text = format!(
            "bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack v violin=strad gain=0.5 stereo=2\nR:1 G3:9d\n{lane}"
        );
        render_offline(&parse_song(&text).unwrap(), 48000.0).take(240_000).map(|(l, r)| l - r).collect()
    };
    let most = |x: &[f32]| x.iter().fold(0.0, |m: f32, v| m.max(v.abs()));
    let plain = side("");
    let moved = side("automate v.mono_below\n300 >3 0 >4 300 >5 0 >6 300 >7 0 >8 300 >9 0\n");
    let taken: Vec<f32> = plain.iter().zip(&moved).map(|(a, b)| a - b).collect();
    assert!(most(&taken) > 0.1 * most(&plain), "it takes {} of {}", most(&taken), most(&plain));
    let steps: Vec<f32> = taken.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(most(&steps) < 0.15 * most(&taken), "a step of {} in {}", most(&steps), most(&taken));
}

/// What a bus line refuses, each with a reason.
#[test]
fn bus_lines_say_what_is_wrong() {
    let base = "track pad\nC4\ntrack kick kit=909\nBD\n";
    for (tail, want) in [
        ("bus music tracks=pad,nope\n", "no track named 'nope'"),
        ("bus a tracks=pad\nbus b tracks=pad\n", "'pad' is already on bus a"),
        ("bus a tracks=pad\nbus b tracks=a\n", "'a' is a bus"),
        ("bus music tracks=pad\nC4\n", "a bus plays no notes"),
        ("bus music\n", "bus music needs its tracks"),
        ("bus mix tracks=pad\n", "takes no tracks="),
        ("bus mix pan=0.3\n", "bus mix takes gain, the EQ, the duck and the shape"),
        ("bus music tracks=pad cutoff=300\n", "unknown bus option 'cutoff=300'"),
        ("bus music tracks=pad\nautomate music.cutoff\n300\n", "is a bus"),
        ("bus mix\nautomate mix.pan\n0.3\n", "is the whole mix"),
        ("bus music tracks=pad duck=0.5 duck_from=music\n", "'music' is a bus"),
        ("bus pad tracks=kick\n", "already names a track"),
    ] {
        let e = parse_song(&format!("{base}{tail}")).err().unwrap_or_default();
        assert!(e.contains(want), "{tail:?}: {e}");
    }
    // a bus keyed off a kick ducks the group on every hit
    let song =
        parse_song(&format!("{base}bus music tracks=pad duck=0.8 duck_from=kick.BD\n")).unwrap();
    assert_eq!(song.mix.duck_keys.len(), 1);
}

/// A seek (`>N`) moves the cursor on a synth track exactly as on a
/// kit track, and on automation lanes; `->N` is not a seek, and every
/// lane's error says how to write one.
#[test]
fn seeks_are_the_same_on_every_lane() {
    for text in [
        "track s\nC4 ->4 D4\n",
        "track k kit=909\nBD ->4 SD\n",
        "track s\nC4:8\nautomate s.cutoff\n500 ->4 900\n",
    ] {
        let e = parse_song(text).err().unwrap_or_default();
        assert!(e.contains("unknown token '->4'; a time seek is written >4"), "{text:?}: {e}");
    }
    let ons = |text: &str| -> Vec<(f64, u8)> {
        parse_song(text)
            .unwrap()
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn { note, .. } => Some((e.time, note)),
                _ => None,
            })
            .collect()
    };
    for seek in [">4"] {
        let synth = ons(&format!("bpm 120\ntrack s\nC4 {seek} D4 >1 E4\n"));
        let kit = ons(&format!("bpm 120\ntrack k kit=909\nBD {seek} SD >1 CH\n"));
        let times = |v: &[(f64, u8)]| v.iter().map(|e| e.0).collect::<Vec<_>>();
        assert_eq!(times(&synth), vec![0.0, 0.5, 2.0], "{seek}");
        assert_eq!(times(&synth), times(&kit), "{seek}");
        let lane = parse_song(&format!("track s\nC4:8\nautomate s.cutoff\n500 {seek} 900\n"))
            .unwrap();
        let at: Vec<f64> = lane
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Param { param: Param::Cutoff, .. }))
            .map(|e| e.time)
            .collect();
        assert_eq!(at, vec![0.0, 2.0], "{seek}");
    }
}

/// `duck_at=` lists the beats a strip ducks on (beats, sections and
/// `A..B/S` ranges); a listed strip ignores the kick unless
/// `duck_from=` asks for it.
#[test]
fn duck_at_dips_on_the_listed_beats() {
    let hits = |spec: &str| {
        let mut sections = std::collections::HashMap::new();
        sections.insert("DROP".to_string(), (8.0, 10.0));
        parse_hit_list(spec, &sections, &Default::default())
    };
    assert_eq!(hits("4,1,2.5").unwrap(), vec![1.0, 2.5, 4.0]);
    assert_eq!(hits("0..2/0.5").unwrap(), vec![0.0, 0.5, 1.0, 1.5]);
    assert_eq!(hits("DROP..DROP.end,3,3").unwrap(), vec![3.0, 8.0, 9.0]);
    assert!(hits("4..2").unwrap_err().contains("ends before it starts"));
    assert!(hits("0..4/0").unwrap_err().contains("step above 0"));
    assert!(hits("NOPE").unwrap_err().contains("not a beat or a defined section"));
    let base = "bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack kick kit=909 gain=0\n\
                    BD BD BD BD BD BD BD BD\n";
    let pad = |opts: &str| -> Vec<(f32, f32)> {
        let song = parse_song(&format!("{base}track pad {opts}\n[C4 E4 G4]:4\n")).unwrap();
        assert!(song.warnings.is_empty(), "{:?}", song.warnings);
        render_offline(&song, 48000.0).take(96000).collect()
    };
    let open = pad("");
    let listed = pad("duck=1 duck_release=0.05 duck_at=1.5,3");
    let kicked = pad("duck=1 duck_release=0.05");
    // just after beat 1.5 (0.75 s) and 3 (1.5 s): ducked; just after
    // the kicks on beats 1 and 2: not (and the kick-keyed strip is)
    let w = |x: &[(f32, f32)], t: f64| frames_rms(x, t + 0.004, t + 0.03, 48000.0);
    for t in [0.75, 1.5] {
        assert!(w(&listed, t) < 0.4 * w(&open, t), "listed hit at {t} s");
    }
    for t in [0.5, 1.0] {
        assert!(w(&listed, t) > 0.8 * w(&open, t), "no kick duck at {t} s");
        assert!(w(&kicked, t) < 0.4 * w(&open, t), "kick duck at {t} s");
    }
    let song = parse_song(&format!("{base}track pad duck_at=1\nC4\n")).unwrap();
    assert!(song.warnings[0].contains("never sets duck="), "{:?}", song.warnings);
    // a bus takes the list too
    let song = parse_song(&format!(
        "{base}track pad\nC4\nbus music tracks=pad duck=0.7 duck_at=0..4\n"
    ))
    .unwrap();
    let n = song.events.iter().filter(|e| matches!(e.kind, EventKind::DuckHit { .. })).count();
    assert_eq!(n, 4);
}

/// `duck_from=TRACK.onset` keys a duck off that track's audio: a
/// silent kick (gain=0 still drives it) dips the pad on each hit,
/// within a few milliseconds of where its note-ons would.
#[test]
fn an_onset_key_ducks_on_the_audio_hits() {
    let base = "bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack kick kit=909 gain=0\n\
                    R:0.5 BD BD BD\n";
    let render = |key: &str| -> Vec<(f32, f32)> {
        let song = parse_song(&format!(
            "{base}track pad duck=1 duck_release=0.05 duck_from={key}\n[C4 E4 G4]:4\n"
        ))
        .unwrap();
        assert!(song.warnings.is_empty(), "{:?}", song.warnings);
        render_offline(&song, 48000.0).take(96000).collect()
    };
    let by_onset = render("kick.onset");
    let by_note = render("kick");
    let open = render("kick.CH");
    let w = |x: &[(f32, f32)], t: f64| frames_rms(x, t + 0.006, t + 0.03, 48000.0);
    for t in [0.25, 0.75, 1.25] {
        assert!(w(&by_onset, t) < 0.4 * w(&open, t), "onset duck at {t} s");
        assert!(
            (w(&by_onset, t) - w(&by_note, t)).abs() < 0.05 * w(&open, t),
            "onset vs note key at {t} s"
        );
        // and not before the hit
        let pre = |x: &[(f32, f32)]| frames_rms(x, t - 0.03, t - 0.002, 48000.0);
        assert!(pre(&by_onset) > 0.8 * pre(&open), "early at {t} s");
    }
    // a bus can key off its audio, not its notes
    let ok = parse_song(&format!(
        "{base}track pad duck=0.5 duck_from=drums.onset\nC4\nbus drums tracks=kick\n"
    ));
    assert!(ok.is_ok(), "{:?}", ok.err());
    let e = parse_song(&format!(
        "{base}track pad duck=0.5 duck_from=drums\nC4\nbus drums tracks=kick\n"
    ))
    .err()
    .unwrap();
    assert!(e.contains("duck_from=drums.onset"), "{e}");
}

/// `duck_from=TRACK.level` keeps the others down for as long as a note
/// sounds, where `.onset` lets go after its start; and the deeper of two keys
/// counts, as ever.
#[test]
fn a_level_key_ducks_for_as_long_as_it_sounds() {
    // (a guide nobody hears holds a note from 1 s to 5 s)
    let render = |duck: &str| -> Vec<(f32, f32)> {
        let song = parse_song(&format!(
            "bpm 60\ngate 1\ntail 0\nautomate reverb_wet\n0\nautomate echo\n0\n\
             track guide gain=0\nR:1 C4:4 R:4\nautomate guide.release\n0.05\ntrack kick kit=909 gain=0\nR:3 BD R:5\n\
             track pad {duck} duck_release=0.1\n[C3 E3 G3]:9\n"
        ))
        .unwrap();
        assert!(song.warnings.is_empty(), "{:?}", song.warnings);
        render_offline(&song, 48000.0).collect()
    };
    let open = render("duck=0");
    let dip = |x: &[(f32, f32)], from: f64, to: f64| {
        20.0 * (frames_rms(x, from, to, 48000.0) / frames_rms(&open, from, to, 48000.0)).log10()
    };
    let near = |a: f32, b: f32, what: &str| assert!((a - b).abs() < 0.3, "{what}: {a:.2} dB, not {b:.2}");
    let level = render("duck=0.5 duck_from=guide.level duck_level=-60");
    near(dip(&level, 0.2, 0.9), 0.0, "before the note");
    near(dip(&level, 1.3, 2.0), -6.02, "early in the note");
    near(dip(&level, 4.0, 4.9), -6.02, "late in the note");
    near(dip(&level, 7.5, 8.5), 0.0, "long after it");
    let onset = render("duck=0.5 duck_from=guide.onset");
    near(dip(&onset, 4.0, 4.9), 0.0, "an onset key, late in the note");
    let both = render("duck=0.5 duck_from=kick.BD,guide.level@0.6 duck_level=-60 duck_hold=0.05");
    near(dip(&both, 2.0, 2.9), -3.1, "0.6 of the depth");
    near(dip(&both, 3.005, 3.045), -6.02, "the kick is deeper");
    near(dip(&both, 4.0, 4.9), -3.1, "0.6 again");
    for own in ["pad.level", "pad.onset"] {
        assert!(parse_song(&format!("track pad duck=0.5 duck_from={own}\nC4\n")).is_err(), "{own}");
    }
    // a level nothing reads: one warning, however often it is set
    for (key, told) in [("vox.level", 0), ("vox.onset", 1), ("vox", 1)] {
        let song = parse_song(&format!(
            "track vox\nC4\ntrack pad duck=0.5 duck_level=-30 duck_from={key}\nC4\n\
             automate pad.duck_level\n-30 -20:1\n"
        ))
        .unwrap();
        let n = song.warnings.iter().filter(|w| w.contains("duck_level=")).count();
        assert_eq!(n, told, "{key}: {:?}", song.warnings);
    }
}

/// A key with a band dips that part of the strip and leaves the rest, on a
/// track and on a group bus; and with nothing to dip the strip is as it was.
#[test]
fn a_key_with_a_band_dips_that_band() {
    let render = |bass: &str, bus: &str| -> Vec<(f32, f32)> {
        let song = parse_song(&format!(
            "bpm 60\ngate 1\ntail 0\nautomate reverb_wet\n0\nautomate echo\n0\n\
             track guide gain=0\nR:1 C4:4\n\
             track bass {bass}\nC2:5\nbus low tracks=bass {bus}\n"
        ))
        .unwrap();
        render_offline(&song, 48000.0).collect()
    };
    let plain = render("", "");
    let dip = |x: &[(f32, f32)]| {
        20.0 * (frames_rms(x, 2.0, 4.5, 48000.0) / frames_rms(&plain, 2.0, 4.5, 48000.0)).log10()
    };
    // (C2 is 65 Hz: nearly all of it is far under 2 kHz, and next to none over 8)
    for (key, more) in [("guide.level", "duck_level=-60"), ("guide", "duck_hold=2 duck_release=2")] {
        let duck = |band: &str| format!("duck=1 duck_from={key}:{band} {more}");
        let (low, high) = (duck("..2000"), duck("8000.."));
        for (bass, bus) in [(low.as_str(), ""), ("", low.as_str())] {
            let got = dip(&render(bass, bus));
            assert!(got < -8.0, "{key}, '{bass}' '{bus}': {got:.2} dB");
        }
        let got = dip(&render(&high, ""));
        assert!(got.abs() < 0.5, "{key} over 8 kHz: {got:.2} dB");
    }
    let idle = render("duck=0 duck_from=guide.level:..2000", "");
    let off: f64 = idle.iter().zip(&plain).map(|(a, b)| ((a.0 - b.0) as f64).powi(2) + ((a.1 - b.1) as f64).powi(2)).sum();
    assert!(off < 1e-10 * energy_of(&plain), "{off} of {}", energy_of(&plain));
}

/// The parts of a strip whose duck has bands: as deep as asked in the middle
/// of the band, half as far at the sides, and where a key without a band goes
/// deeper that one alone counts.
#[test]
fn a_split_duck_goes_as_deep_as_its_deepest_key() {
    use crate::inserts::SplitDuck;
    let voice = (800.0, 5000.0);
    // dB, for a tone in the middle (side = 1) or in the difference (-1)
    let gain = |range: (f32, f32), hz: f32, side: f32, all: f32, band: f32| {
        let mut split = SplitDuck::new(48000.0);
        split.split(range);
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for i in 0..24000 {
            let x = (i as f32 * hz / 48000.0 * std::f32::consts::TAU).sin();
            split.set_all(1.0 - all);
            split.dip(range, band);
            let (l, _) = split.process(x, side * x);
            if i >= 12000 {
                (a, b) = (a + (l * l) as f64, b + (x * x) as f64);
            }
        }
        10.0 * (a / b).log10() as f32
    };
    let near = |got: f32, want: f32, what: &str| assert!((got - want).abs() < 0.4, "{what}: {got:.2} dB, not {want}");
    near(gain(voice, 2000.0, 1.0, 0.0, 1.0), -10.6, "all of it, in the middle of the band");
    near(gain(voice, 100.0, 1.0, 0.0, 1.0), 0.0, "a bass under it");
    near(gain(voice, 2000.0, -1.0, 0.0, 1.0), -3.8, "half as far at the sides");
    // open at the bottom: the sides all the way (60 Hz under a 200 Hz slope)
    let kick = (0.0, 200.0);
    near(gain(kick, 60.0, 1.0, 0.0, 1.0), -10.8, "the bottom, in the middle");
    near(gain(kick, 60.0, -1.0, 0.0, 1.0), -10.8, "the bottom, at the sides");
    // not both on top of each other: 0.6 and 0.6 are 0.6, everywhere
    for hz in [100.0, 2000.0, 9000.0] {
        near(gain(voice, hz, 1.0, 0.6, 0.6), -7.96, "two keys as deep as each other");
        near(gain(voice, hz, 1.0, 0.6, 0.2), -7.96, "the band less deep");
    }
    // nothing down: the input, to the bit
    let mut split = SplitDuck::new(48000.0);
    split.split(voice);
    split.split((0.0, 200.0));
    for i in 0..4800 {
        let x = ((i * i) as f32 * 0.37).sin();
        split.set_all(1.0);
        split.dip(voice, 0.0);
        assert_eq!(split.process(x, 0.3 - x), (x, 0.3 - x));
    }
    // a sample that isn't a number is gone with the next one
    split.process(f32::NAN, f32::INFINITY);
    split.dip(voice, 1.0);
    let (l, r) = split.process(0.5, 0.5);
    assert!(l.is_finite() && r.is_finite(), "{l} {r}");
}

/// A level key on tones of a known level: all of the dip from `duck_level=`
/// up, half of it halfway down in dB, none at the bottom or in silence.
#[test]
fn a_level_key_reads_decibels() {
    use crate::inserts::LevelKey;
    let depth = |dbfs: f32| {
        let mut key = LevelKey::new(48000.0);
        let peak = 2f32.sqrt() * 10f32.powf(dbfs / 20.0);
        for i in 0..14400 {
            let x = peak * (i as f32 * 220.0 / 48000.0 * std::f32::consts::TAU).sin();
            key.step(x, x, -30.0);
        }
        key.depth
    };
    assert_eq!((depth(-20.0), depth(-29.0), depth(-60.0), depth(-200.0)), (1.0, 1.0, 0.0, 0.0));
    let half = depth(-30.0 - LevelKey::SPAN_DB / 2.0);
    assert!((half - 0.5).abs() < 0.02, "{half}");
    let mut key = LevelKey::new(48000.0);
    (0..64).for_each(|_| key.step(f32::NAN, 0.0, -30.0));
    assert_eq!(key.depth, 0.0);
}

/// The onset detector fires once per transient: on a drum hit, once
/// for a held tone's start, and never on silence or a steady level.
#[test]
fn the_onset_detector_fires_once_per_transient() {
    let sr = 48000.0;
    let mut d = crate::inserts::OnsetDetector::new(sr);
    let mut fired = Vec::new();
    for n in 0..96000usize {
        let t = n as f32 / sr;
        // a 220 Hz tone from 0.2 s to 1.2 s, and clicks at 1.5 and 1.8 s
        let mut x = if (0.2..1.2).contains(&t) {
            0.3 * (std::f32::consts::TAU * 220.0 * t).sin()
        } else {
            0.0
        };
        for c in [1.5f32, 1.8] {
            let k = t - c;
            if (0.0..0.05).contains(&k) {
                x += 0.5 * (-k / 0.008).exp() * (std::f32::consts::TAU * 80.0 * k).sin();
            }
        }
        if d.step(x) {
            fired.push(t);
        }
    }
    assert_eq!(fired.len(), 3, "{fired:?}");
    for (got, want) in fired.iter().zip([0.2f32, 1.5, 1.8]) {
        assert!((got - want).abs() < 0.003, "{fired:?}");
    }
}

/// A `bounce` of some tracks plays those alone: another track that plays along in
/// the song changes nothing in the reel, not even which voice cards are free for
/// it. One that ducks them still does.
#[test]
fn a_bounce_plays_only_its_tracks() {
    let reel = |other: &str, duck: &str| {
        let song = parse_song(&format!(
            "bpm 120\ntail 0.5\ntrack pad {duck}\nR:1 [C4 E4 G4]:3\ntrack other\n{other}\n\
             bounce b from 0..4 tracks=pad\ntrack mem sample=@b slice=1 vel=1\n>6 0\n"
        ));
        let data = song.unwrap().samplers[0].data.clone();
        data.left.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
    };
    let alone = reel("R:4", "");
    assert!(alone.len() == 96000 && alone.iter().any(|x| f32::from_bits(*x).abs() > 0.01));
    assert!(reel("[C2 G2 C3 G3]:4", "") == alone, "a track that isn't in the bounce is in the reel");
    let ducked = |other: &str| reel(other, "duck=0.5 duck_from=other");
    assert!(ducked("[C2 G2 C3 G3]:4") != ducked("R:4"), "the duck is gone");
}

/// A `bounce` whose tracks have been silent for half a minute starts there and not at
/// the first beat: the same notes, as loud as in the song. Where they play on, or
/// hold a note all that time, the reel is the song's own sound, sample by sample, and
/// so is a kit's: its hits, no two alike, are those it has when the song plays through.
#[test]
fn a_bounce_after_a_silence_starts_there() {
    let level = |x: &[f32]| (x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
    let mut unity = 0.0;
    for (tracks, early) in [("bell", 36), ("hum", 36), ("beat", 1), ("late", 1)] {
        let mut song = parse_song(&format!(
            "bpm 120\ntail 0.5\nautomate reverb_wet\n0.2\nautomate chorus_mode\n1\nautomate tape_wow\n0.4\n\
             automate tape_flutter\n0.4\nautomate tape_age\n0.6\nautomate tape_drive\n0.2 >20 0.4\ntrack hum\nC3:96\ntrack bell\n(C5:0.5 R:7.5)x12\n\
             track late piano\nC4:0.5 R:71.5 C3 E3 G3 B3 D4 F4 A4 C5 Bb3 Ab3 Gb3 Eb3 Db4 G4 E4 D3\n\
             track beat kit=break\n(BD CH SD OH)x2 R:64 (BD CH SD SD RD CH SD OH)x2\n\
             automate beat.bd_decay\n0.5 >4 0.7\n\
             bounce b from 72..88 tracks={tracks}\n\
             track mem sample=@b slice=1 vel=1\n>100 0\n"
        ))
        .unwrap();
        let heard = song.bounces[0].tracks.clone().unwrap();
        let (part, before) = part_to_bounce(&mut song, Some(&heard), 36 * 48000, 44 * 48000, 48000.0);
        assert_eq!(before, early * 48000, "{tracks}");
        assert!((end_seconds(&part) - early as f64 - 8.0).abs() < 1e-3, "{tracks} plays {} s", end_seconds(&part));

        // the same span in a render from the first beat
        let reel = song.samplers[0].data.left.clone();
        crate::audition::drop_unheard(&mut song, &heard);
        let whole: Vec<f32> =
            render_offline_set(&song, 48000.0, Some(heard.clone())).map(|x| x.0).skip(36 * 48000).take(reel.len()).collect();
        let up = level(&reel) / level(&whole);
        if tracks != "late" {
            let off = whole.iter().zip(&reel).map(|(w, r)| (*w as f64 * up - *r as f64).abs()).fold(0.0, f64::max);
            // (1e-4 is the rounding of the tape's head bump, see `a_deck_runs_on_unheard`)
            assert!(off < 3e-4, "{tracks} is {off} off the song's own sound");
            unity = up;
        }
        // and one thread runs it up as several do
        let on = |threads| render_offline_threads(&part, 48000.0, Some(heard.clone()), threads).take(72000);
        assert!(part.lead_s == 0.0 || on(1).eq(on(3)), "{tracks} hangs on the number of threads");
        // (sixteen notes, because a single one is louder or softer by chance)
        let db = 20.0 * (up / unity).log10();
        assert!(db.abs() < 0.5, "{tracks} is {db} dB off the song");
    }
}

/// `bounce` renders a span of the song to a reel; a sampler track
/// plays it (`sample=@NAME`) at the level it printed, and a slice
/// track's picks play its slices.
#[test]
fn a_bounce_replays_its_span_at_its_own_level() {
    let text = "bpm 120\ntail 0.5\nautomate reverb_wet\n0\ntrack pad\n[C4 E4 G4]:4\n\
                    bounce b from 0..4 tracks=pad\ntrack mem sample=@b slice=1 vel=1\n>6 0\n";
    let song = parse_song(text).unwrap();
    assert_eq!(song.bounces.len(), 1);
    let b = &song.bounces[0];
    assert_eq!((b.from_s, b.to_s, b.tracks.clone()), (0.0, 2.0, Some(vec![1])));
    assert_eq!(song.samplers[0].data.frames(), 96000);
    // the pick is one slice long: 4 beats from beat 6 (3 s), less the
    // gate's 80 ms
    let offs: Vec<f64> = song
        .events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::NoteOff { channel, .. } if channel != 1))
        .map(|e| e.time)
        .collect();
    assert!((offs[0] - 4.92).abs() < 1e-6, "{offs:?}");
    let out: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
    let first = frames_rms(&out, 0.2, 1.8, 48000.0);
    let again = frames_rms(&out, 3.2, 4.8, 48000.0);
    let db = 20.0 * (again / first).log10();
    assert!(db.abs() < 1.0, "the replay is {db} dB off the original");
    // and the track's own gain= still sets the replay's level
    let half = parse_song(&text.replace("slice=1 vel=1", "slice=1 vel=1 gain=0.5")).unwrap();
    let out: Vec<(f32, f32)> = render_offline(&half, 48000.0).collect();
    let db = 20.0 * (frames_rms(&out, 3.2, 4.8, 48000.0) / first).log10();
    assert!((db + 6.0).abs() < 1.0, "gain=0.5 replays {db} dB off the original");
}

/// Slice-track tokens: an index, `r`, `+S`/`-S`, `gD` (dB), `pP`, in
/// any order, with the note tokens' `:beats` `@vel` `~shift`; chords
/// pick several, `R` rests, and a pick lasts one slice by default.
#[test]
fn slice_tokens_pick_reverse_pitch_gain_and_pan() {
    let (picks, dur, vel, shift) = parse_slice_token("7r+3g-6p0.5:0.5@0.6~0.01", 16, 0.8).unwrap();
    assert_eq!(picks.len(), 1);
    let h = picks[0];
    assert_eq!((h.slice, h.reverse, h.semis, h.pan), (7, true, 3.0, 0.5));
    assert!((h.gain - 0.501).abs() < 0.001);
    assert_eq!((dur, vel, shift), (0.5, 0.6, 0.01));
    let (picks, dur, ..) = parse_slice_token("[2 9r-12]", 16, 0.8).unwrap();
    assert_eq!(picks.iter().map(|h| (h.slice, h.reverse, h.semis)).collect::<Vec<_>>(),
               vec![(2, false, 0.0), (9, true, -12.0)]);
    assert!(dur.is_nan(), "no duration: the track's slice length");
    let (picks, dur, ..) = parse_slice_token("R:2", 16, 0.8).unwrap();
    assert!(picks.is_empty() && dur == 2.0);
    assert!(parse_slice_token("16", 16, 0.8).unwrap_err().contains("past the last one"));
    assert!(parse_slice_token("3x", 16, 0.8).unwrap_err().contains("r reverses"));
    assert!(parse_slice_token("3g", 16, 0.8).unwrap_err().contains("number"));
    // on a track: picks default to one slice (a 4-beat bounce in 16
    // slices: a sixteenth each) and land as slice events
    let song = parse_song(
        "bpm 120\ntrack k kit=909\nBD BD BD BD\nbounce b from 0..4 tracks=k\n\
             track mem sample=@b slice=16\n>4 3 3 7 0r\n",
    )
    .unwrap();
    let ons: Vec<(f64, u16, bool)> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::SliceOn { hit, .. } => Some((e.time, hit.slice, hit.reverse)),
            _ => None,
        })
        .collect();
    assert_eq!(ons, vec![(2.0, 3, false), (2.125, 3, false), (2.25, 7, false), (2.375, 0, true)]);
}

/// What bounce and slice lines refuse, with a reason; and bounces
/// render in the order they need (a bounce of a track that plays
/// another bounce comes after it).
#[test]
fn bounces_render_in_order_and_refuse_cycles() {
    let base = "bpm 120\ntrack k kit=909\nBD BD BD BD\n";
    for (tail, want) in [
        ("track m sample=@nope slice=4\n0\n", "no `bounce nope from ...` line above"),
        ("bounce a 0..4\n", "needs its span"),
        ("bounce a from 4..2\n", "ends before it starts"),
        ("bounce a from 0..4 tracks=zz\n", "no track named 'zz'"),
        ("bounce a from 0..4\nbounce a from 0..2\n", "defined twice"),
        ("bounce a from 0..4\ntrack m sample=@a slice=4 chop=4\n0\n", "pick one"),
        ("bounce a from 0..4\ntrack m sample=@a stretch\nC4\n", "add slice=N"),
        ("bounce a from 0..4\ntrack m sample=@a slice=4\n0\n", "hears a track that plays it"),
        ("bounce a from 0..4\ntrack m sample=@a slice=4\n0 4\n", "past the last one"),
    ] {
        let e = parse_song(&format!("{base}{tail}")).err().unwrap_or_default();
        assert!(e.contains(want), "{tail:?}: {e}");
    }
    // b hears m, which plays a: a renders first, and b's reel is not
    // silent where m plays
    let song = parse_song(&format!(
        "{base}bounce a from 0..1 tracks=k\ntrack m sample=@a slice=1 vel=1\n>4 0\n\
             bounce b from 4..5 tracks=m\ntrack n sample=@b slice=1\n>8 0\n"
    ))
    .unwrap();
    let reel = &song.samplers[1].data;
    let peak = reel.left.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(peak > 0.05, "bounce b heard m playing bounce a: peak {peak}");
}

/// A piano track takes plain notes and its own knobs, renders, and
/// refuses other instruments' knobs and unknown presets.
#[test]
fn piano_track_parses_and_sounds() {
    let song = parse_song(
        "bpm 120\ntail 0.1\ntrack p piano=felt pno_tone=0.4 tuning=just\n[C4 E4]:0.5@0.6 G4+3c:0.5\nautomate p.pno_pedal\n0 1:0.5\n",
    )
    .unwrap();
    assert!(song.events.iter().any(|e| matches!(e.kind, EventKind::NoteOn { note: 67, .. })));
    let x = stem_of(&song, "p");
    assert!(x.iter().any(|v| v.0.abs() > 1e-3) && x.iter().all(|v| v.0.is_finite() && v.1.is_finite()));
    for bad in ["track p piano=toy\nC4\n", "track p piano str_decay=1\nC4\n", "track s string pno_tone=1\nC4\n"] {
        assert!(parse_song(bad).is_err(), "{bad}");
    }
}

#[test]
fn plate_track_parses_and_refuses_what_is_not_a_plates() {
    let song = parse_song("bpm 60\ntrack g aspect=1.5 plate=steel root=17hz plt_hard=0.3 excite_gain=2\nA1:4\nautomate g.plt_mode\n49\n").unwrap();
    match &song.instruments[0].kind {
        crate::physical::InstrumentKind::Plate(p) => {
            assert_eq!(p.aspect, 1.5);
            assert!((p.root.unwrap() - 17.0).abs() < 1e-9);
        }
        k => panic!("{:?}", k),
    }
    for bad in [
        "track g plate=tin\nA1\n",
        "track g plate str_pos=0.2\nA1\n",
        "track g string root=A1\nA1\n",
        "track g string plt_x=0.2\nA1\n",
        "track g plate aspect=9\nA1\n",
        "track g plate modes=4000\nA1\n",
    ] {
        assert!(parse_song(bad).is_err(), "{}", bad);
    }
}

#[test]
fn violin_track_parses_slurs_lanes_and_refuses_guitar_opts() {
    let song = parse_song(concat!(
        "bpm 90\n",
        "track v violin=strad vln_force=0.72 vln_pos=0.11 vln_vib_rate=5.8\n",
        "D4:1d F4:0.5L A4>C5:1.5Lv0.24 [D4 A4]:1u G3:0.5p R:0.5\n",
        "automate vln_vib\n",
        "0.0 0.0:1 0.25:2\n",
    ))
    .unwrap();
    assert_eq!(song.instruments.len(), 1);
    assert!(song.events.iter().any(|e| matches!(e.kind, EventKind::Violin { .. })));
    let bad = parse_song("bpm 90\ntrack v violin=strad capo=2\nA4\n").err().unwrap_or_default();
    assert!(bad.contains("guitar track"), "got: {bad}");
}

/// A panic in the middle of a song's note: every kind of track falls silent,
/// also one that would ring on (a pedal down, no damper, a one-shot, three
/// seconds of release), and its next note is heard.
#[test]
fn a_panic_silences_every_kind_of_track() {
    let hum: Vec<f32> = (0..48_000 * 5).map(|i| 0.5 * (i as f32 * 0.03).sin()).collect();
    let tape = write_fixture_wav("patina-panic-test.wav", 48_000, true, &hum);
    let sung = format!("vox wav={tape}");
    let shot = format!("sample={tape} root=A3 mode=oneshot release=3");
    let mut wrong = Vec::new();
    for (kind, lanes) in [
        ("", "automate pedal\n  1\nautomate x.release\n  3\n"),
        ("vox", ""),
        (sung.as_str(), "automate vox_dry\n  1\n"),
        (shot.as_str(), ""),
        ("additive release=3", ""),
        ("string=bow", ""),
        ("string=pluck str_mute=0 str_decay=10", ""),
        ("modal=gong modal_mute=0", ""),
        ("guitar=steel", ""),
        ("violin=strad", ""),
        ("cello players=2", ""),
        ("piano", "automate x.pno_pedal\n  1\n"),
        ("plate plt_mute=0", ""),
        ("synth=long", "synth long\n  out = sine(pitch)*env(1ms, 1ms, 1, 5s)\n"),
    ] {
        let notes = if kind == "vox" { "A3:3=AA1 A3:1=AA1" } else { "A3:3 A3:1" };
        let song = format!("bpm 120\nautomate reverb_wet\n  0\ntrack x {kind}\n  {notes}\n{lanes}");
        let mut vm = VoiceManager::new(48_000.0, 8);
        let mut player = Player::new(&mut vm, parse_song(&song).unwrap_or_else(|e| panic!("{kind}: {e}")));
        // Play on to `end` seconds into the song; the level of the last 0.1 s
        let mut t = 0usize;
        let mut play = |vm: &mut VoiceManager, end: f64| {
            let end = ((LEAD_IN_S + end) * 48_000.0) as usize;
            let mut sum = 0.0f64;
            while t < end {
                player.step(vm);
                let (l, r) = vm.render_next();
                if end - t <= 4800 {
                    sum += (l * l + r * r) as f64;
                }
                t += 1;
            }
            (sum / 9600.0).sqrt()
        };
        let before = play(&mut vm, 0.5);
        vm.panic();
        let (after, next) = (play(&mut vm, 1.4), play(&mut vm, 2.0));
        if !(before > 1e-4 && after < 0.03 * before && next > 0.2 * before) {
            wrong.push(format!("`{kind}`: {before:.5}, after the panic {after:.5}, its next note {next:.5}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// MIDI's all-notes-off is the player's. Some keyboards may send it at every
/// rest, and the song they play along with goes on, the same to the bit.
#[test]
fn all_notes_off_leaves_a_playing_song_alone() {
    const SONG: &str = "bpm 120\nautomate pedal\n  1\ntrack lead\n  A3:2 C4:2\n\
                        track glow additive release=1\n  A2:3 R:1\ntrack grand piano\n  E4:4\n";
    let hear = |notes_off: bool| {
        let mut vm = VoiceManager::new(48_000.0, 8);
        let mut player = Player::new(&mut vm, parse_song(SONG).unwrap());
        player.cue().store(true, Ordering::Relaxed);
        (0..96_000)
            .map(|i| {
                if notes_off && i % 12_000 == 6_000 {
                    vm.all_notes_off();
                }
                player.step(&mut vm);
                vm.render_next()
            })
            .collect::<Vec<_>>()
    };
    let alone = hear(false);
    assert!(alone.iter().any(|x| x.0.abs() > 0.01));
    assert!(hear(true) == alone, "it took something of the song's");
}

const GROAN: &str = "synth groan\n  push = 5 0..16\n  attack = 9ms\n  out = saw(pitch) | drive(push)\n";

#[test]
fn a_synth_block_is_an_instrument() {
    // (the block may stand below the track that plays it, `meter` is a word
    // like any other in it, and the lines after it are the song's again)
    let song = parse_song(concat!(
        "bpm 60\n",
        "track bass synth=groan push=7 gain=0.8 release=0.3\n",
        "C2:2 E2\n",
        "synth groan   # it does\n",
        "  push = 5 0..16\n",
        "  meter = sine(b*2)\n",
        "  attack = 9ms\n",
        "\n",
        "  out = saw(pitch)*meter | drive(push)\n",
        "automate bass.push\n",
        "5 5:2 12:4\n",
        "set bass.push=3\n",
    ))
    .unwrap();
    assert!(song.warnings.is_empty(), "{:?}", song.warnings);
    assert!(matches!(&song.instruments[0].kind, crate::physical::InstrumentKind::Synth(s) if s.name == "groan"));
    let at_start = |p: Param| -> Vec<f32> {
        song.events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param { param, value, .. } if param == p && e.time == 0.0 => Some(value),
                _ => None,
            })
            .collect()
    };
    assert_eq!(at_start(Param::Attack), [0.009]);
    assert_eq!(at_start(Param::Release), [0.015, 0.3]);
    assert_eq!(at_start(Param::Knob(0))[0], 7.0);
    let top = song.events.iter().filter_map(|e| match e.kind {
        EventKind::Param { param: Param::Knob(0), value, .. } => Some(value),
        _ => None,
    });
    assert_eq!(top.last(), Some(12.0));
    // each note is told how long it is held (all of it but the gap before the
    // next one, which is 80 ms at most), and the engine the beat
    let lengths: Vec<f64> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Length { seconds, .. } => Some(seconds),
            _ => None,
        })
        .collect();
    let times = |wanted: fn(&EventKind) -> bool| -> Vec<f64> {
        song.events.iter().filter(|e| wanted(&e.kind)).map(|e| e.time).collect()
    };
    let on = times(|k| matches!(k, EventKind::NoteOn { .. }));
    let off = times(|k| matches!(k, EventKind::NoteOff { .. }));
    assert_eq!((lengths.len(), on.len(), off.len()), (2, 2, 2));
    for (i, want) in [1.92, 0.92].into_iter().enumerate() {
        assert!((lengths[i] - want).abs() < 1e-9, "{lengths:?}");
        assert!((off[i] - on[i] - lengths[i]).abs() < 1e-9, "{on:?} {off:?} {lengths:?}");
    }
    assert!(song.events.iter().any(|e| matches!(e.kind, EventKind::Clock { .. })));
    // no other instrument is told a length
    let plain = parse_song("track a additive\nC2\n").unwrap();
    assert!(!plain.events.iter().any(|e| matches!(e.kind, EventKind::Length { .. })));
}

#[test]
fn a_synth_track_says_what_it_cannot_do() {
    for (tail, line, says) in [
        ("track a synth=grown\nC2\n", 5, "this song's synths are groan"),
        ("track a synth\nC2\n", 5, "synth=NAME"),
        ("track a synth=groan pish=3\nC2\n", 5, "synth groan's knobs are push"),
        ("track a synth=groan push=x\nC2\n", 5, "not a number"),
        ("track a synth=groan additive\nC2\n", 5, "one instrument"),
        ("track a synth=groan excite=b\nC2\n", 5, "excite="),
        ("track a synth=groan\nC2\nautomate a.pish\n0:1\n", 7, "knobs are push"),
        ("track a synth=groan\nC2\nautomate a.cutoff\n0:900\n", 7, "panel's synth"),
        ("track a synth=groan\nC2\nset a.pish=1\n", 7, "knobs are push"),
        ("track a synth=groan\nC2\nmacro a.far cutoff=200..900\n", 7, "panel's synth"),
        // (a knob of the block's own that has the name of one of the panel's)
        (
            "synth moan\nresonance = 0.3 0..0.9\nout = saw(pitch) | lowpass(900hz, resonance)\n\
             track a synth=moan\nC2\nmacro a.far resonance=0..0.9\n",
            10,
            "can't move that yet",
        ),
        ("track a synth=groan\nC2\nmacro a.far reverb_send=0..1\nautomate a.fur\n0:1\n", 8, "unknown parameter 'fur'"),
        ("synth groan\nout = saw(pitch)\n", 5, "there is a synth groan above"),
    ] {
        let Err(m) = parse_song(&format!("{GROAN}{tail}")) else { panic!("this should not parse: {tail}") };
        assert!(m.starts_with(&format!("line {line}: ")) && m.contains(says), "{tail}gave: {m}");
    }
    // (a macro moves the track's strip and its gate, by lane and by `set`)
    let far = "track a synth=groan\nC2\nmacro a.far=0.2 reverb_send=0..0.5 attack=0.01..0.1 release=0.1..0.4\nset a.far=0.4\nautomate a.far\n0.4 1:4\n";
    let song = parse_song(&format!("{GROAN}{far}")).unwrap();
    let sent = |kind: &EventKind| matches!(kind, EventKind::Param { param: Param::Macro1, value, .. } if *value == 1.0);
    assert!(song.events.iter().any(|e| sent(&e.kind)), "the lane sends nothing");
    let song = parse_song(&format!("{GROAN}track a synth=groan push=99\nC2\n")).unwrap();
    assert!(song.warnings[0].contains("push goes from 0 to 16"), "{:?}", song.warnings);
}

/// `bend_curve` shapes a glide on a `synth` block too: the earlier it is up, the more often
/// the sine turns on the way.
#[test]
fn a_synth_blocks_glide_has_its_curve() {
    let turns = |curve: &str| {
        let song = format!(
            "bpm 60\nsynth glider\nout = sine(pitch)\ntrack a synth=glider\nR:1 C4:2>C5\nautomate a.bend_curve\n{curve}\n"
        );
        let song = parse_song(&song).unwrap();
        let frames = render_offline_threads(&song, 48000.0, None, 1).skip(48000).take(2 * 48000);
        let left: Vec<f32> = frames.map(|(l, _)| l).collect();
        left.windows(2).filter(|x| x[0] < 0.0 && x[1] >= 0.0).count()
    };
    let [late, straight, early] = ["-0.8", "0", "0.8"].map(turns);
    assert!(late + 30 < straight && straight + 30 < early, "{late} {straight} {early}");
}

/// Rendered ahead on a thread of its own or at the desk, a synth that reads
/// the beat plays the same samples, through a tempo that moves.
#[test]
fn a_synth_keeps_the_beat_on_any_thread() {
    let text = concat!(
        "bpm 140\n",
        "synth step\n",
        "  out = saw(pitch) | lowpass(seq(b*4, 400hz, 2khz, 900hz), 0.4)\n",
        "track a synth=step\n",
        "C2:3 E2 R:0.5 G2:1.5\n",
        "track b modal=bell\n",
        "R C5 R C5\n",
        "automate bpm\n",
        "140 90:4\n",
    );
    let song = parse_song(text).unwrap();
    let render = |threads: usize| -> Vec<(u32, u32)> {
        let r = render_offline_threads(&song, 48000.0, None, threads);
        r.map(|(l, r)| (l.to_bits(), r.to_bits())).collect()
    };
    let one = render(1);
    assert!(one.len() > 48000);
    assert!(one == render(4), "threads change the sound");
}

#[test]
fn a_long_ring_a_light_stroke_and_a_hollow_body_are_only_for_the_strings_they_change() {
    let plays = |track: &str| parse_song(&format!("track a {track}\nA3:1\n")).is_ok();
    for (track, ring, stroke, body) in [
        ("cello", true, true, false),
        ("contrabass players=4", true, true, false),
        ("violin", false, true, true),
        ("viola players=4", false, true, false),
        ("violin=strad", false, false, false),
        ("modal=bell", false, false, false),
    ] {
        assert!(plays(track), "{track}");
        assert_eq!(plays(&format!("{track} vln_ring=long")), ring, "{track} vln_ring=long");
        assert_eq!(plays(&format!("{track} vln_stroke=light")), stroke, "{track} vln_stroke=light");
        assert_eq!(plays(&format!("{track} vln_body=hollow")), body, "{track} vln_body=hollow");
    }
    assert!(!plays("cello vln_ring=short") && !plays("cello vln_stroke=heavy") && !plays("violin vln_body=full"));
}
