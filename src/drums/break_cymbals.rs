// The break kit's cymbals: a ride and one crash as a dry funk record of
// about 1969 has them. Same bronze as the 909 board's (overheads.rs), but
// thinner, damped, and closer to the stick.
//
// The ride keeps time: a clear stick with little treble, a small bell that
// sings along even under quiet hits, hardly any wash, and quiet hits that
// still carry. The harder the hit, the more it leans onto the bell. The
// crash is dark, opens for a moment when hit hard and is 20 dB down after not
// quite two seconds. Soft hits are darker on both.
//
// Levels are set against a snare that peaks at 5 V. The overhead microphones
// of a recorded kit (Virtuosity Drums, CC0) hear full hits of the crash
// 3.5 LU under the snare's and of the ride 15.4, each the mean of four. Here
// they lie 3.7 and 15.3 under, in stereo over the loudest 400 ms. The softer
// hits of the ride are held up, because they have to carry a song: a CHOICE,
// like how dry both are.

use super::bronze::Alloy;
use super::overheads::{Overhead, Sound, CRASH, RIDE};
use super::DrumVoice;

const BREAK_RIDE: Sound = Sound {
    alloy: Alloy {
        voice: &[
            (0.2, -21.7),
            (0.4, -12.4),
            (0.8, -19.1),
            (1.6, -13.0),
            (3.15, -3.9),
            (5.0, -1.7),
            (8.0, -2.9),
            (12.5, 4.9),
            (17.5, 0.9),
        ],
        loss: [0.42, 0.105],
        seed: 23,
        ..RIDE.alloy
    },
    stick: 11.2,
    stick_s: 0.002,
    tip: 5.5,
    touch: 0.505,
    dull: 0.99,
    lean: [0.25, 1.0],
    rings: 12.0,
    level: 0.233,
    ..RIDE
};

const BREAK_CRASH: Sound = Sound {
    alloy: Alloy {
        lowest_hz: 180.0,
        voice: &[
            (0.2, -30.8),
            (0.4, -11.2),
            (0.8, -13.0),
            (1.6, -13.9),
            (3.15, -1.9),
            (5.0, -5.1),
            (8.0, -10.9),
            (12.5, -8.3),
            (17.5, -7.7),
        ],
        loss: [0.115, 0.018],
        blur: 0.2,
        haze: 0.225,
        seed: 24,
        ..CRASH.alloy
    },
    bend: 1.6,
    dull: 0.8,
    level: 0.262,
    ..CRASH
};

pub(super) struct BreakCymbals {
    pub(super) ride: Overhead,
    pub(super) crash: Overhead,
}

impl BreakCymbals {
    pub(super) fn new(sample_rate: f32, board: u32) -> Self {
        Self {
            ride: Overhead::new(sample_rate, &BREAK_RIDE, board),
            crash: Overhead::new(sample_rate, &BREAK_CRASH, board),
        }
    }

    /// Hit the ride or the crash, 0..1. Other voices are not here.
    pub(super) fn strike(&mut self, voice: DrumVoice, strength: f32) {
        match voice {
            DrumVoice::Ride => self.ride.trigger(strength, 0.0),
            DrumVoice::Crash => self.crash.trigger(strength, 0.0),
            _ => {}
        }
    }

    /// How hard it moves now, 0..1, for the pad's light.
    pub(super) fn level(&self, voice: DrumVoice) -> f32 {
        match voice {
            DrumVoice::Ride => self.ride.plate.level(),
            DrumVoice::Crash => self.crash.plate.level(),
            _ => 0.0,
        }
    }

    pub(super) fn is_awake(&self) -> bool {
        self.ride.plate.is_awake() || self.crash.plate.is_awake()
    }

    /// One sample, left and right, in volts.
    #[inline]
    pub(super) fn step(&mut self) -> (f32, f32) {
        let (ride, crash) = (self.ride.render(), self.crash.render());
        (ride.0 + crash.0, ride.1 + crash.1)
    }
}

#[cfg(test)]
mod tests {
    use super::super::overheads::tests::{band, play, power};
    use super::super::Ring;
    use super::*;

    const SR: f32 = 48000.0;

    #[test]
    fn soft_hits_are_darker() {
        for sound in [&BREAK_RIDE, &BREAK_CRASH] {
            let tilt = |vel| {
                let x = play(sound, &[(0.0, vel)], 0.3);
                band(&x, 8000.0, 0.02, 0.2) - band(&x, 2000.0, 0.02, 0.2)
            };
            let (soft, hard) = (tilt(0.11), tilt(1.0));
            assert!(
                soft < hard,
                "8 kHz over 2 kHz: soft {soft:.1} dB, hard {hard:.1}"
            );
        }
    }

    /// The bell sings along, also under a quiet hit: its lines stand out
    /// more than on the same ride played on the bow alone.
    #[test]
    fn the_bell_sings_along() {
        const BOW: Sound = Sound {
            lean: [0.0, 0.0],
            ..BREAK_RIDE
        };
        let lines = |sound, vel| {
            let x = play(sound, &[(0.0, vel)], 0.4);
            let at = |hz| {
                let mut ring = Ring::new(SR, hz, 0.06);
                let y: Vec<f32> = x.iter().map(|&v| ring.step(v)).collect();
                power(&y, 0.03, 0.3)
            };
            [2061.0, 2341.0, 2965.0]
                .iter()
                .map(|hz| at(*hz) - 0.5 * (at(0.93 * hz) + at(1.07 * hz)))
                .sum::<f32>()
                / 3.0
        };
        for vel in [0.2, 0.5, 1.0] {
            let (bow, bell) = (lines(&BOW, vel), lines(&BREAK_RIDE, vel));
            assert!(
                bell > bow + 1.0,
                "at {vel}: bow {bow:.1} dB, with the bell {bell:.1}"
            );
        }
    }

    #[test]
    fn both_are_dry() {
        let left = |sound, at| {
            let x = play(sound, &[(0.0, 1.0)], 1.2);
            power(&x, at, at + 0.1) - power(&x, 0.0, 0.1)
        };
        let (ride, crash) = (left(&BREAK_RIDE, 0.3), left(&BREAK_CRASH, 1.0));
        assert!(ride < -8.0, "ride after 0.3 s: {ride:.1} dB");
        assert!(crash < -7.0, "crash after 1 s: {crash:.1} dB");
    }

    /// Full hits, in volts, next to a snare that peaks at 5.
    #[test]
    fn they_sit_in_the_kit() {
        let hit = |voice| {
            let mut c = BreakCymbals::new(SR, 0);
            c.strike(voice, 1.0);
            let x: Vec<(f32, f32)> = (0..(0.4 * SR) as usize).map(|_| c.step()).collect();
            let peak = x
                .iter()
                .fold(0.0f32, |p, v| p.max(v.0.abs()).max(v.1.abs()));
            let both: Vec<f32> = x.iter().map(|v| v.0 + v.1).collect();
            (peak, power(&both, 0.0, 0.4))
        };
        let (ride, crash) = (hit(DrumVoice::Ride), hit(DrumVoice::Crash));
        for (peak, _) in [ride, crash] {
            assert!((0.3..3.5).contains(&peak), "peak {peak:.2} V");
        }
        let over = crash.1 - ride.1;
        assert!(
            (7.0..15.0).contains(&over),
            "crash {over:.1} dB over the ride"
        );
    }

    /// A bounce repeats exactly, another board has other cymbals, and after
    /// the last hit there is exact silence.
    #[test]
    fn a_board_repeats_itself_and_falls_silent() {
        let run = |board| {
            let mut c = BreakCymbals::new(SR, board);
            assert!(!c.is_awake());
            c.strike(DrumVoice::Ride, 0.6);
            c.strike(DrumVoice::Crash, 1.0);
            assert!(c.is_awake() && c.level(DrumVoice::Crash) > 0.5);
            let x: Vec<(f32, f32)> = (0..(16.0 * SR) as usize).map(|_| c.step()).collect();
            assert!(!c.is_awake(), "still ringing after 16 s");
            assert_eq!(c.step(), (0.0, 0.0));
            x
        };
        let first = run(0);
        assert!(first == run(0));
        assert!(first != run(1));
    }
}
