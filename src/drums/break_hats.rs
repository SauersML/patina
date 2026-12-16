// The break kit's hi-hats: a small, dry pair, as on a funk record of 1969.
//
// The plate and the stick are cymbal.rs, as for any hat here. What makes
// these their own is how they answer a soft hit, since a break is mostly
// soft hits: less plate, more stick, and much darker, over a range of about
// 34 dB from the quietest digit to the loudest. The strength curve, the
// darkening and the balance against the snare follow the overhead
// recordings of a played jazz kit (Virtuosity Drums, CC0, used for measuring
// only), halfway between that kit's own map of its four strengths and a
// smooth line, so that a crescendo has no step.
// The top octaves are held back below theirs, for the record's sake (CHOICE).
//
// The foot alone is another gesture: the pair swells shut over some 10 ms
// instead of starting with a click, and is 20 dB down some 70 ms later. It has
// about half a stick's range in dB and hardly changes its colour. Level,
// swell and length follow that kit's pedal hits above 700 Hz; below, they
// are mostly the foot on the floor.

use super::breaks::held;
use super::cymbal::{Curve, Cymbal, Stick};
use super::{white, DrumVoice};
use crate::smoothing::{flush, one_pole};

/// The pair's colour: kHz, dB at the hit, dB of what blooms after it.
const BRONZE: &Curve = &[
    (0.25, -4.0, -10.0),
    (0.5, -2.0, -7.0),
    (1.0, -3.5, -8.0),
    (2.5, -2.5, -4.5),
    (4.5, 0.0, 0.0),
    (7.0, 1.5, 1.5),
    (10.0, -2.5, -2.0),
    (18.0, -22.0, -20.0),
];

/// Volts: a full closed hit beside a snare that peaks at 5 V.
const LEVEL: f32 = 0.18;

pub(super) struct BreakHats {
    sample_rate: f32,
    plate: Cymbal,
    stick: Stick,
    /// A second low-pass on the stick, and its coefficient.
    tip: f32,
    tip_k: f32,
    rng: u32,
    /// Where the foot wants the pedal and how far open the pair is: 0 shut,
    /// 1 open.
    pedal: f32,
    gap: f32,
    /// How hard the shut pair is pressed together: 1 under a stick, more
    /// under the foot, 0 when it rests.
    press: f32,
    /// The last hit's knobs, as factors on pitch and time.
    tune: f32,
    length: f32,
}

impl BreakHats {
    /// `board` picks the pair and its hits, so a bounce repeats exactly.
    pub(super) fn new(sample_rate: f32, board: u32) -> Self {
        Self {
            sample_rate,
            plate: Cymbal::new(sample_rate, 290.0, BRONZE, 1969 + board),
            stick: Stick::new(sample_rate).lasting(0.0012),
            tip: 0.0,
            tip_k: 1.0,
            rng: crate::rng::seed(2069 + board),
            pedal: 0.0,
            gap: 0.0,
            press: 0.0,
            tune: 1.0,
            length: 1.0,
        }
    }

    /// Strike the open pair, clap it shut with the pedal, or for any other
    /// voice strike the shut one. A pair that shuts chokes what still rings.
    /// `strength` 0..1, the knobs 0..1 with 0.5 as built: `tune` a fifth down
    /// to a fifth up, `decay` half to twice as long.
    pub(super) fn strike(&mut self, voice: DrumVoice, strength: f32, tune: f32, decay: f32) {
        if strength.is_nan() || strength <= 0.0 {
            return;
        }
        let strength = strength.min(1.0);
        let open = matches!(voice, DrumVoice::OpenHat);
        (self.pedal, self.press) = if open { (1.0, 0.0) } else { (0.0, 1.0) };
        self.tune = (1.17 * (tune - 0.5)).exp2();
        self.length = 4.0f32.powf(decay - 0.5);
        // Each hit lands nearer to the edge or to the bell. How hard it lands
        // is the caller's to vary. A dark hit would also change its level
        // with its colour, so that is taken out again
        let place = (0.25 * white(&mut self.rng)).exp2();
        if matches!(voice, DrumVoice::PedalHat) {
            self.press = 1.8;
            self.plate.reach(4000.0 * (1.0 + 2.0 * strength) * place);
            let loud = strength.powf(0.8);
            self.plate.strike(0.226 * loud, 0.33 * loud);
            return;
        }
        let hit = strength.powf(if open { 0.95 } else { 1.1 });
        let even = place.powf(hit - 1.0);
        // The middle digits hold back with the snare's, and an open pair
        // speaks at the lightest touch. From about a 6 on the pair lets go,
        // spread over three digits: the recorded pair changes there from one
        // stroke to the next, which would stick out of a crescendo
        let (low, high, touch) = if open {
            (0.54, 0.35, 0.15)
        } else {
            (0.56, 0.42, 0.0)
        };
        let (go, from, to) = if open {
            (0.50, 0.62, 0.90)
        } else {
            (0.20, 0.52, 0.91)
        };
        let hard = ((strength - from) / (to - from)).clamp(0.0, 1.0);
        let lets_go = go * hard * hard * (3.0 - 2.0 * hard);
        let loud = even
            * held(strength)
            * strength.powf(-touch)
            * (low + high * strength.powi(4) + lets_go);
        // Softer is darker. (A floor, or the faintest hit would freeze the
        // filters on what they hold)
        let bright = strength.powf(1.1).max(0.01);
        self.plate.reach(12_000.0 * bright.powf(0.8) * place);
        let corner = 6500.0 * bright.powf(0.4) * place;
        self.stick.reach(corner);
        self.tip_k = one_pole(corner, self.sample_rate);
        let (ring, bloom) = if open { (0.66, 0.8) } else { (1.0, 0.8) };
        self.plate
            .strike(ring * hit * loud, bloom * hit.powf(1.3) * loud);
        self.stick.hit(30.0 * hit.powf(0.8) * loud);
    }

    /// How far this voice's sound is up, 0..1.
    pub(super) fn level(&self, voice: DrumVoice) -> f32 {
        let open = matches!(voice, DrumVoice::OpenHat);
        self.plate.level() * if open { self.pedal } else { 1.0 - self.pedal }
    }

    pub(super) fn is_awake(&self) -> bool {
        self.plate.is_awake()
    }

    /// One sample, left and right, in volts.
    #[inline]
    pub(super) fn step(&mut self) -> (f32, f32) {
        if !self.plate.is_awake() {
            return (0.0, 0.0);
        }
        if self.plate.turn_due() {
            // The pair closes in about 4 ms, and the press on it is gone
            // after 35
            self.gap = flush(self.gap + (self.pedal - self.gap) * 0.153);
            self.press *= 0.981;
            let (gap, long) = (self.gap, self.length);
            // 1/T60: shut 0.13 s under the stick and 0.3 s after it, open
            // about a second at 5 kHz, the top first
            let shut = (3.33 + 4.36 * self.press) / long;
            let slam = 50.0 * (gap - self.pedal).max(0.0);
            self.plate.turn(self.tune, 0.7, |khz| {
                let open = 0.73 / long + 0.045 * khz;
                shut + (open - shut) * gap + slam
            });
        }
        let (left, right) = self.plate.step();
        let click = self.stick.step(white(&mut self.rng));
        self.tip += self.tip_k * (click - self.tip);
        if click == 0.0 && self.tip.abs() < 1e-9 {
            self.tip = 0.0;
        }
        (
            (left + 0.46 * self.tip) * LEVEL,
            (right + 0.54 * self.tip) * LEVEL,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    /// Left plus right after hits at (second, voice, strength).
    fn play(board: u32, hits: &[(f32, DrumVoice, f32)], seconds: f32) -> Vec<f32> {
        let mut hats = BreakHats::new(SR, board);
        (0..(seconds * SR) as usize)
            .map(|i| {
                for &(at, voice, strength) in hits {
                    if (at * SR) as usize == i {
                        hats.strike(voice, strength, 0.5, 0.5);
                    }
                }
                let (l, r) = hats.step();
                l + r
            })
            .collect()
    }

    fn db(x: &[f32]) -> f32 {
        10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32 + 1e-20).log10()
    }

    /// A 1 is about 34 dB under a 9, and darker, not only quieter.
    #[test]
    fn a_soft_hit_is_quieter_and_darker() {
        let (mut range, mut darker) = (0.0, 0.0);
        for board in 0..4 {
            let hit = |strength| {
                let x = play(board, &[(0.0, DrumVoice::ClosedHat, strength)], 0.1);
                // Above a gentle split at 4 kHz against below it, after the stick
                let (k, mut state) = (one_pole(4000.0, SR), 0.0);
                let (low, high): (Vec<f32>, Vec<f32>) = x[..2400]
                    .iter()
                    .map(|&v| {
                        state += k * (v - state);
                        (state, v - state)
                    })
                    .unzip();
                (db(&x), db(&high[240..]) - db(&low[240..]))
            };
            let (one, nine) = (hit(1.0 / 9.0), hit(1.0));
            range += (nine.0 - one.0) / 4.0;
            darker += (nine.1 - one.1) / 4.0;
        }
        assert!((26.0..38.0).contains(&range), "1 to 9 spans {range:.1} dB");
        assert!(darker > 2.5, "a 1 is only {darker:.1} dB darker");
    }

    /// From 5 to 9 the recorded pair climbs by about 14 dB shut and 17 open.
    #[test]
    fn a_full_hit_lets_go() {
        for (voice, least) in [(DrumVoice::ClosedHat, 10.0), (DrumVoice::OpenHat, 12.0)] {
            let climb = (0..4)
                .map(|board| {
                    let hit = |strength| db(&play(board, &[(0.0, voice, strength)], 0.1));
                    (hit(1.0) - hit(5.0 / 9.0)) / 4.0
                })
                .sum::<f32>();
            assert!(
                (least..least + 6.0).contains(&climb),
                "{voice:?} climbs {climb:.1} dB from 5 to 9"
            );
        }
    }

    /// Equal digits are not equal hits, but a second bounce is the first.
    #[test]
    fn no_two_hits_are_alike_and_every_bounce_is() {
        for voice in [DrumVoice::ClosedHat, DrumVoice::PedalHat] {
            let roll: Vec<_> = (0..8).map(|i| (0.2 * i as f32, voice, 0.4)).collect();
            let x = play(0, &roll, 1.6);
            assert!(x == play(0, &roll, 1.6), "a bounce differs from the last");
            assert!(x != play(1, &roll, 1.6), "two boards share their hits");
            let hits: Vec<&[f32]> = x.chunks(9600).map(|hit| &hit[..4800]).collect();
            for pair in hits.windows(2) {
                let same: f32 = pair[0].iter().zip(pair[1]).map(|(a, b)| a * b).sum();
                let power = |h: &[f32]| h.iter().map(|v| v * v).sum::<f32>();
                let alike = same / (power(pair[0]) * power(pair[1])).sqrt();
                assert!(alike.abs() < 0.5, "two hits correlate at {alike:.2}");
                let apart = (db(pair[0]) - db(pair[1])).abs();
                assert!(apart < 4.0, "two equal digits lie {apart:.1} dB apart");
            }
        }
    }

    #[test]
    fn a_shut_pair_chokes_the_open_one() {
        let open = (0.0, DrumVoice::OpenHat, 1.0);
        let late = |hits: &[_]| db(&play(0, hits, 0.35)[12_000..]);
        for voice in [DrumVoice::ClosedHat, DrumVoice::PedalHat] {
            let cut = late(&[open]) - late(&[open, (0.1, voice, 0.4)]);
            assert!(cut > 25.0, "{voice:?}: the open hat is only {cut:.1} dB down");
        }
    }

    /// The foot has no stick: it swells, lies well under a closed hit, and is
    /// soon over. Harder is louder and a little brighter.
    #[test]
    fn the_pedal_swells_softly_and_is_short() {
        let hit = |board, voice, strength| play(board, &[(0.0, voice, strength)], 0.3);
        let mean = |f: &dyn Fn(u32) -> f32| (0..4).map(f).sum::<f32>() / 4.0;
        let under = mean(&|b| {
            let level = |voice| db(&hit(b, voice, 1.0)[..4800]);
            level(DrumVoice::ClosedHat) - level(DrumVoice::PedalHat)
        });
        assert!((7.0..16.0).contains(&under), "{under:.1} dB under a closed hat");
        // How far the first 3 ms and the end lie over what comes in between
        let shape = |voice, part: std::ops::Range<usize>| {
            mean(&|b| {
                let x = hit(b, voice, 1.0);
                db(&x[part.clone()]) - db(&x[384..960])
            })
        };
        let (foot, stick) = (shape(DrumVoice::PedalHat, 0..144), shape(DrumVoice::ClosedHat, 0..144));
        assert!(foot < -3.0 && stick > 0.0, "start: foot {foot:.1} dB, stick {stick:.1}");
        let end = shape(DrumVoice::PedalHat, 9600..14_400);
        assert!(end < -35.0, "only {end:.1} dB after 0.2 s");
        // Level, and how much of it is above a gentle split at 8 kHz
        let colour = |b, strength| {
            let x = hit(b, DrumVoice::PedalHat, strength);
            let (k, mut low) = (one_pole(8000.0, SR), 0.0);
            let high: Vec<f32> = x[..4800]
                .iter()
                .map(|&v| {
                    low += k * (v - low);
                    v - low
                })
                .collect();
            (db(&x[..4800]), db(&high) - db(&x[..4800]))
        };
        let louder = mean(&|b| colour(b, 1.0).0 - colour(b, 2.0 / 9.0).0);
        let brighter = mean(&|b| colour(b, 1.0).1 - colour(b, 2.0 / 9.0).1);
        assert!((8.0..18.0).contains(&louder), "a 9 is {louder:.1} dB over a 2");
        assert!(brighter > 0.2, "a 9 is only {brighter:.2} dB brighter than a 2");
    }

    /// The other hats don't know that there is a pedal until it is pressed.
    #[test]
    fn a_pedal_left_alone_changes_no_bit() {
        let groove = [
            (0.0, DrumVoice::ClosedHat, 0.8),
            (0.1, DrumVoice::OpenHat, 0.6),
            (0.3, DrumVoice::ClosedHat, 0.3),
        ];
        let touched = [groove[0], groove[1], (0.2, DrumVoice::PedalHat, 0.0), groove[2]];
        let pressed = [groove[0], groove[1], (0.2, DrumVoice::PedalHat, 0.5), groove[2]];
        let x = play(0, &groove, 0.5);
        assert!(x == play(0, &touched, 0.5), "strength 0 is a hit");
        let y = play(0, &pressed, 0.5);
        assert!(x[..9600] == y[..9600], "the pedal is heard before it is pressed");
        assert!(x[9600..] != y[9600..], "the pedal is silent");
    }

    /// Finite and in the snare's shadow at every rate and knob, then
    /// exactly silent, and awake again with the next hit.
    #[test]
    fn it_stays_in_bounds_and_ends() {
        for sr in [crate::MIN_SAMPLE_RATE as f32, 44_100.0, 192_000.0] {
            for knob in [0.0, 0.5, 1.0] {
                let mut hats = BreakHats::new(sr, 0);
                let mut peak = 0.0f32;
                for voice in [DrumVoice::OpenHat, DrumVoice::PedalHat, DrumVoice::ClosedHat] {
                    hats.strike(voice, 1.0, knob, knob);
                    for _ in 0..(0.05 * sr) as usize {
                        let (l, r) = hats.step();
                        assert!(l.is_finite() && r.is_finite(), "{sr} Hz, knobs at {knob}");
                        peak = peak.max(l.abs()).max(r.abs());
                    }
                }
                assert!(
                    (0.2..3.0).contains(&peak),
                    "{sr} Hz, knobs at {knob}: {peak} V"
                );
            }
        }
        let mut hats = BreakHats::new(SR, 0);
        hats.strike(DrumVoice::OpenHat, 1.0, 0.5, 0.5);
        for _ in 0..(4.0 * SR) as usize {
            hats.step();
        }
        assert!(!hats.is_awake() && hats.step() == (0.0, 0.0));
        assert_eq!(hats.level(DrumVoice::OpenHat), 0.0);
        hats.strike(DrumVoice::ClosedHat, 0.0, 0.5, 0.5);
        assert!(!hats.is_awake(), "strength 0 is no hit");
        hats.strike(DrumVoice::ClosedHat, 0.5, 0.5, 0.5);
        assert!((0..480).any(|_| hats.step().0.abs() > 0.01));
    }
}
