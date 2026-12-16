// Ride and crash: the cymbals on stands (cymbal.rs), free to ring out.
//
// Levels over frequency and decay are fitted to three takes each of a
// played kit (Virtuosity Drums, CC0), soft and hard. From 1.6 to 12.5 kHz
// and 15 ms to 1 s the ride stays within 2.6 dB rms of them, the crash
// within 2.6 (medium) and 4.2 dB (hard).

use super::cymbal::{Curve, Cymbal, Stick};
use super::{accent_of, performance_gain, white};

pub(super) struct Sound {
    lowest_hz: f32,
    curve: &'static Curve,
    /// How long the highs take to arrive, in seconds.
    bloom_s: f32,
    stick: f32,
    chaos: f32,
    /// 1/T60 = a + b f + c f^2, f in kHz.
    loss: [f32; 3],
    level: f32,
    /// -1 left .. 1 right.
    pan: f32,
    seed: u32,
}

/// Mostly stick, over a quiet wash that hardly blooms.
pub(super) const RIDE: Sound = Sound {
    lowest_hz: 200.0,
    curve: &[
        (0.2, -14.0, -22.0),
        (0.4, 1.0, -10.0),
        (0.8, -8.0, -14.0),
        (1.6, -6.0, -10.0),
        (3.2, 0.0, -12.0),
        (5.0, -4.0, -11.0),
        (8.0, -7.0, -17.0),
        (12.5, -2.0, -16.0),
        (18.0, -8.0, -22.0),
    ],
    bloom_s: 0.01,
    stick: 36.0,
    chaos: 0.25,
    loss: [0.10, 0.038, 0.0012],
    level: 0.13,
    pan: 0.3,
    seed: 21,
};

/// Thin: the edge gives way under the stick and 3-5 kHz swell for 100 ms.
pub(super) const CRASH: Sound = Sound {
    lowest_hz: 170.0,
    curve: &[
        (0.2, -14.0, -18.0),
        (0.4, -4.0, -12.0),
        (0.8, -5.0, -13.0),
        (1.6, -9.0, -12.0),
        (3.2, -7.0, -3.0),
        (5.0, -8.0, -7.0),
        (8.0, -14.0, -20.0),
        (12.5, -16.0, -28.0),
        (18.0, -16.0, -30.0),
    ],
    bloom_s: 0.035,
    stick: 5.0,
    chaos: 0.6,
    loss: [0.11, 0.02, 0.002],
    level: 0.43,
    pan: -0.3,
    seed: 22,
};

pub(super) struct Overhead {
    sound: &'static Sound,
    pub(super) plate: Cymbal,
    stick: Stick,
    rng: u32,
}

impl Overhead {
    pub(super) fn new(sample_rate: f32, sound: &'static Sound, board: u32) -> Self {
        let seed = sound.seed + 10 * board;
        Self {
            sound,
            plate: Cymbal::new(sample_rate, sound.lowest_hz, sound.curve, sound.bloom_s, seed),
            stick: Stick::new(sample_rate),
            rng: crate::rng::seed(seed + 100),
        }
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        let hit = performance_gain(accent_of(vel));
        self.plate.strike(hit, hit * hit);
        self.stick.hit(self.sound.stick * hit);
    }

    #[inline]
    pub(super) fn render(&mut self) -> (f32, f32) {
        if !self.plate.is_awake() {
            return (0.0, 0.0);
        }
        if self.plate.turn_due() {
            let [a, b, c] = self.sound.loss;
            self.plate.turn(1.0, self.sound.chaos, |khz| a + khz * (b + khz * c));
        }
        let (left, right) = self.plate.step();
        let stick = 0.5 * self.stick.step(white(&mut self.rng));
        let (level, pan) = (self.sound.level, self.sound.pan);
        ((left + stick) * level * (1.0 - pan), (right + stick) * level * (1.0 + pan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mean power between two times after a hit, in dB.
    fn energy(sound: &'static Sound, vel: f32, from: f32, to: f32) -> f32 {
        let sr = 48000.0;
        let mut o = Overhead::new(sr, sound, 0);
        o.trigger(vel);
        let (from, to) = ((from * sr) as usize, (to * sr) as usize);
        let sum = (0..to).map(|_| o.render()).skip(from).map(|(l, r)| (l + r) * (l + r)).sum::<f32>();
        10.0 * (sum / (to - from) as f32).log10()
    }

    #[test]
    fn a_ride_is_stick_and_a_crash_is_wash() {
        let ride = energy(&RIDE, 1.0, 0.0, 0.01) - energy(&RIDE, 1.0, 0.06, 0.12);
        let crash = energy(&CRASH, 1.0, 0.0, 0.01) - energy(&CRASH, 1.0, 0.06, 0.12);
        assert!(ride > 8.0, "ride: stick {ride:.1} dB over the wash");
        assert!(crash < 4.0, "crash: stick {crash:.1} dB over the wash");
    }

    /// Both ring for seconds, and then they are exactly silent.
    #[test]
    fn they_ring_for_seconds_and_stop() {
        for sound in [&RIDE, &CRASH] {
            assert!(energy(sound, 1.0, 0.0, 0.1) - energy(sound, 1.0, 1.0, 1.1) < 45.0);
            let mut o = Overhead::new(48000.0, sound, 0);
            o.trigger(1.0);
            let last = (0..48000 * 20).rposition(|_| o.render() != (0.0, 0.0));
            assert!(!o.plate.is_awake(), "still ringing after 20 s");
            assert!(last.is_some());
        }
    }
}
