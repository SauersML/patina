// Ride and crash: the cymbals on stands (bronze.rs), free to ring out.
//
// Both are fitted to recordings of a played jazz kit (Virtuosity Drums,
// CC0), each at three strengths with only the hit changed: from hard to
// soft the crash is 2.5, 2.6 and 2.7 dB rms off, the ride 2.8, 3.2 and 3.9,
// its bell 4.6 at the hardest. That is over 2 ms to 2 s and 400 Hz to
// 17 kHz, down to 45 dB under each hit's loudest part, and measured in a C
// copy of this model.

use super::bronze::{at, Alloy, Bronze, Spot, REACH_KHZ};
use super::cymbal::Stick;
use super::{accent_of, knob, knob_in, level_knob, performance_gain, white};

pub(super) struct Sound {
    pub(super) alloy: Alloy,
    /// How far a full hit bends the plate; a full crash is 1. Little for a
    /// heavy ride, so its energy hardly climbs, unless hits pile up.
    pub(super) bend: f32,
    /// Wood on bronze, before the plate has answered: how strong, and its
    /// time constant in seconds.
    pub(super) stick: f32,
    pub(super) stick_s: f32,
    /// Where the stick of a full hit begins to fall away, kHz.
    pub(super) tip: f32,
    /// How soon soft hits get quieter: a power of the hit, 1 as on the 909.
    pub(super) touch: f32,
    /// How much sooner soft hits fall away in the treble: a power of the
    /// hit. A crash darkens by itself, as less energy climbs.
    pub(super) dull: f32,
    /// How far hits lean from the usual spot to the bell, 0..1: the softest
    /// and a full one.
    pub(super) lean: [f32; 2],
    /// How many times stronger the bell's own lines ring than its rest.
    pub(super) rings: f32,
    /// How well the usual spot wakes a mode, by its kHz.
    pub(super) spot: fn(f32) -> f32,
    pub(super) level: f32,
    /// -1 left .. 1 right.
    pub(super) pan: f32,
}

pub(super) const RIDE: Sound = Sound {
    alloy: Alloy {
        lowest_hz: 200.0,
        voice: &[
            (0.2, -15.7),
            (0.4, -6.4),
            (0.8, -13.1),
            (1.6, -7.0),
            (3.15, 2.1),
            (5.0, 4.3),
            (8.0, 3.1),
            (12.5, 10.9),
            (17.5, 6.9),
        ],
        loss: [0.15, 0.04],
        blur: 0.15,
        haze: 0.0,
        steady: 3.0,
        seed: 21,
    },
    bend: 0.097,
    stick: 5.4,
    stick_s: 0.003,
    tip: REACH_KHZ,
    touch: 1.0,
    dull: 0.3,
    lean: [0.0, 0.0],
    rings: 4.0,
    spot: |_| 1.0,
    level: 0.44,
    pan: 0.3,
};

/// The cup in the middle of the ride: against the bow it wakes most modes
/// better, and a few of them far more than the rest (kHz, dB).
const BELL: &[(f32, f32)] = &[
    (0.2, -4.6),
    (0.4, 0.4),
    (0.8, -3.8),
    (1.6, 5.4),
    (3.15, 3.5),
    (5.0, 7.6),
    (8.0, 4.9),
    (12.5, 2.0),
    (17.5, -2.7),
];
const BELL_RINGS: [f32; 8] = [0.284, 1.194, 1.579, 2.061, 2.341, 2.965, 3.171, 4.121];
/// The bell takes the shoulder of the stick, not its tip: less tick.
const BELL_STICK: f32 = 0.55;

pub(super) const CRASH: Sound = Sound {
    alloy: Alloy {
        lowest_hz: 170.0,
        voice: &[
            (0.2, -30.8),
            (0.4, -11.2),
            (0.8, -13.0),
            (1.6, -13.9),
            (3.15, -0.8),
            (5.0, 1.4),
            (8.0, -3.7),
            (12.5, -0.9),
            (17.5, 5.2),
        ],
        loss: [0.083, 0.0485],
        blur: 0.08,
        haze: 0.0,
        steady: 1.0,
        seed: 22,
    },
    bend: 1.0,
    stick: 0.5,
    stick_s: 0.003,
    tip: REACH_KHZ,
    touch: 1.0,
    dull: 0.0,
    lean: [0.0, 0.0],
    rings: 4.0,
    // The thin edge gives way under the stick: a rounder push
    spot: |khz| 0.457 * khz.powf(-0.2),
    level: 0.5,
    pan: -0.3,
};

pub(super) struct Overhead {
    sound: &'static Sound,
    pub(super) plate: Bronze,
    spot: Spot,
    bell: Spot,
    stick: Stick,
    rng: u32,
    // The panel's knobs; the cymbal as fitted is at 0.8, 0 and 0.5
    level: f32,
    tune: f32,
    decay: f32,
}

impl Overhead {
    pub(super) fn new(sample_rate: f32, sound: &'static Sound, board: u32) -> Self {
        let plate = Bronze::new(sample_rate, &sound.alloy, board);
        let mut bell = plate.spot(|khz| at(BELL, khz));
        for khz in BELL_RINGS {
            let (group, lane) = plate.nearest(khz);
            bell[group][lane] *= sound.rings;
        }
        Self {
            sound,
            spot: plate.spot(sound.spot),
            bell,
            plate,
            stick: Stick::new(sample_rate).lasting(sound.stick_s),
            rng: crate::rng::seed(sound.alloy.seed + 10 * board + 100),
            level: 0.8,
            tune: 0.0,
            decay: 0.5,
        }
    }

    pub(super) fn set_level(&mut self, v: f32) {
        self.level = level_knob(self.level, v);
    }

    /// TUNE, in semitones from the cymbal's own pitch.
    pub(super) fn set_tune(&mut self, v: f32) {
        let was = self.tune;
        self.tune = knob_in(was, v, -12.0, 12.0);
        if self.tune != was {
            self.plate.tune((self.tune / 12.0).exp2());
        }
    }

    /// DECAY, as the toms': a third of the cymbal's own ring at 0 (tape on
    /// it), all of it at 0.5, three times at 1.
    pub(super) fn set_decay(&mut self, v: f32) {
        let was = self.decay;
        self.decay = knob(was, v);
        if self.decay != was {
            self.plate.damp(9.0f32.powf(0.5 - self.decay));
        }
    }

    /// Hit it, somewhere between the usual spot (`bell` 0) and its bell (1).
    pub(super) fn trigger(&mut self, vel: f32, bell: f32) {
        let hit = performance_gain(accent_of(vel)).powf(self.sound.touch);
        let reach = hit.max(0.01).powf(self.sound.dull);
        let [soft, full] = self.sound.lean;
        let lean = bell.max(soft + (full - soft) * hit * hit);
        let spot: Spot = std::array::from_fn(|g| {
            std::array::from_fn(|i| {
                let bow = self.spot[g][i];
                bow + lean * (self.bell[g][i] - bow)
            })
        });
        self.plate.strike(self.sound.bend * hit, reach, &spot);
        // A soft tip stays on longer, so it ticks less than it hits
        let tick = 1.0 + bell * (BELL_STICK - 1.0);
        self.stick.reach(1000.0 * self.sound.tip * reach);
        self.stick.hit(tick * self.sound.stick * hit.powf(1.25));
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
        let (level, pan) = (self.sound.level * (self.level / 0.8), self.sound.pan);
        (
            (left + stick) * level * (1.0 - pan),
            (right + stick) * level * (1.0 + pan),
        )
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::Ring;
    use super::*;

    const SR: f32 = 48000.0;

    /// What the hits (seconds, velocity; 0 grabs the cymbal) sound like,
    /// left plus right.
    pub fn play(sound: &'static Sound, hits: &[(f32, f32)], seconds: f32) -> Vec<f32> {
        let mut o = Overhead::new(SR, sound, 0);
        let mut hits = hits.iter().peekable();
        (0..(seconds * SR) as usize)
            .map(|i| {
                while let Some(&&(_, vel)) = hits.peek().filter(|h| h.0 * SR <= i as f32) {
                    if vel > 0.0 {
                        o.trigger(vel, 0.0)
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
    pub fn band(x: &[f32], hz: f32, from: f32, to: f32) -> f32 {
        let mut ring = Ring::new(SR, hz, 0.004);
        let y: Vec<f32> = x.iter().map(|&v| ring.step(v)).collect();
        power(&y, from, to)
    }

    pub fn power(x: &[f32], from: f32, to: f32) -> f32 {
        let x = &x[(from * SR) as usize..(to * SR) as usize];
        10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32)
            .max(1e-30)
            .log10()
    }

    #[test]
    fn a_ride_is_stick_and_a_crash_swells() {
        let late = |sound| {
            let x = play(sound, &[(0.0, 1.0)], 0.4);
            power(&x, 0.1, 0.3) - power(&x, 0.0, 0.01)
        };
        let (ride, crash) = (late(&RIDE), late(&CRASH));
        assert!(ride < -8.0, "ride: {ride:.1} dB after the stick");
        assert!(crash > 0.0, "crash: {crash:.1} dB after the hit");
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
            low > 1.0 && high > low + 4.0,
            "grew {low:.1} dB at 1 kHz, {high:.1} at 6 kHz"
        );
    }

    /// Equal hits are equally strong and never the same.
    #[test]
    fn no_two_hits_are_the_same() {
        for sound in [&RIDE, &CRASH] {
            let mut o = Overhead::new(SR, sound, 0);
            let mut hit = || {
                o.trigger(0.8, 0.0);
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

    /// The bell's lines stand out from what lies beside them.
    #[test]
    fn the_bell_rings_out() {
        let bell = |bell| {
            let mut o = Overhead::new(SR, &RIDE, 0);
            o.trigger(1.0, bell);
            let x: Vec<f32> = (0..(0.4 * SR) as usize).map(|_| o.render().0).collect();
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
        let (bow, cup) = (bell(0.0), bell(1.0));
        assert!(cup > bow, "bell lines: bow {bow:.1} dB, bell {cup:.1}");
    }

    /// Both ring for seconds, and then they are exactly silent.
    #[test]
    fn they_ring_for_seconds_and_stop() {
        for sound in [&RIDE, &CRASH] {
            let mut o = Overhead::new(SR, sound, 0);
            o.trigger(1.0, 0.0);
            let x: Vec<f32> = (0..(30.0 * SR) as usize).map(|_| o.render().0).collect();
            assert!(power(&x, 0.0, 0.1) - power(&x, 1.0, 1.1) < 30.0);
            assert!(!o.plate.is_awake(), "still ringing after 30 s");
            assert_eq!(o.render(), (0.0, 0.0));
        }
    }

    /// Half the level is half the sound, and the decay goes both ways.
    #[test]
    fn the_knobs_turn_what_they_say() {
        let play = |sound: &'static Sound, [level, decay]: [f32; 2], seconds: f32| {
            let mut o = Overhead::new(SR, sound, 0);
            o.set_level(level);
            o.set_decay(decay);
            o.trigger(1.0, 1.0);
            (0..(seconds * SR) as usize).map(|_| o.render().0).collect::<Vec<f32>>()
        };
        for sound in [&RIDE, &CRASH] {
            let (full, half) = (play(sound, [0.8, 0.5], 0.3), play(sound, [0.4, 0.5], 0.3));
            assert!(full.iter().zip(&half).all(|(a, b)| (0.5 * a - b).abs() < 1e-4));
            let left = |decay| {
                let x = play(sound, [0.8, decay], 1.6);
                power(&x, 1.3, 1.6) - power(&x, 0.1, 0.4)
            };
            let (short, own, long) = (left(0.0), left(0.5), left(1.0));
            assert!(short < own - 6.0 && own < long - 2.0, "after 1.3 s: {short:.1}, {own:.1}, {long:.1} dB");
        }
    }

    /// One mode alone, because chance decides which of them a hit wakes: tuned,
    /// it sounds at its new pitch, and as loud as before.
    #[test]
    fn a_tuned_cymbal_is_as_loud_at_its_new_pitch() {
        let one = |tune: f32| -> Vec<f32> {
            let mut o = Overhead::new(SR, &RIDE, 0);
            o.set_tune(tune);
            let (group, lane) = o.plate.nearest(2.0);
            let mut spot = o.plate.spot(|_| 0.0);
            spot[group][lane] = 1.0;
            o.plate.strike(0.1, 1.0, &spot);
            (0..(0.3 * SR) as usize).map(|_| o.plate.step()).map(|(l, r)| l + r).collect()
        };
        let near = |x: &[f32], hz: f32| {
            let mut ring = Ring::new(SR, hz, 0.03);
            power(&x.iter().map(|&v| ring.step(v)).collect::<Vec<f32>>(), 0.05, 0.3)
        };
        let own = power(&one(0.0), 0.05, 0.3);
        for tune in [-12.0f32, 5.0] {
            let x = one(tune);
            let (new, old) = (near(&x, 2000.0 * (tune / 12.0).exp2()), near(&x, 2000.0));
            assert!(new > old + 12.0, "{tune} semitones: {new:.1} dB there, {old:.1} where it was");
            let louder = power(&x, 0.05, 0.3) - own;
            assert!(louder.abs() < 1.0, "{tune} semitones: {louder:.1} dB louder");
        }
    }

    /// The same cymbal at every sample rate.
    #[test]
    fn level_does_not_depend_on_the_sample_rate() {
        for sound in [&RIDE, &CRASH] {
            let level = |sr: f32| {
                let mut o = Overhead::new(sr, sound, 0);
                o.trigger(1.0, 0.0);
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
