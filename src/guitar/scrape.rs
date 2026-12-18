// src/guitar/scrape.rs
//
// The squeak of a finger moving along a wound string (`gtr_squeak`).
//
// The fingertip rides over the windings, and each one knocks. So the noise
// has a tone, and its harmonics, at the rate the windings pass (the
// finger's speed over the winding's pitch): it climbs and falls with the
// hand, and the whole noise gets louder and brighter with speed. The string
// also rings lengthwise at its own fixed frequencies, more or less of each
// by where on the string the finger is. Both kinds of partials were found by
// Pakarinen, Penttinen and Bank, "Analysis of handling noises on wound
// strings", J. Acoust. Soc. Am. 122(6), EL197 (2007) (we have read its
// abstract); Pakarinen, Välimäki and Puputti, "Slide Guitar Synthesizer with
// Gestural Control", NIME 2008, section 2.1, builds the sound from one
// decaying burst of noise a winding. Here the knocks are written as their
// first harmonics, each faded out below the Nyquist frequency, over noise
// that swells and sinks once a winding.
//
// Assumed, for want of numbers: how hard the finger drags, the share of tone
// and noise, how far the tone wavers, how long the lengthwise modes ring,
// and where the low-pass sits.

use super::presets::StringPhys;
use crate::rng::Rng;
use std::f64::consts::{PI, TAU};

/// Harmonics of the winding rate.
const TONES: usize = 3;
/// Lengthwise modes of the string.
const MODES: usize = 2;
/// Speed, rate and brightness are worked out once in this many samples.
const STEER: u32 = 16;
/// The drag's fluctuation along the string under a finger that presses, N at
/// 1 m/s. A guess, aimed at where a listener expects it: a shift along a bass
/// string some 20 dB under the playing.
const DRAG: f64 = 0.6;
/// How much of it is tone; the rest is noise. That is before the low-pass,
/// which takes far more of the noise: what is heard is mostly tone.
const TONE_SHARE: f64 = 0.5;
/// How far the finger's speed wavers (skin is not even), a share of it.
const WAVER: f64 = 0.06;
/// ... and how long one waver lasts, s.
const WAVER_S: f64 = 0.003;
/// Sharpness of the lengthwise modes.
const MODE_Q: f64 = 30.0;

/// One lengthwise mode, a two-pole ring with unit gain at its peak.
#[derive(Clone, Copy, Default)]
struct Mode {
    gain: f64,
    b: f64,
    a1: f64,
    a2: f64,
    y1: f64,
    y2: f64,
}

impl Mode {
    fn new(hz: f64, sr: f64) -> Self {
        if !(hz > 20.0 && hz < 0.45 * sr) {
            return Mode::default();
        }
        let w = TAU * hz / sr;
        let r = (-PI * hz / (MODE_Q * sr)).exp();
        Mode { b: 2.0 * (1.0 - r) * w.sin(), a1: 2.0 * r * w.cos(), a2: -r * r, ..Default::default() }
    }

    fn step(&mut self, x: f64) -> f64 {
        let y = self.b * self.gain * x + self.a1 * self.y1 + self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// The finger on one string.
#[derive(Clone, Copy)]
pub struct Scrape {
    sr: f64,
    /// windings a metre; 0: a plain string, which stays silent
    per_m: f64,
    /// the open string, nut to saddle, m
    open: f64,
    /// samples left of the way, and all of it
    left: u32,
    all: u32,
    /// samples the modes still ring once the finger has stopped, and how
    /// many they need
    ring: u32,
    ring_all: u32,
    /// where the finger starts and stops, m from the saddle
    from: f64,
    to: f64,
    /// N at 1 m/s
    force: f64,
    /// m/s now, with its waver
    speed: f64,
    waver: f64,
    waver_k: f64,
    waver_by: f64,
    /// TONE_SHARE (a test listens to the noise alone)
    tone_share: f64,
    /// the noise's size a sample, so that it is as loud at any sample rate
    grain: f64,
    /// windings passed (its fraction), and a sample's share of one
    phase: f64,
    turn: f64,
    tone: [f64; TONES],
    low: f64,
    low_k: f64,
    modes: [Mode; MODES],
    rng: Rng,
}

impl Scrape {
    pub fn new(p: &StringPhys, open: f64, sr: f64) -> Self {
        // the core stretches, the whole string moves. The core is what the
        // winding leaves of the gauge: nylon's `d_core` is fitted to its
        // bending and comes out too thick
        let core = p.d_out - 2.0 * p.winding;
        let c = (p.e * PI / 4.0 * core * core / p.mu).sqrt();
        let lowest = c / (2.0 * open);
        // the waver wanders at the same pace at any sample rate
        let waver_k = 1.0 - (-(STEER as f64) / sr / WAVER_S).exp();
        Scrape {
            sr,
            per_m: if p.winding > 0.0 { 1.0 / p.winding } else { 0.0 },
            open,
            left: 0,
            all: 1,
            ring: 0,
            // seven time constants, -60 dB
            ring_all: (7.0 * MODE_Q / (PI * lowest) * sr).ceil() as u32,
            from: open,
            to: open,
            force: 0.0,
            speed: 0.0,
            waver: 0.0,
            waver_k,
            // (the spread of even noise through a one-pole smoother)
            waver_by: WAVER / (waver_k / (3.0 * (2.0 - waver_k))).sqrt(),
            tone_share: TONE_SHARE,
            grain: (sr / 48_000.0).sqrt(),
            phase: 0.0,
            turn: 0.0,
            tone: [0.0; TONES],
            low: 0.0,
            low_k: 0.0,
            modes: std::array::from_fn(|k| Mode::new((k + 1) as f64 * lowest, sr)),
            rng: Rng::new(1),
        }
    }

    /// The finger sets off from `from` to `to` (m from the saddle) and is
    /// there after `secs`, dragging `press` times as hard as one that holds
    /// a note down. The speed starts and ends at nothing, so it may set off
    /// while the last noise still rings. (Before the last move is over, the
    /// speed starts again from nothing; the low-pass softens that.)
    pub fn start(&mut self, from: f64, to: f64, secs: f64, press: f64, seed: u32) {
        if self.per_m == 0.0 || press <= 0.0 || (from - to).abs() < 1e-4 {
            return;
        }
        self.from = from;
        self.to = to;
        self.all = ((secs * self.sr).round() as u32).max(2 * STEER);
        self.left = self.all;
        self.ring = self.ring_all;
        self.force = DRAG * press;
        self.waver = 0.0;
        self.rng = Rng::new(seed);
    }

    pub fn sounds(&self) -> bool {
        self.left > 0 || self.ring > 0
    }

    /// Where the finger is, how fast, and what that does to the noise.
    fn steer(&mut self) {
        let u = 1.0 - self.left as f64 / self.all as f64;
        let way = self.to - self.from;
        self.waver += self.waver_k * (self.rng.bipolar() as f64 - self.waver);
        let secs = self.all as f64 / self.sr;
        // the string's own slide moves the hand by the same smooth step
        self.speed = 6.0 * u * (1.0 - u) * way.abs() / secs * (1.0 + self.waver_by * self.waver);
        let rate = self.speed * self.per_m;
        self.turn = rate / self.sr;
        for (k, a) in self.tone.iter_mut().enumerate() {
            let h = (k + 1) as f64;
            *a = ((0.45 - h * self.turn) / 0.1).clamp(0.0, 1.0) / (h * h);
        }
        // faster is brighter
        let cut = (1.5 * rate).clamp(500.0, 0.4 * self.sr);
        self.low_k = 1.0 - (-TAU * cut / self.sr).exp();
        let x = self.from + way * u * u * (3.0 - 2.0 * u);
        for (k, m) in self.modes.iter_mut().enumerate() {
            m.gain = ((k + 1) as f64 * PI * x / self.open).sin().abs();
        }
    }

    /// One sample: the fluctuation of the string's tension, N.
    pub fn step(&mut self) -> f64 {
        let x = if self.left > 0 {
            if (self.all - self.left) % STEER == 0 {
                self.steer();
            }
            self.left -= 1;
            self.phase = (self.phase + self.turn).fract();
            let mut knock = 0.0;
            for (k, a) in self.tone.iter().enumerate() {
                if *a > 0.0 {
                    knock += a * (TAU * (k + 1) as f64 * self.phase).sin();
                }
            }
            let swell = 0.5 + 0.5 * self.tone[0] * (TAU * self.phase).cos();
            let rough = self.rng.bipolar() as f64 * self.grain * swell;
            self.force * self.speed * (self.tone_share * knock + (1.0 - self.tone_share) * rough)
        } else {
            self.ring = self.ring.saturating_sub(1);
            if self.ring == 0 {
                self.low = 0.0;
                for m in &mut self.modes {
                    m.y1 = 0.0;
                    m.y2 = 0.0;
                }
                return 0.0;
            }
            0.0
        };
        self.low += self.low_k * (x - self.low);
        let mut out = self.low;
        for m in &mut self.modes {
            out += m.step(self.low);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::presets::Preset;
    use super::*;

    const SR: f64 = 48000.0;
    const OPEN: f64 = 0.65;

    /// Every sample of one move, and how many windings the finger passed.
    fn run(s: &mut Scrape, from: f64, to: f64, secs: f64) -> (Vec<f64>, f64) {
        s.start(from, to, secs, 1.0, 7);
        let (mut out, mut passed) = (Vec::new(), 0.0);
        while s.sounds() {
            let moving = s.left > 0;
            out.push(s.step());
            if moving {
                passed += s.turn;
            }
        }
        (out, passed)
    }

    fn rms(x: &[f64]) -> f64 {
        (x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    #[test]
    fn only_wound_strings_squeak() {
        for (preset, wound) in [(Preset::Steel, [false, false, true, true, true, true]), (Preset::Nylon, [false, false, false, true, true, true])] {
            for (i, p) in preset.strings_with(Default::default()).iter().enumerate() {
                let (x, _) = run(&mut Scrape::new(p, OPEN, SR), 0.55, 0.45, 0.1);
                assert_eq!(!x.is_empty() && rms(&x) > 0.0, wound[i], "{preset:?} string {}", i + 1);
            }
        }
    }

    /// The windings under 10 cm of string pass once each, however fast.
    #[test]
    fn every_winding_on_the_way_knocks_once() {
        for p in &Preset::Steel.strings_with(Default::default())[2..] {
            for secs in [0.05, 0.1, 0.4] {
                let (_, passed) = run(&mut Scrape::new(p, OPEN, SR), 0.55, 0.45, secs);
                let there = 0.1 / p.winding;
                assert!((passed / there - 1.0).abs() < 0.05, "{passed:.0} of {there:.0} windings in {secs} s");
            }
        }
    }

    /// Twice the speed is about twice as loud (Pakarinen, Penttinen and Bank
    /// 2007); the lengthwise modes take a different share each time.
    #[test]
    fn a_faster_finger_is_louder_and_then_it_is_quiet() {
        let p = &Preset::Steel.strings_with(Default::default())[5];
        let mut s = Scrape::new(p, OPEN, SR);
        let (slow, _) = run(&mut s, 0.55, 0.45, 0.2);
        let (fast, _) = run(&mut s, 0.45, 0.55, 0.1);
        let ratio = rms(&fast[..4800]) / rms(&slow[..9600]);
        assert!((1.4..2.8).contains(&ratio), "{ratio:.2} times as loud at twice the speed");
        assert!(slow.iter().chain(&fast).all(|v| v.is_finite() && v.abs() < 20.0));
        assert!(!s.sounds() && s.low == 0.0);
        // the low E of either set has rung out before it is cut off
        for preset in [Preset::Steel, Preset::Nylon] {
            let (x, _) = run(&mut Scrape::new(&preset.strings_with(Default::default())[5], OPEN, SR), 0.45, 0.55, 0.1);
            let left = rms(&x[x.len() - 480..]) / rms(&x[..4800]);
            assert!(left < 3e-3, "{preset:?}: it still rings, {:.0} dB down", 20.0 * left.log10());
        }
    }

    /// The noise is as loud at 96 kHz as at 48. Heard alone: the tone, which
    /// is as loud at any rate, would cover the difference. Without `grain`
    /// it is some 3 dB softer, and this limit catches that.
    #[test]
    fn the_noise_is_as_loud_at_any_sample_rate() {
        for preset in [Preset::Steel, Preset::Nylon] {
            let p = &preset.strings_with(Default::default())[5];
            let noise = |sr: f64, corrected: bool| {
                let mut s = Scrape::new(p, OPEN, sr);
                s.tone_share = 0.0;
                if !corrected {
                    s.grain = 1.0;
                }
                let (x, _) = run(&mut s, 0.55, 0.45, 0.2);
                20.0 * rms(&x[..(0.2 * sr) as usize]).log10()
            };
            let off = noise(96_000.0, true) - noise(SR, true);
            assert!(off.abs() < 1.5, "{preset:?}: {off:+.1} dB at 96 kHz");
            let bare = noise(96_000.0, false) - noise(SR, false);
            assert!(bare < -1.5, "{preset:?}: {bare:+.1} dB without the correction, so this test proves nothing");
        }
    }
}
