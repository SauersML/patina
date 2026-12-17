// A de-esser for the strip (`deess=`).

use crate::smoothing::{approach, flush, KNOB_SMOOTH_S};
use std::f64::consts::PI;

/// Turns an s down and leaves the vowels alone (`deess=`, dB, 0 = out).
///
/// An s is told from a vowel by where its power lies, not by how loud it is,
/// so one setting does for any take at any level: a vowel has next to nothing
/// above SPLIT, an s has nearly all of it there. One filter parts the sound,
/// and the same filter is the shelf that turns the upper part down. While
/// there is no s, what comes out is what came in, to the bit.
///
/// Room noise between two phrases is all top as well. So the top also has to
/// be near the level the voice was sung at, which is remembered through a
/// rest.
///
/// A t, a k or a ch is as sharp as an s and comes down too, and so does a
/// loud breath. Nothing here looks ahead: an s is down by 90 % about 3 ms
/// after it began.
///
/// A plain part of the strip, not a box: turning it in while playing asks
/// for no memory.
#[derive(Clone)]
pub struct DeEss {
    /// In the path from the moment it is set until it is back at 0 and
    /// nothing is turned down any more.
    on: bool,
    /// How far the root of the shelf's gain falls under an s, 0..1: where it
    /// is set, and where it stands on its way there.
    depth: f32,
    depth_cur: f32,
    /// The filter's memory, left and right.
    z: [[f32; 2]; 2],
    g: f32,
    a: f32,
    /// The power over and under SPLIT since the last look, both sides.
    sum: [f32; 2],
    /// ...and its mean.
    power: [f32; 2],
    /// The voice's level: the mean of its squared power, and of its power.
    /// One over the other counts the loud moments, and holds through a rest,
    /// where both fall alike.
    voice: [f32; 2],
    /// How much of an s this is, 0..1, smoothed.
    ess: f32,
    /// How far the root is down, where it will be at the next look, and the
    /// step on the way.
    down: f32,
    down_to: f32,
    step: f32,
    /// Samples until the next look.
    left: usize,
    /// (AT / SPLIT)^2 as this sample rate bends the two.
    apart: f64,
    mean_k: f32,
    voice_k: f32,
    fall_k: f32,
    rise_k: f32,
    knob_k: f32,
}

impl DeEss {
    /// Where the filter parts the sound, Hz, and its damping.
    const SPLIT: f64 = 3500.0;
    const DAMPING: f64 = 1.2;
    /// An s is down by the asked amount here, Hz: a band from 5 to 10 kHz then
    /// loses as much on the whole.
    const AT: f64 = 6000.0;
    /// The deepest the filter can do that at every sample rate, dB.
    pub const MOST_DB: f32 = 9.0;
    /// The part of the power over SPLIT where it begins to be an s, and where
    /// it is one.
    const SHARE: [f32; 2] = [0.3, 0.5];
    /// How near to the voice's level the top has to be: -34 to -28 dB.
    const NEAR: [f32; 2] = [0.000_4, 0.001_6];
    const MEAN_S: f32 = 0.002;
    const VOICE_S: f32 = 1.0;
    const FALL_S: f32 = 0.001;
    const RISE_S: f32 = 0.010;
    /// It looks every 8 samples and gets there in a line.
    const EVERY: usize = 8;

    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate as f64;
        let bent = |hz: f64, most: f64| (PI * hz.min(most * sr) / sr).tan();
        let g = bent(Self::SPLIT, 0.2);
        let looks = sample_rate / Self::EVERY as f32;
        Self {
            on: false,
            depth: 0.0,
            depth_cur: 0.0,
            z: [[0.0; 2]; 2],
            g: g as f32,
            a: (1.0 / (1.0 + g * (g + Self::DAMPING))) as f32,
            sum: [0.0; 2],
            power: [0.0; 2],
            voice: [0.0; 2],
            ess: 0.0,
            down: 0.0,
            down_to: 0.0,
            step: 0.0,
            left: 0,
            apart: (bent(Self::AT, 0.4) / g).powi(2),
            mean_k: approach(Self::MEAN_S, looks),
            voice_k: approach(Self::VOICE_S, looks),
            fall_k: approach(Self::FALL_S, looks),
            rise_k: approach(Self::RISE_S, looks),
            knob_k: approach(KNOB_SMOOTH_S, looks),
        }
    }

    /// Turn it, gliding there, or `at_once` (before the first note).
    pub fn set(&mut self, db: f32, at_once: bool) {
        if !db.is_finite() {
            return;
        }
        self.depth = self.depth_for(db.clamp(0.0, Self::MOST_DB));
        if self.depth > 0.0 && !self.on {
            // in from out: nothing is left from the last time
            self.on = true;
            self.depth_cur = 0.0;
            self.z = [[0.0; 2]; 2];
            (self.sum, self.power, self.voice) = ([0.0; 2], [0.0; 2], [0.0; 2]);
            (self.ess, self.down, self.down_to, self.step) = (0.0, 0.0, 0.0, 0.0);
            self.left = 0;
        }
        if at_once {
            self.depth_cur = self.depth;
        }
    }

    /// The depth that takes `db` off at AT. The shelf, with s in units of
    /// SPLIT, k the damping and g its gain: (g s^2 + k sqrt(g) s + 1) /
    /// (s^2 + k s + 1). Its square at AT, set to what is asked, is a quadratic
    /// in g.
    fn depth_for(&self, db: f32) -> f32 {
        if db <= 0.0 {
            return 0.0;
        }
        let (w2, k2) = (self.apart, Self::DAMPING * Self::DAMPING);
        let under = (1.0 - w2).powi(2) + k2 * w2;
        let b = (k2 - 2.0) / w2;
        let c = (1.0 - 10f64.powf(-0.1 * db as f64) * under) / (w2 * w2);
        let gain = 0.5 * ((b * b - 4.0 * c).max(0.0).sqrt() - b);
        (1.0 - gain.sqrt()) as f32
    }

    pub fn is_active(&self) -> bool {
        self.on
    }

    /// One stereo sample, in any unit.
    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.left == 0 {
            self.look();
        }
        self.left -= 1;
        self.down += self.step;
        let (g, a, d) = (self.g, self.a, self.down);
        let mut out = [l, r];
        for (x, z) in out.iter_mut().zip(&mut self.z) {
            let band = a * (z[0] + g * (*x - z[1]));
            let rest = z[1] + g * band;
            *z = [2.0 * band - z[0], 2.0 * rest - z[1]];
            let band = Self::DAMPING as f32 * band;
            let top = *x - band - rest;
            self.sum[0] += top * top;
            self.sum[1] += rest * rest;
            // the shelf, sqrt(g) = 1 - d: at d = 0 it is x, to the bit
            *x -= d * (band + (2.0 - d) * top);
        }
        (out[0], out[1])
    }

    /// Is this an s, and how far down does that put it?
    fn look(&mut self) {
        let part = |x: f32, [from, to]: [f32; 2]| ((x - from) / (to - from)).clamp(0.0, 1.0);
        self.left = Self::EVERY;
        for (mean, sum) in self.power.iter_mut().zip(&mut self.sum) {
            let now = std::mem::take(sum) / (2 * Self::EVERY) as f32;
            *mean = flush(*mean + (now - *mean) * self.mean_k);
        }
        let [top, rest] = self.power;
        for (mean, now) in self.voice.iter_mut().zip([rest * rest, rest]) {
            *mean = flush(*mean + (now - *mean) * self.voice_k);
        }
        let voice = self.voice[0] / (self.voice[1] + 1e-20);
        let ess =
            part(top / (top + rest + 1e-20), Self::SHARE) * part(top / (voice + 1e-20), Self::NEAR);
        let k = if ess > self.ess {
            self.fall_k
        } else {
            self.rise_k
        };
        self.ess += (ess - self.ess) * k;
        if ess == 0.0 && self.ess < 1e-4 {
            self.ess = 0.0;
        }
        self.depth_cur += (self.depth - self.depth_cur) * self.knob_k;
        if (self.depth_cur - self.depth).abs() < 1e-4 {
            self.depth_cur = self.depth;
        }
        self.down = self.down_to;
        self.down_to = self.ess * self.depth_cur;
        self.step = (self.down_to - self.down) / Self::EVERY as f32;
        // turned out, and nothing is down: it leaves the path
        self.on = self.depth > 0.0 || self.down > 0.0 || self.down_to > 0.0;
        self.z = self.z.map(|side| side.map(flush));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vowel on 200 Hz, its overtones falling by 9 dB an octave.
    fn vowel(sr: f32, seconds: f32) -> Vec<f32> {
        sines(
            sr,
            seconds,
            (1..=80).map(|h| (200.0 * h as f64, 0.3 * (h as f64).powf(-1.5))),
        )
    }

    /// An s: forty tones from 5 to 10 kHz, as loud together as `level`.
    fn ess(sr: f32, seconds: f32, level: f64) -> Vec<f32> {
        sines(
            sr,
            seconds,
            (0..40).map(|i| (5000.0 + 127.3 * i as f64, level * (2.0f64 / 40.0).sqrt())),
        )
    }

    fn sines(sr: f32, seconds: f32, of: impl Iterator<Item = (f64, f64)>) -> Vec<f32> {
        let n = (seconds * sr) as usize;
        let mut x = vec![0.0f64; n];
        for (i, (hz, level)) in of.enumerate() {
            // (phases a golden angle apart, so they never all meet)
            let (w, p) = (2.0 * PI * hz / sr as f64, 2.399_963 * (i * i) as f64);
            x.iter_mut()
                .enumerate()
                .for_each(|(k, v)| *v += level * (w * k as f64 + p).sin());
        }
        x.into_iter().map(|v| v as f32).collect()
    }

    fn through(d: &mut DeEss, x: &[f32]) -> Vec<f32> {
        x.iter().map(|&v| d.process(v, v).0).collect()
    }

    fn set_to(sr: f32, db: f32) -> DeEss {
        let mut d = DeEss::new(sr);
        d.set(db, true);
        d
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// A tone at AT is as sharp as an s, and comes down by exactly what was
    /// asked. (Over the band from 5 to 10 kHz an s of even tones loses 3.1,
    /// 6.4 and 10.2 dB, a sung one 3.0, 6.0 and 9.3.)
    #[test]
    fn an_s_comes_down_by_what_was_asked() {
        for sr in [44100.0, 48000.0, 192_000.0] {
            for db in [3.0, 6.0, 9.0] {
                let mut d = set_to(sr, db);
                through(&mut d, &vowel(sr, 0.1));
                let s = sines(sr, 0.1, [(DeEss::AT, 0.1)].into_iter());
                let from = (0.05 * sr) as usize;
                let y = through(&mut d, &s);
                let off = 20.0 * (rms(&y[from..]) / rms(&s[from..])).log10();
                assert!(
                    (off + db as f64).abs() < 0.05,
                    "{sr} Hz, deess={db}: {off:.2} dB"
                );
            }
        }
    }

    #[test]
    fn a_vowel_passes_to_the_bit() {
        let x = vowel(48000.0, 0.5);
        let mut d = set_to(48000.0, 9.0);
        assert!(x == through(&mut d, &x));
        // 40 dB softer from one sample to the next
        let soft: Vec<f32> = x.iter().map(|v| 0.01 * v).collect();
        assert!(soft == through(&mut d, &soft));
    }

    /// The same take 60 dB softer and 20 dB louder is turned down alike.
    #[test]
    fn how_loud_the_take_is_does_not_matter() {
        let take = [
            vowel(48000.0, 0.3),
            ess(48000.0, 0.1, 0.05),
            vowel(48000.0, 0.2),
        ]
        .concat();
        let down = |level: f32| -> Vec<f32> {
            let mut d = set_to(48000.0, 6.0);
            take.iter()
                .map(|v| {
                    d.process(level * v, level * v);
                    d.down
                })
                .collect()
        };
        let at_1 = down(1.0);
        assert!(at_1.iter().any(|d| *d > 0.2));
        for level in [0.001, 10.0] {
            let most = at_1
                .iter()
                .zip(down(level))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(most < 1e-3, "at {level}: {most}");
        }
    }

    /// Hiss 45 dB under the voice, five seconds long, is nobody's s.
    #[test]
    fn the_room_in_a_rest_stays_as_it_is() {
        let v = vowel(48000.0, 0.5);
        let mut d = set_to(48000.0, 9.0);
        through(&mut d, &v);
        let room = ess(48000.0, 5.0, rms(&v) * 10f64.powf(-45.0 / 20.0));
        assert!(room == through(&mut d, &room));
    }

    /// Turned to 0 in the middle of an s, and in again: it leaves the path
    /// and comes back without a step.
    #[test]
    fn it_leaves_the_path_at_0() {
        for sr in [48000.0, 192_000.0] {
            let x = ess(sr, 1.0, 0.2);
            let mut d = set_to(sr, 9.0);
            let (mut last, mut most, mut away) = (0.0f32, 0.0f32, 0);
            for (i, &v) in x.iter().enumerate() {
                if i == x.len() / 4 {
                    d.set(0.0, false);
                }
                if i == x.len() * 3 / 4 {
                    assert!(!d.is_active(), "{sr}: still in the path");
                    d.set(9.0, false);
                }
                if d.is_active() {
                    d.process(v, v);
                } else {
                    away += 1;
                }
                let down = if d.is_active() { d.down } else { 0.0 };
                if i > x.len() / 8 {
                    most = most.max((down - last).abs());
                }
                last = down;
            }
            assert!(away > x.len() / 5, "{sr}: out for {away} samples");
            assert!(most < 60.0 / sr, "{sr}: a step of {most}");
        }
    }
}
