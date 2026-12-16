// src/mallets/mod.rs
//
// Everything that is a bar, a tine or a tube with something hitting it:
// marimba, xylophone, vibraphone, glockenspiel, celesta, chimes, kalimba,
// music box and the two electric pianos. `track NAME vibraphone`.
//
// They are one instrument with different numbers (makes.rs). A key owns one
// bar for good, so a second stroke lands on it while it still rings. A
// mallet or hammer (hammer.rs) is solved against the bar's modes; the modes
// then decay on their own. What makes them different from each other is
// where they are struck, with what, how their overtones are tuned, and what
// carries the sound out:
//   - a resonator tube under the bar, slow to fill and tuned to the
//     fundamental, with a fan in it on the vibraphone;
//   - a pickup beside the tine, whose field is so curved that a hard note
//     barks and a soft one is nearly a sine;
//   - the case or frame everything stands on, which knocks.

mod bars;
pub mod makes;

pub use bars::MalletInstrument;
pub use makes::Make;

use crate::song::Param;

/// The knobs a mallet track takes (track options and lanes).
pub fn is_mallet_param(p: Param) -> bool {
    matches!(
        p,
        Param::MalHard
            | Param::MalPos
            | Param::MalDecay
            | Param::MalPedal
            | Param::MalDamp
            | Param::MalTube
            | Param::MalMotor
            | Param::MalDepth
            | Param::MalPickup
            | Param::MalNoise
            | Param::MalWidth
    )
}

/// The knobs' live values. At their defaults the instrument is as built.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MalletParams {
    /// what strikes: 0 soft .. 0.5 the usual .. 1 hard
    pub hard: f32,
    /// where: 0 toward the end of the bar .. 0.5 the usual .. 1 the middle
    pub pos: f32,
    /// scale on every ringing time
    pub decay: f32,
    /// 0 up .. 1 down: a released key rings on
    pub pedal: f32,
    /// how firmly a released key is damped, 0 not at all .. 1
    pub damp: f32,
    /// the resonator tubes' (or the box's) share, 1 as built
    pub tube: f32,
    /// the fan in the tubes, or an electric piano's panning: turns, Hz
    pub motor: f32,
    pub depth: f32,
    /// the pickup's place: 0 centred (an octave up, hollow) .. 1 far off (round)
    pub pickup: f32,
    /// the mallet's and the frame's own noise, 1 as built
    pub noise: f32,
    /// stereo width
    pub width: f32,
}
