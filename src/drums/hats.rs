// Hi-hats: one pair of cymbals, two ways to strike it.
//
// The 909's own hats are recordings of real ones, squeezed into 6-bit ROM.
// No recordings ship here, so this is the thing they recorded: a bronze
// plate (cymbal.rs), a stick, and a pedal. Closed and open are the same
// plate with the pedal down or up, so the choke is not a rule but what
// happens: the closing pair damps whatever still rings.

use super::cymbal::{Curve, Cymbal, Stick};
use super::{accent_of, performance_gain, white};

/// Set octave by octave beside recorded 909 hats (Janne G:son Berg's
/// TR-909, Freesound pack 1643, CC BY 4.0), from 500 Hz to 15 kHz.
const BRONZE: &Curve = &[
    (0.3, -14.0, -16.0),
    (0.5, -8.0, -9.0),
    (1.0, -4.5, -8.5),
    (3.0, -1.5, -4.0),
    (5.0, 1.0, 1.0),
    (8.0, -0.5, 0.0),
    (10.5, -3.0, -3.0),
    (18.0, -18.0, -18.0),
];

pub(super) struct Hats {
    pub(super) plate: Cymbal,
    stick: Stick,
    /// A second low-pass on the stick: a 909's hit starts no brighter than
    /// it goes on.
    tip: f32,
    tip_k: f32,
    sample_rate: f32,
    rng: u32,
    /// Where the foot wants the pedal and how far open the pair is: 0 shut,
    /// 1 open.
    pub(super) pedal: f32,
    gap: f32,
    pub(super) level: f32,
    pub(super) tune: f32,
    pub(super) metal: f32,
    pub(super) ch_decay: f32,
    pub(super) oh_decay: f32,
}

impl Hats {
    pub(super) fn new(sample_rate: f32, board: u32) -> Self {
        Self {
            plate: Cymbal::new(sample_rate, 330.0, BRONZE, 5 + board),
            stick: Stick::new(sample_rate).lasting(0.0015),
            tip: 0.0,
            tip_k: 1.0,
            sample_rate,
            rng: crate::rng::seed(105 + board),
            pedal: 0.0,
            gap: 0.0,
            level: 0.7,
            tune: 0.5,
            metal: 0.65,
            ch_decay: 0.35,
            oh_decay: 0.5,
        }
    }

    pub(super) fn trigger_closed(&mut self, vel: f32) {
        self.pedal = 0.0;
        self.strike(vel, 1.0, 1.0, 37.0);
    }

    /// The foot alone: the pair claps shut, no stick.
    pub(super) fn trigger_pedal(&mut self, vel: f32) {
        self.pedal = 0.0;
        self.strike(vel, 0.4, 0.7, 0.9);
    }

    pub(super) fn trigger_open(&mut self, vel: f32) {
        self.pedal = 1.0;
        self.strike(vel, 0.46, 0.88, 24.5);
    }

    fn strike(&mut self, vel: f32, ring: f32, bloom: f32, stick: f32) {
        let hit = performance_gain(accent_of(vel));
        // Softer is darker, the plate more so than the stick, as in the
        // recorded layers of a closed hat (Virtuosity Drums, CC0) but not
        // quite as far
        self.plate.reach(20_000.0 * hit);
        // (a floor, or a hit at velocity 0 would freeze the filter)
        let corner = 6000.0 * hit.sqrt().max(0.05);
        self.stick.reach(corner);
        self.tip_k = crate::smoothing::one_pole(corner, self.sample_rate);
        self.plate.strike(ring * hit, bloom * hit * hit);
        // Between the ring (hit) and the bloom (its square), so a hit starts
        // about 6 dB over what follows at any strength, like a 909's
        self.stick.hit(stick * hit.powf(1.6));
    }

    #[inline]
    pub(super) fn render(&mut self) -> (f32, f32) {
        if !self.plate.is_awake() {
            return (0.0, 0.0);
        }
        if self.plate.turn_due() {
            // The pair closes in about 4 ms
            self.gap += (self.pedal - self.gap) * 0.153;
            let gap = self.gap;
            // 1/T60 at 5 kHz: shut 0.06..0.56 s, open 0.17..1.5 s by the
            // knobs (0.85 s at noon, a 909's)
            let shut = 1.0 / (0.06 + 0.5 * self.ch_decay);
            // Bronze alone rings 3 s at 5 kHz and half that at 12; a hand
            // or the stand takes the rest
            let hand = (1.0 / (0.17 + 1.35 * self.oh_decay) - 0.325).max(0.0);
            let slam = 50.0 * (gap - self.pedal).max(0.0);
            self.plate.turn(
                (0.75 + 0.6 * self.tune) / 1.05,
                // METAL: ringing lines at 1, a wash at 0
                1.3 * (1.0 - self.metal),
                |khz| {
                    // Shut, every octave dies alike; open, the top first
                    let open = hand + 0.1 + 0.045 * khz;
                    shut + (open - shut) * gap + slam
                },
            );
        }
        let (left, right) = self.plate.step();
        let click = self.stick.step(white(&mut self.rng));
        self.tip += self.tip_k * (click - self.tip);
        if click == 0.0 && self.tip.abs() < 1e-9 {
            self.tip = 0.0;
        }
        let stick = self.tip;
        let level = 0.38 * self.level;
        ((left + 0.46 * stick) * level, (right + 0.54 * stick) * level)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Ring;
    use super::*;

    const SR: f32 = 48000.0;

    fn hats(open: bool, vel: f32, seconds: f32) -> Vec<f32> {
        let mut h = Hats::new(SR, 0);
        if open {
            h.trigger_open(vel);
        } else {
            h.trigger_closed(vel);
        }
        let n = (seconds * SR) as usize;
        (0..n).map(|_| h.render()).map(|(l, r)| l + r).collect()
    }

    /// Energy around `hz` between two times in ms, in dB.
    fn band(x: &[f32], hz: f32, ms: std::ops::Range<usize>) -> f32 {
        let mut ring = Ring::new(SR, hz, 0.004);
        let y: Vec<f32> = x.iter().map(|&v| ring.step(v)).collect();
        let y = &y[ms.start * 48..ms.end * 48];
        10.0 * (y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).log10()
    }

    /// The old bank was gone below 4 kHz and had one spectrum from first
    /// to last sample; bronze has a body, and its top dies first.
    #[test]
    fn a_hat_has_a_body_and_loses_its_top_first() {
        let x = hats(true, 1.0, 0.6);
        let body = band(&x, 1500.0, 10..60) - band(&x, 8000.0, 10..60);
        assert!((-30.0..0.0).contains(&body), "1.5 kHz against 8 kHz: {body:.1} dB");
        let fall = |hz| band(&x, hz, 50..100) - band(&x, hz, 350..450);
        let (low, high) = (fall(1500.0), fall(12500.0));
        assert!(high > low + 3.0, "fell {low:.1} dB at 1.5 kHz, {high:.1} at 12.5 kHz");
    }

    /// A hard hit is not a soft one turned up: its highs keep arriving
    /// after the stick.
    #[test]
    fn highs_bloom_only_when_hit_hard() {
        let late = |vel| {
            let x = hats(true, vel, 0.1);
            band(&x, 8000.0, 12..40) - band(&x, 8000.0, 0..5)
        };
        let (soft, hard) = (late(0.2), late(1.0));
        assert!(hard > soft + 3.0, "late against early: soft {soft:.1} dB, hard {hard:.1} dB");
    }

    /// The old hats had one colour at every strength.
    #[test]
    fn a_soft_hit_is_darker_not_only_quieter() {
        // Energy above and below a gentle split at 6 kHz, after the stick
        let treble = |vel| {
            let (mut low, mut high) = (0.0f32, 0.0f32);
            for board in 0..4 {
                let mut h = Hats::new(SR, board);
                h.trigger_open(vel);
                let (k, mut state) = (crate::smoothing::one_pole(6000.0, SR), 0.0f32);
                for i in 0..1920 {
                    let (l, r) = h.render();
                    state += k * (l + r - state);
                    if i >= 480 {
                        low += state * state;
                        high += (l + r - state) * (l + r - state);
                    }
                }
            }
            10.0 * (high / low).log10()
        };
        let (soft, hard) = (treble(0.2), treble(1.0));
        assert!(hard > soft + 1.0, "treble: soft {soft:.1} dB, hard {hard:.1} dB");
    }

    #[test]
    fn every_hit_starts_with_the_stick() {
        // The first 3 ms against 8 to 30 ms, over several plates
        let start = |vel| {
            let (mut first, mut later) = (0.0f32, 0.0f32);
            for board in 0..4 {
                let mut h = Hats::new(SR, board);
                h.trigger_closed(vel);
                for i in 0..1440 {
                    let (l, r) = h.render();
                    let power = (l + r) * (l + r);
                    match i {
                        0..=143 => first += power / 144.0,
                        384.. => later += power / 1056.0,
                        _ => {}
                    }
                }
            }
            10.0 * (first / later).log10()
        };
        for vel in [1.0, 0.6, 0.3] {
            let db = start(vel);
            assert!((3.0..7.5).contains(&db), "a hit at {vel} starts at {db:.1} dB");
        }
    }

    #[test]
    fn it_falls_silent_exactly_and_wakes_again() {
        let mut h = Hats::new(SR, 0);
        h.trigger_open(1.0);
        for _ in 0..(3.0 * SR) as usize {
            h.render();
        }
        assert!(!h.plate.is_awake());
        assert_eq!(h.render(), (0.0, 0.0));
        h.trigger_closed(0.5);
        assert!((0..480).any(|_| h.render().0.abs() > 0.01));
        // Velocity 0 right after a hit leaves no offset behind
        h.trigger_open(1.0);
        for _ in 0..24 {
            h.render();
        }
        h.trigger_open(0.0);
        let mean = (0..24_000).map(|_| h.render().0).skip(480).sum::<f32>() / 23_520.0;
        assert!(mean.abs() < 1e-3, "offset {mean}");
    }
}
