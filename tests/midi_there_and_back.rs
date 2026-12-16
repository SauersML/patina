//! `--export-midi` and `--play x.mid` are each other's way back: what
//! midi_write.rs writes, midi_file.rs reads as the same song.
#![cfg(feature = "app")]

use patina::midi_file::parse_midi;
use patina::midi_write::{write, Ticks, Written};
use patina::song::{parse_song_text, EventKind, Param, Song};
use patina::voice_manager::ParamValues;

fn read_back(written: &Written) -> Song {
    parse_midi(&written.bytes, ParamValues::default()).unwrap()
}

#[derive(Debug)]
struct Note {
    key: u8,
    velocity: f32,
    from: f64,
    /// None: it was never let go.
    to: Option<f64>,
}

fn notes(song: &Song, channel: u16) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::new();
    for e in &song.events {
        match e.kind {
            EventKind::NoteOn { note, velocity, channel: c } if c == channel => {
                out.push(Note { key: note, velocity, from: e.time, to: None })
            }
            EventKind::NoteOff { note, channel: c } if c == channel => {
                if let Some(n) = out.iter_mut().find(|n| n.key == note && n.to.is_none()) {
                    n.to = Some(e.time);
                }
            }
            _ => {}
        }
    }
    out
}

/// Every note is on its place, as long and as loud: with swing and shifted
/// notes, through a tempo that glides and jumps, in 7/4 and in 5/8 after it.
#[test]
fn every_note_comes_back() {
    let song = parse_song_text(
        "bpm 100\nmeter 7/4\nmeter 5/8 from m4\ngate 0.9\n\
         automate bpm\n100 R:5 143:6@smooth R:3 90\n\
         track lead swing=0.62\n\
         (C4:0.25 D4:0.25@0.31 E4:0.25 F4:0.25@0.02)x4 G4:0.333 A4:0.333@1 B4:0.334 C5:2 |\n\
         ([C4 E4 G4]:0.75~+0.02 C4:0.25)x5 D4:2@0.77 | C4:0.25 C4:0.25 C4:0.25 C4:6.25 | C4:2.5 |\n\
         track bass\nC2:3.5 C2:3.5 | G1:7 | F#1:7 | C2:2.5@0.6 |\n\
         track hum piano=felt\n[C3 G3]:7@0.4 | [D3 A3]:7@0.4\n\
         track kit kit=909\nBD=x...x...x..x.x..x.x.x...x\n",
    )
    .unwrap();
    let written = write(&song, "there", None).unwrap();
    let ticks = Ticks::of(&song);
    assert_eq!(written.tracks.len(), 4);
    for (n, track) in written.tracks.iter().enumerate() {
        let name = &track.name;
        assert!(track.absent.is_none() && track.left_out.is_empty(), "{name}: {:?}", track.left_out);
        // (all on one channel of the file, and none of them names a sound; the
        // four start together, so they are first heard in the file's order)
        let back = read_back(&written);
        assert_eq!(back.tracks.len(), 4);
        let (want, got) = (notes(&song, track.channel), notes(&back, back.tracks[n].1));
        assert!(want.len() >= 4, "{name} has {} notes", want.len());
        assert_eq!((want.len(), want.len()), (got.len(), track.notes), "{name}");
        let back_ticks = Ticks::of(&back);
        for (w, g) in want.iter().zip(&got) {
            let is = format!("{name}: {w:?} came back as {g:?}");
            assert_eq!((w.key, ticks.at(w.from)), (g.key, back_ticks.at(g.from)), "{is}");
            assert!((w.velocity - g.velocity).abs() <= 0.5 / 127.0 + 1e-6, "{is}");
            // (half a tick, and the steps of a gliding tempo)
            assert!((w.from - g.from).abs() < 6e-4, "{is}");
            let end = g.to.unwrap_or_else(|| panic!("{is}"));
            // A drum rings as long as it likes; on the last bar line a note
            // gives a tick away
            if let Some(to) = w.to.filter(|_| name != "kit") {
                assert!(ticks.at(to) - back_ticks.at(end) <= 1 && (to - end).abs() < 1.3e-3, "{is}");
            }
        }
    }
}

/// A pitch lane and a note's bend go farther than a wheel usually does: the
/// file says how far, and the reader follows.
#[test]
fn the_pitch_comes_back() {
    let song = parse_song_text("gate 1\ntrack a\nC4:4>+7 A3:4\nautomate a.pitch_shift\n0 >4 -3.5\n").unwrap();
    let written = write(&song, "there", None).unwrap();
    assert_eq!(written.tracks[0].wheel, Some(7));
    let back = read_back(&written);
    let ticks = Ticks::of(&back);
    let turns: Vec<(u32, f32)> = back
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param { param: Param::PitchBendSemis, value, .. } => Some((ticks.at(e.time), value)),
            _ => None,
        })
        .collect();
    let at = |tick: u32| turns.iter().rfind(|t| t.0 <= tick).map_or(0.0, |t| t.1);
    let heard = [(0.0, 0.0), (1.0, 1.75), (2.0, 3.5), (3.0, 5.25), (3.9, 6.825), (4.0, -3.5), (7.0, -3.5)];
    for (beat, semitones) in heard {
        let got = at((beat * 960.0) as u32);
        assert!((got - semitones).abs() < 0.08, "{got} semitones at beat {beat}, not {semitones}");
    }
}

/// The instruments of a file have a wheel each. Written and read once more, the
/// one that bends does it as before, and the other one stays straight.
#[test]
fn a_bend_stays_on_its_own_track() {
    let song = parse_song_text(
        "gate 1\ntrack a\nC4:4>+7 A3:4\nautomate a.pitch_shift\n0 >4 -3.5\ntrack b\nE4:4 G4:4\n",
    )
    .unwrap();
    let first = read_back(&write(&song, "there", None).unwrap());
    let again = read_back(&write(&first, "again", None).unwrap());
    let turns = |song: &Song, n: usize| -> Vec<(u32, f32)> {
        let ticks = Ticks::of(song);
        let turn = |e: &patina::song::SongEvent| match e.kind {
            EventKind::Param { param: Param::PitchBendSemis, value, channel } if channel == song.tracks[n].1 => {
                Some((ticks.at(e.time), value))
            }
            _ => None,
        };
        song.events.iter().filter_map(turn).collect()
    };
    for (song, which) in [(&first, "first"), (&again, "again")] {
        assert_eq!(song.tracks.len(), 2, "{which}");
        assert!(turns(song, 0).len() > 8, "{which}: the first one doesn't bend");
        assert!(turns(song, 1).is_empty(), "{which}: the other one bends: {:?}", turns(song, 1));
    }
    let at = |turns: &[(u32, f32)], tick: u32| turns.iter().rfind(|t| t.0 <= tick).map_or(0.0, |t| t.1);
    let (was, is) = (turns(&first, 0), turns(&again, 0));
    for eighth in 0..16 {
        let tick = eighth * 480 + 240;
        assert!((at(&was, tick) - at(&is, tick)).abs() < 0.08, "at tick {tick}: {was:?} came back as {is:?}");
    }
}
