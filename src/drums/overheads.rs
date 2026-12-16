// Ride and crash: the cymbals on stands (bronze.rs), free to ring out.
//
// Both are fitted to recordings of a played jazz kit (Virtuosity Drums,
// CC0), each at three strengths with only the hit changed. Where those are
// above their own noise, 2 ms to 2 s and 400 Hz to 17 kHz, the crash is 3.4,
// 2.6 and 2.9 dB rms off (hard to soft) and the hardest ride hit 2.0. The
// softer ride recordings are mostly noise, so soft rides are unchecked. A
// hard crash still has too much at 8 kHz from 0.3 s on.

use super::bronze::{at, Alloy, Bronze, Spot, REACH_KHZ};
use super::cymbal::Stick;
use super::{accent_of, performance_gain, white};

pub(super) struct Sound {
    alloy: Alloy,
    /// How far a full hit bends the plate; a full crash is 1. Little for a
    /// heavy ride, so its energy hardly climbs, unless hits pile up.
    bend: f32,
    /// Wood on bronze, before the plate has answered.
    stick: f32,
    /// How much sooner soft hits fall away in the treble: a power of the
    /// hit. None for a crash, which darkens by itself as less energy climbs.
    dull: f32,
    /// How well the usual spot wakes a mode, by its kHz.
    spot: fn(f32) -> f32,
    level: f32,
    /// -1 left .. 1 right.
    pan: f32,
}

pub(super) const RIDE: Sound = Sound {
    alloy: Alloy {
        lowest_hz: 200.0,
        voice: &[
            (0.2, -26.2),
            (0.4, -16.9),
            (0.8, -15.6),
            (1.6, -11.5),
            (3.15, -0.3),
            (5.0, 1.9),
            (8.0, 2.0),
            (12.5, 9.8),
            (17.5, 7.8),
        ],
        loss: [0.09, 0.047, 0.001],
        blur: 0.15,
        steady: 3.0,
        seed: 21,
    },
    bend: 0.145,
    stick: 5.4,
    dull: 0.5,
    spot: |_| 1.0,
    level: 0.4,
    pan: 0.3,
};

/// The cup in the middle of the ride: against the bow it wakes the low and
/// middle modes, and a few of them far more than the rest (kHz, dB).
const BELL: &[(f32, f32)] = &[
    (0.2, -3.0),
    (0.4, 2.0),
    (0.8, 0.0),
    (1.6, 7.0),
    (3.15, 2.5),
    (5.0, 6.0),
    (8.0, 2.1),
    (12.5, -0.6),
    (17.5, -4.3),
];
const BELL_RINGS: [f32; 8] = [0.284, 1.194, 1.579, 2.061, 2.341, 2.965, 3.171, 4.121];
/// The bell takes the shoulder of the stick, not its tip: less tick.
const BELL_STICK: f32 = 0.55;

pub(super) const CRASH: Sound = Sound {
    alloy: Alloy {
        lowest_hz: 170.0,
        voice: &[
            (0.2, -30.6),
            (0.4, -11.0),
            (0.8, -13.9),
            (1.6, -17.2),
            (3.15, -1.1),
            (5.0, 1.9),
            (8.0, 0.4),
            (12.5, 4.9),
            (17.5, 6.8),
        ],
        loss: [0.08, 0.047, 0.0],
        blur: 0.08,
        steady: 1.0,
        seed: 22,
    },
    bend: 1.0,
    stick: 0.5,
    dull: 0.0,
    // The thin edge gives way under the stick: a rounder push
    spot: |khz| (1.0 + (khz / 0.45) * (khz / 0.45)).powf(-0.25),
    level: 0.32,
    pan: -0.3,
};

pub(super) struct Overhead {
    sound: &'static Sound,
    pub(super) plate: Bronze,
    spot: Spot,
    bell: Spot,
    stick: Stick,
    rng: u32,
}

impl Overhead {
    pub(super) fn new(sample_rate: f32, sound: &'static Sound, board: u32) -> Self {
        let plate = Bronze::new(sample_rate, &sound.alloy, board);
        let mut bell = plate.spot(|khz| at(BELL, khz));
        for khz in BELL_RINGS {
            let (group, lane) = plate.nearest(khz);
            bell[group][lane] *= 4.0;
        }
        Self {
            sound,
            spot: plate.spot(sound.spot),
            bell,
            plate,
            stick: Stick::new(sample_rate),
            rng: crate::rng::seed(sound.alloy.seed + 10 * board + 100),
        }
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        let hit = performance_gain(accent_of(vel));
        let reach = self.reach(hit);
        self.plate.strike(self.sound.bend * hit, reach, &self.spot);
        self.tick(1.0, hit, reach);
    }

    pub(super) fn trigger_bell(&mut self, vel: f32) {
        let hit = performance_gain(accent_of(vel));
        let reach = self.reach(hit);
        self.plate.strike(self.sound.bend * hit, reach, &self.bell);
        self.tick(BELL_STICK, hit, reach);
    }

    fn reach(&self, hit: f32) -> f32 {
        hit.max(0.01).powf(self.sound.dull)
    }

    /// A soft tip stays on longer, so it ticks less than it hits.
    fn tick(&mut self, part: f32, hit: f32, reach: f32) {
        self.stick.reach(1000.0 * REACH_KHZ * reach);
        self.stick.hit(part * self.sound.stick * hit.powf(1.25));
    }

    /// Grab it: 30 dB in a tenth of a second.
    pub(super) fn choke(&mut self) {
        self.plate.hand = 5.0;
    }

    #[inline]
    pub(super) fn render(&mut self) -> (f32, f32) {
        if !self.plate.is_awake() {
            return (0.0, 0.0);
        }
        let (left, right) = self.plate.step();
        let stick = 0.5 * self.stick.step(white(&mut self.rng));
        let (level, pan) = (self.sound.level, self.sound.pan);
        (
            (left + stick) * level * (1.0 - pan),
            (right + stick) * level * (1.0 + pan),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::Ring;
    use super::*;

    const SR: f32 = 48000.0;

    /// What the hits (seconds, velocity; 0 grabs the cymbal) sound like.
    fn play(sound: &'static Sound, hits: &[(f32, f32)], seconds: f32) -> Vec<f32> {
        let mut o = Overhead::new(SR, sound, 0);
        let mut hits = hits.iter().peekable();
        (0..(seconds * SR) as usize)
            .map(|i| {
                while let Some(&&(_, vel)) = hits.peek().filter(|h| h.0 * SR <= i as f32) {
                    if vel > 0.0 {
                        o.trigger(vel)
                    } else {
                        o.choke()
                    }
                    hits.next();
                }
                let (l, r) = o.render();
                l + r
            })
            .collect()
    }

    /// Mean power around `hz` between two times in seconds, in dB.
    fn band(x: &[f32], hz: f32, from: f32, to: f32) -> f32 {
        let mut ring = Ring::new(SR, hz, 0.004);
        let y: Vec<f32> = x.iter().map(|&v| ring.step(v)).collect();
        power(&y, from, to)
    }

    fn power(x: &[f32], from: f32, to: f32) -> f32 {
        let x = &x[(from * SR) as usize..(to * SR) as usize];
        10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32)
            .max(1e-30)
            .log10()
    }

    #[test]
    fn a_ride_is_stick_and_a_crash_swells() {
        let (ride, crash) = (
            play(&RIDE, &[(0.0, 1.0)], 0.4),
            play(&CRASH, &[(0.0, 1.0)], 0.4),
        );
        let late = |x: &[f32]| power(x, 0.1, 0.3) - power(x, 0.0, 0.01);
        assert!(
            late(&ride) < -8.0,
            "ride: {:.1} dB after the stick",
            late(&ride)
        );
        assert!(
            late(&crash) > -3.0,
            "crash: {:.1} dB after the hit",
            late(&crash)
        );
    }

    #[test]
    fn a_soft_ride_is_darker() {
        let tilt = |vel| {
            let x = play(&RIDE, &[(0.0, vel)], 0.3);
            band(&x, 8000.0, 0.02, 0.2) - band(&x, 2000.0, 0.02, 0.2)
        };
        let (soft, hard) = (tilt(0.13), tilt(1.0));
        assert!(
            soft < hard - 2.0,
            "8 kHz over 2 kHz: soft {soft:.1} dB, hard {hard:.1}"
        );
    }

    /// The point of the model: hit harder, and the highs keep coming.
    #[test]
    fn energy_climbs_when_hit_hard() {
        let climb = |vel| {
            let x = play(&CRASH, &[(0.0, vel)], 0.4);
            band(&x, 5000.0, 0.15, 0.3) - band(&x, 5000.0, 0.003, 0.02)
        };
        let (soft, hard) = (climb(0.3), climb(1.0));
        assert!(
            hard > 3.0 && hard > soft + 6.0,
            "5 kHz after 0.2 s: soft {soft:.1} dB, hard {hard:.1}"
        );
    }

    /// Hits on a ringing crash add up, so a roll opens: its highs grow
    /// more than its lows.
    #[test]
    fn a_roll_opens_up() {
        let roll: Vec<(f32, f32)> = (0..34).map(|i| (i as f32 * 0.06, 0.3)).collect();
        let x = play(&CRASH, &roll, 2.1);
        let grows = |hz| band(&x, hz, 1.8, 2.0) - band(&x, hz, 0.0, 0.2);
        let (low, high) = (grows(1000.0), grows(6000.0));
        assert!(
            low > 3.0 && high > low + 4.0,
            "grew {low:.1} dB at 1 kHz, {high:.1} at 6 kHz"
        );
    }

    /// Equal hits are equally strong and never the same.
    #[test]
    fn no_two_hits_are_the_same() {
        for sound in [&RIDE, &CRASH] {
            let mut o = Overhead::new(SR, sound, 0);
            let mut hit = || {
                o.trigger(0.8);
                let x: Vec<f32> = (0..(0.4 * SR) as usize).map(|_| o.render().0).collect();
                o.choke();
                while o.plate.is_awake() {
                    o.render();
                }
                x
            };
            let (a, b) = (hit(), hit());
            let apart: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
            assert!((power(&a, 0.0, 0.4) - power(&b, 0.0, 0.4)).abs() < 2.0);
            assert!(power(&apart, 0.0, 0.4) > power(&a, 0.0, 0.4) - 6.0);
        }
    }

    #[test]
    fn a_grabbed_crash_stops() {
        let x = play(&CRASH, &[(0.0, 1.0), (0.5, 0.0)], 0.8);
        let fall = power(&x, 0.45, 0.5) - power(&x, 0.65, 0.7);
        assert!(fall > 25.0, "fell {fall:.1} dB");
    }

    /// Both ring for seconds, and then they are exactly silent.
    #[test]
    fn they_ring_for_seconds_and_stop() {
        for sound in [&RIDE, &CRASH] {
            let mut o = Overhead::new(SR, sound, 0);
            o.trigger(1.0);
            let x: Vec<f32> = (0..(30.0 * SR) as usize).map(|_| o.render().0).collect();
            assert!(power(&x, 0.0, 0.1) - power(&x, 1.0, 1.1) < 30.0);
            assert!(!o.plate.is_awake(), "still ringing after 30 s");
            assert_eq!(o.render(), (0.0, 0.0));
        }
    }

    /// The same cymbal at every sample rate.
    #[test]
    fn level_does_not_depend_on_the_sample_rate() {
        for sound in [&RIDE, &CRASH] {
            let level = |sr: f32| {
                let mut o = Overhead::new(sr, sound, 0);
                o.trigger(1.0);
                let n = (0.5 * sr) as usize;
                let sum: f32 = (0..n)
                    .map(|_| o.render())
                    .map(|(l, r)| (l + r) * (l + r))
                    .sum();
                10.0 * (sum / n as f32).log10()
            };
            let (a, b) = (level(44100.0), level(96000.0));
            assert!((a - b).abs() < 2.0, "44.1 kHz {a:.1} dB, 96 kHz {b:.1} dB");
        }
    }
}
