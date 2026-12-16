// src/piano/mod.rs
//
// A physically modelled piano (`track NAME piano`, `piano=felt`). Every key
// is a unison of stiff strings on one bridge, struck by a felt hammer that
// is solved against them; the bridge stands on a modal soundboard, whose
// admittance drains and couples the strings and whose radiation, heard by a
// pair of microphones, is the sound. Lifted dampers leave the other strings
// free to answer the bridge, so the pedal blooms. Nothing is sampled.
//
//   scale.rs       what hangs behind each key, the hammer, the stretch
//   string.rs      one key: unison modes, hammer blow, the decaying bank
//   board.rs       soundboard modes, admittance, responses, convolution
//   instrument.rs  the 88 of them, pedals, noises, the song's knobs
//
// Order of one block of 64 samples:
//   1. the hammers and noises due in it set out
//   2. every sounding key gives its force on the bridge, a hammer still on
//      its strings being solved as it goes (hammer.rs)
//   3. every undamped string hears the others' force and answers
//   4. all of it, with the action's knocks, goes through the soundboard
//      and the room to the two microphones
// Notes land on their exact sample; the whole sounds one block (1.3 ms) late,
// the time sound takes to cross the instrument.

/// Lab only: where the time of a block goes, ns, and what the hammers did.
pub mod laps {
    use std::cell::Cell;
    use std::time::Instant;
    pub const N: usize = 10;
    pub const NAMES: [&str; N] =
        ["land", "hammer", "strings", "noises", "answer", "board", "whole", "steps", "powers", "answering"];
    thread_local!(pub static LAPS: [Cell<u64>; N] = const { [const { Cell::new(0) }; N] });
    pub fn add(i: usize, n: u64) {
        LAPS.with(|l| l[i].set(l[i].get() + n));
    }
    pub fn lap(i: usize, t: Instant) {
        add(i, t.elapsed().as_nanos() as u64);
    }
    pub fn take() -> [u64; N] {
        LAPS.with(|l| std::array::from_fn(|i| l[i].take()))
    }
}

pub mod board;
mod instrument;
pub mod scale;
pub mod string;

pub use instrument::PianoInstrument;
pub use scale::Preset;

use crate::song::Param;

/// The knobs a piano track takes (track options and lanes).
pub fn is_piano_param(p: Param) -> bool {
    matches!(
        p,
        Param::PnoTone
            | Param::PnoLid
            | Param::PnoDetune
            | Param::PnoPedal
            | Param::PnoCorda
            | Param::PnoRes
            | Param::PnoNoise
            | Param::PnoWidth
            | Param::PnoMic
            | Param::PnoDecay
            | Param::PnoStretch
    )
}

/// The knobs' live values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PnoParams {
    /// felt, 0 soft .. 0.5 as voiced .. 1 hard
    pub tone: f32,
    /// lid and air: 0 closed, 0.5 as built, 1 open and bright
    pub lid: f32,
    /// scale on the unisons' mistuning
    pub detune: f32,
    /// sustain pedal, 0 up .. 1 down; the dampers brush the strings between
    pub pedal: f32,
    /// una corda, 0..1
    pub corda: f32,
    /// how strongly undamped strings answer
    pub res: f32,
    /// hammer knock, key bed, dampers, pedal
    pub noise: f32,
    /// stereo width
    pub width: f32,
    /// microphones, 0 inside the lid .. 1 out in the room
    pub mic: f32,
    /// scale on every ringing time
    pub decay: f32,
    /// the tuner's stretch, 0 none .. 1 as tuned
    pub stretch: f32,
}

impl PnoParams {
    pub fn new(preset: Preset) -> Self {
        let grand = PnoParams {
            tone: 0.5,
            lid: 0.5,
            detune: 1.0,
            pedal: 0.0,
            corda: 0.0,
            res: 1.0,
            noise: 1.0,
            width: 1.0,
            mic: 0.35,
            decay: 1.0,
            stretch: 1.0,
        };
        match preset {
            Preset::Grand => grand,
            Preset::Felt => PnoParams { mic: 0.12, detune: 1.35, width: 0.85, ..grand },
        }
    }
}

/// What a `track NAME piano` line builds.
#[derive(Clone, Debug, PartialEq)]
pub struct PianoSpec {
    pub preset: Preset,
    /// cents each key's strings are tuned from equal temperament by the
    /// track's `tuning=`, so that strings nobody has played yet answer in
    /// the song's temperament too; None: equal
    pub temper: Option<Vec<f32>>,
}
