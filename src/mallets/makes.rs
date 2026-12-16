// src/mallets/makes.rs
//
// The instruments, as numbers. See mod.rs for what they share.
//
// The marimba, vibraphone, xylophone and glockenspiel are measured: their
// overtone tunings, ringing times, the tubes' Q and level, and what the
// overtones' levels say about the mallets come from the University of
// Iowa's recordings of 29 bars (numbers only; none of their audio is here).
// Three things made the tables short. In one material every overtone's loss
// follows one law of its frequency. A bar feeding a tube fits the rise and
// fall of a marimba's fundamental within 0.5 dB. And one level for each
// overtone holds over the whole keyboard within about 4 dB, once the mallet
// is solved. Bars' masses are length x width x depth x density.
//
// The celesta, chimes, kalimba, music box and electric pianos have no such
// recordings behind them: their overtones are the textbook's (Fletcher and
// Rossing, The Physics of Musical Instruments, ch. 2 and 19-20), the rest
// is plausible size and weight, set by hand.

use super::MalletParams;

/// `(key, value)` anchors, straight lines between, held at the ends.
pub type Table = &'static [(f64, f64)];

pub fn at(t: Table, k: f64) -> f64 {
    let i = t.partition_point(|a| a.0 <= k).clamp(1, t.len().max(2) - 1);
    if t.len() == 1 {
        return t[0].1;
    }
    let ((a, va), (b, vb)) = (t[i - 1], t[i]);
    va + (vb - va) * ((k - a) / (b - a)).clamp(0.0, 1.0)
}

/// The same in the logarithm.
pub fn at_log(t: Table, k: f64) -> f64 {
    let i = t.partition_point(|a| a.0 <= k).clamp(1, t.len().max(2) - 1);
    if t.len() == 1 {
        return t[0].1;
    }
    let ((a, va), (b, vb)) = (t[i - 1], t[i]);
    va * (vb / va).powf(((k - a) / (b - a)).clamp(0.0, 1.0))
}

/// How a bar is held.
#[derive(Clone, Copy, PartialEq)]
pub enum Beam {
    /// hung at its nodes, both ends free
    Free,
    /// clamped at one end: a tine or a reed
    Clamped,
}

/// Roots of cosh x cos x = 1 and = -1.
const FREE: [f64; 8] = [4.730041, 7.853205, 10.995608, 14.137165, 17.278760, 20.420352, 23.561945, 26.703538];
const CLAMPED: [f64; 8] = [1.875104, 4.694091, 7.854757, 10.995541, 14.137168, 17.278760, 20.420352, 23.561945];

impl Beam {
    /// Deflection of bending mode `wave` (1, 2, ..) at `x` of the length
    /// (from the clamp), one on average over the bar in the square. Wave 0
    /// is a mode with no such shape: a twist, or a tube's.
    pub fn shape(self, wave: usize, x: f64) -> f64 {
        if wave == 0 {
            return 0.7;
        }
        let b = if self == Beam::Free { FREE } else { CLAMPED }[wave - 1];
        if self == Beam::Free {
            // the far half mirrors the near one
            let (x, turn) = if x > 0.5 { (1.0 - x, if wave % 2 == 0 { -1.0 } else { 1.0 }) } else { (x, 1.0) };
            let a = (b.cosh() - b.cos()) / (b.sinh() - b.sin());
            turn * ((b * x).cosh() + (b * x).cos() - a * ((b * x).sinh() + (b * x).sin()))
        } else {
            let a = (b.cosh() + b.cos()) / (b.sinh() + b.sin());
            (b * x).cosh() - (b * x).cos() - a * ((b * x).sinh() - (b * x).sin())
        }
    }

    /// What a head as wide as `patch` of the length leaves of it.
    pub fn blunt(self, wave: usize, patch: f64) -> f64 {
        let b = if self == Beam::Free { FREE } else { CLAMPED }[wave.max(1) - 1];
        let h = 0.5 * b * patch;
        if h > 1e-3 { h.sin() / h } else { 1.0 }
    }
}

/// One mode of the bars.
pub struct Line {
    /// frequency over the fundamental's, at the lowest key and at the highest
    pub ratio: (f64, f64),
    /// which bending mode it is, 0 for the others
    pub wave: usize,
    /// how loudly it speaks for the same motion, dB
    pub db: f64,
}

impl Line {
    pub fn ratio(&self, x: f64) -> f64 {
        self.ratio.0 * (self.ratio.1 / self.ratio.0).powf(x)
    }
}

const fn line(lo: f64, hi: f64, wave: usize, db: f64) -> Line {
    Line { ratio: (lo, hi), wave, db }
}

/// What strikes; `k` in the table `felt`. For a plucked tine `k` is the
/// pull at full strength, N.
pub struct Mallet {
    pub mass: f64,
    pub k: f64,
    pub p: f64,
    pub relax: f64,
}

/// A tube under each bar.
pub struct Tube {
    /// its level on its resonance over the bar's own, dB, and its Q
    pub db: Table,
    pub q: Table,
}

/// What hears a tine: a magnet and coil, or a charged plate.
pub struct Pickup {
    /// how far the tine moves for the field to halve, m
    pub gap: f32,
    /// below this the circuit follows the change, above it the field, Hz
    pub corner: f64,
    pub gain: f32,
}

pub struct Make {
    /// the first is its name, the rest it also answers to
    pub names: &'static [&'static str],
    pub lo: usize,
    pub hi: usize,
    pub beam: Beam,
    pub lines: &'static [Line],
    /// seconds for the fundamental to fall 60 dB
    pub ring: Table,
    /// the overtones' loss, 1/s: a + b f^c, f in kHz
    pub loss: [f64; 3],
    /// one bar, kg
    pub mass: Table,
    /// how far overtones stray from bar to bar
    pub scatter: f64,
    pub head: Mallet,
    pub felt: Table,
    pub pluck: Option<f64>,
    /// where it is struck, as a share of the length: usually, at the most
    /// toward the end, at the most toward the middle; how well one aims;
    /// how wide the head is
    pub place: f64,
    pub end: f64,
    pub middle: f64,
    pub aim: f64,
    pub patch: f64,
    /// speed of the hardest stroke, m/s, and dB from there to the softest
    pub speed: f64,
    pub span: f64,
    pub tube: Option<Tube>,
    pub pickup: Option<Pickup>,
    /// the frame or box: Hz, Q, dB
    pub case: &'static [[f64; 3]],
    /// noise while they touch: level per newton, one-pole colour
    pub grit: (f32, f32),
    /// seconds for a damper to take the fundamental down 60 dB
    pub damper: Table,
    /// level by key, dB
    pub loud: Table,
    /// how far the keys stand apart from left to right
    pub spread: f32,
    pub knobs: MalletParams,
}

impl Make {
    pub fn named(name: &str) -> Option<&'static Make> {
        MAKES.iter().find(|m| m.names.contains(&name))
    }
}

const KNOBS: MalletParams = MalletParams {
    hard: 0.5,
    pos: 0.5,
    decay: 1.0,
    pedal: 0.0,
    damp: 0.0,
    tube: 1.0,
    motor: 0.0,
    depth: 0.5,
    pickup: 0.5,
    noise: 1.0,
    width: 1.0,
};

/// Steel, aluminium and rosewood, as heard in the recordings.
const STEEL: [f64; 3] = [0.6, 5.0, 0.7];
const ALUMINIUM: [f64; 3] = [0.3, 1.9, 1.9];
const ROSEWOOD: [f64; 3] = [0.8, 17.0, 1.25];

pub static MAKES: &[Make] = &[
    Make {
        names: &["marimba"],
        lo: 36,
        hi: 96,
        beam: Beam::Free,
        lines: &[
            line(1.0, 1.0, 1, 0.0),
            line(4.01, 3.93, 2, 0.0),
            line(10.1, 7.6, 3, 0.0),
            line(18.9, 13.0, 4, 0.0),
            // twists
            line(3.02, 2.9, 0, -9.0),
            line(5.03, 5.0, 0, -6.0),
            line(9.1, 7.1, 0, -4.0),
            line(11.1, 8.7, 0, -6.0),
        ],
        ring: &[(36.0, 4.8), (48.0, 3.0), (60.0, 1.65), (72.0, 1.0), (84.0, 0.5), (96.0, 0.25)],
        loss: ROSEWOOD,
        mass: &[(36.0, 1.05), (48.0, 0.62), (60.0, 0.36), (72.0, 0.19), (84.0, 0.105), (96.0, 0.06)],
        scatter: 0.012,
        head: Mallet { mass: 0.030, k: 0.0, p: 2.6, relax: 8e-5 },
        // (nobody plays the top with the mallets for the bottom)
        felt: &[(36.0, 4.4e9), (96.0, 4.4e11)],
        pluck: None,
        place: 0.44,
        end: 0.10,
        middle: 0.5,
        aim: 0.02,
        patch: 0.05,
        speed: 4.0,
        span: 32.0,
        tube: Some(Tube { db: &[(36.0, 22.0), (60.0, 18.0), (84.0, 14.0)], q: &[(36.0, 40.0), (60.0, 34.0), (72.0, 22.0), (96.0, 15.0)] }),
        pickup: None,
        case: &[[112.0, 5.0, -78.0], [270.0, 7.0, -84.0]],
        grit: (0.0016, 0.25),
        damper: &[(36.0, 0.12)],
        loud: &[(36.0, -62.0), (48.0, -69.0), (60.0, -77.0), (72.0, -85.0), (96.0, -97.0)],
        spread: 0.45,
        knobs: KNOBS,
    },
    Make {
        names: &["vibraphone", "vibes"],
        lo: 53,
        hi: 89,
        beam: Beam::Free,
        lines: &[
            line(1.0, 1.0, 1, 0.0),
            line(4.02, 4.02, 2, -4.0),
            line(10.07, 8.5, 3, 5.0),
            line(15.44, 14.0, 4, -3.0),
            line(11.07, 9.6, 0, -8.0),
            line(18.6, 16.5, 0, -8.0),
        ],
        ring: &[(53.0, 18.0), (65.0, 21.0), (72.0, 15.0), (89.0, 11.0)],
        loss: ALUMINIUM,
        mass: &[(53.0, 0.75), (65.0, 0.50), (77.0, 0.33), (89.0, 0.22)],
        scatter: 0.006,
        head: Mallet { mass: 0.030, k: 0.0, p: 2.5, relax: 4e-5 },
        felt: &[(53.0, 6e10)],
        pluck: None,
        place: 0.44,
        end: 0.08,
        middle: 0.5,
        aim: 0.02,
        patch: 0.04,
        speed: 4.0,
        span: 32.0,
        tube: Some(Tube { db: &[(53.0, 16.0)], q: &[(53.0, 28.0), (65.0, 12.0), (89.0, 7.0)] }),
        pickup: None,
        case: &[[95.0, 4.0, -82.0]],
        grit: (0.0008, 0.3),
        damper: &[(53.0, 0.22), (89.0, 0.12)],
        loud: &[(53.0, -73.0), (67.0, -78.0), (75.0, -83.0), (89.0, -91.0)],
        spread: 0.45,
        knobs: MalletParams { damp: 1.0, motor: 4.6, depth: 0.35, ..KNOBS },
    },
    Make {
        names: &["xylophone", "xylo"],
        lo: 65,
        hi: 108,
        beam: Beam::Free,
        lines: &[
            line(1.0, 1.0, 1, 0.0),
            line(3.02, 2.9, 2, 0.0),
            line(6.7, 4.7, 3, 10.0),
            line(11.1, 7.6, 4, 6.0),
            line(7.1, 5.3, 0, 0.0),
        ],
        ring: &[(65.0, 1.25), (72.0, 1.0), (84.0, 0.43), (96.0, 0.17), (108.0, 0.09)],
        loss: [0.8, 15.0, 1.35],
        mass: &[(65.0, 0.30), (77.0, 0.17), (84.0, 0.12), (96.0, 0.07), (108.0, 0.05)],
        scatter: 0.012,
        head: Mallet { mass: 0.024, k: 0.0, p: 1.9, relax: 1e-5 },
        felt: &[(65.0, 6.4e8)],
        pluck: None,
        place: 0.44,
        end: 0.10,
        middle: 0.5,
        aim: 0.02,
        patch: 0.02,
        speed: 4.0,
        span: 30.0,
        tube: Some(Tube { db: &[(65.0, 12.0), (96.0, 8.0)], q: &[(65.0, 38.0), (72.0, 28.0), (96.0, 14.0)] }),
        pickup: None,
        case: &[[180.0, 5.0, -80.0], [430.0, 6.0, -84.0]],
        grit: (0.0012, 0.5),
        damper: &[(65.0, 0.08)],
        loud: &[(65.0, -82.0), (74.0, -82.0), (91.0, -90.0), (108.0, -80.0)],
        spread: 0.4,
        knobs: KNOBS,
    },
    Make {
        names: &["glockenspiel", "glock"],
        lo: 72,
        hi: 108,
        beam: Beam::Free,
        lines: &[
            line(1.0, 1.0, 1, 0.0),
            line(3.31, 2.9, 2, -15.0),
            line(7.26, 5.5, 3, -7.0),
            line(12.04, 8.7, 4, -18.0),
            line(16.5, 12.6, 5, -13.0),
            line(23.0, 18.0, 6, -16.0),
        ],
        ring: &[(72.0, 6.5), (79.0, 9.6), (96.0, 11.5), (108.0, 8.0)],
        loss: STEEL,
        mass: &[(72.0, 0.62), (84.0, 0.36), (96.0, 0.21), (108.0, 0.13)],
        scatter: 0.01,
        // between the plastic ball and the brass one
        head: Mallet { mass: 0.030, k: 0.0, p: 1.5, relax: 1e-6 },
        felt: &[(72.0, 2.0e9)],
        pluck: None,
        place: 0.44,
        end: 0.05,
        middle: 0.5,
        aim: 0.02,
        patch: 0.01,
        speed: 2.6,
        span: 32.0,
        tube: None,
        pickup: None,
        case: &[[310.0, 5.0, -84.0]],
        grit: (0.0, 0.5),
        damper: &[(72.0, 0.12)],
        loud: &[(72.0, -70.0), (108.0, -88.0)],
        spread: 0.3,
        knobs: KNOBS,
    },
    Make {
        // steel plates under felt hammers, each over a wooden box
        names: &["celesta"],
        lo: 60,
        hi: 108,
        beam: Beam::Free,
        lines: &[
            line(1.0, 1.0, 1, 0.0),
            line(2.74, 2.6, 2, -6.0),
            line(5.3, 4.8, 3, -4.0),
            line(8.7, 7.6, 4, -8.0),
            line(12.8, 11.0, 5, -8.0),
        ],
        ring: &[(60.0, 5.0), (84.0, 3.2), (108.0, 1.6)],
        loss: [1.2, 6.0, 0.8],
        mass: &[(60.0, 0.30), (84.0, 0.11), (108.0, 0.05)],
        scatter: 0.008,
        head: Mallet { mass: 0.007, k: 0.0, p: 2.4, relax: 5e-5 },
        felt: &[(60.0, 4e9), (108.0, 4e10)],
        pluck: None,
        place: 0.40,
        end: 0.10,
        middle: 0.5,
        aim: 0.004,
        patch: 0.05,
        speed: 3.5,
        span: 28.0,
        tube: Some(Tube { db: &[(60.0, 15.0)], q: &[(60.0, 14.0)] }),
        pickup: None,
        case: &[[140.0, 4.0, -70.0], [330.0, 6.0, -76.0]],
        grit: (0.002, 0.15),
        damper: &[(60.0, 0.20), (108.0, 0.10)],
        loud: &[(60.0, -62.0), (70.0, -70.0), (89.0, -84.0), (108.0, -90.0)],
        spread: 0.3,
        knobs: MalletParams { damp: 1.0, ..KNOBS },
    },
    Make {
        // brass tubes hit at the top: no mode of theirs is the note, the ear
        // makes it up an octave under the fourth
        names: &["chimes", "tubular"],
        lo: 55,
        hi: 79,
        beam: Beam::Free,
        lines: &[
            line(0.222, 0.222, 1, -14.0),
            line(0.617, 0.617, 2, -10.0),
            line(1.21, 1.21, 3, -6.0),
            line(2.0, 2.0, 4, 0.0),
            line(2.97, 2.97, 5, 0.0),
            line(4.10, 4.10, 6, -1.0),
            line(5.37, 5.37, 7, -4.0),
            line(6.80, 6.80, 8, -8.0),
        ],
        ring: &[(55.0, 24.0), (79.0, 15.0)],
        loss: [0.45, 0.55, 1.1],
        mass: &[(55.0, 3.2), (79.0, 1.9)],
        scatter: 0.004,
        head: Mallet { mass: 0.24, k: 0.0, p: 1.8, relax: 2e-5 },
        felt: &[(55.0, 6e8)],
        pluck: None,
        place: 0.03,
        end: 0.01,
        middle: 0.22,
        aim: 0.006,
        patch: 0.01,
        speed: 2.5,
        span: 30.0,
        tube: None,
        pickup: None,
        case: &[[70.0, 4.0, -90.0]],
        grit: (0.0003, 0.4),
        damper: &[(55.0, 0.6), (79.0, 0.4)],
        loud: &[(55.0, -65.0)],
        spread: 0.3,
        knobs: MalletParams { damp: 1.0, pedal: 1.0, ..KNOBS },
    },
    Make {
        // thumb pianos: spring steel over a bridge on a small hollow box
        names: &["kalimba"],
        lo: 52,
        hi: 91,
        beam: Beam::Clamped,
        lines: &[line(1.0, 1.0, 1, 0.0), line(5.9, 5.6, 2, -8.0), line(15.6, 14.5, 3, -12.0)],
        ring: &[(52.0, 3.2), (72.0, 2.0), (91.0, 0.9)],
        loss: [4.0, 7.0, 0.9],
        mass: &[(52.0, 0.0045), (91.0, 0.0016)],
        scatter: 0.05,
        head: Mallet { mass: 0.0, k: 6.0, p: 1.0, relax: 0.0 },
        felt: &[(52.0, 1.0)],
        pluck: Some(0.012),
        place: 0.95,
        end: 0.65,
        middle: 0.985,
        aim: 0.02,
        patch: 0.02,
        speed: 1.0,
        span: 26.0,
        tube: None,
        pickup: None,
        case: &[[165.0, 7.0, -36.0], [390.0, 11.0, -40.0], [880.0, 14.0, -46.0]],
        grit: (0.004, 0.35),
        damper: &[(52.0, 0.10)],
        loud: &[(52.0, -69.0), (91.0, -78.0)],
        spread: 0.35,
        knobs: KNOBS,
    },
    Make {
        // a steel comb and a pin barrel in a little wooden box
        names: &["musicbox"],
        lo: 60,
        hi: 108,
        beam: Beam::Clamped,
        lines: &[line(1.0, 1.0, 1, 0.0), line(6.27, 6.1, 2, -4.0), line(17.5, 16.5, 3, -8.0)],
        ring: &[(60.0, 3.5), (84.0, 2.4), (108.0, 0.9)],
        loss: [1.6, 2.4, 0.9],
        mass: &[(60.0, 0.0016), (108.0, 0.0003)],
        scatter: 0.03,
        head: Mallet { mass: 0.0, k: 2.0, p: 1.0, relax: 0.0 },
        felt: &[(60.0, 1.0)],
        pluck: Some(0.006),
        place: 0.97,
        end: 0.75,
        middle: 0.985,
        aim: 0.004,
        patch: 0.01,
        speed: 1.0,
        span: 14.0,
        tube: None,
        pickup: None,
        case: &[[430.0, 9.0, -44.0], [1100.0, 12.0, -48.0], [2300.0, 14.0, -52.0]],
        grit: (0.002, 0.7),
        damper: &[(60.0, 0.05)],
        loud: &[(60.0, -71.0), (108.0, -84.0)],
        spread: 0.2,
        knobs: KNOBS,
    },
    Make {
        // a hammer under a steel tine, a magnet at its tip
        names: &["epiano", "epiano=tine"],
        lo: 28,
        hi: 100,
        beam: Beam::Clamped,
        lines: &[line(1.0, 1.0, 1, 0.0), line(7.1, 6.6, 2, 0.0), line(20.2, 18.5, 3, -4.0)],
        ring: &[(28.0, 14.0), (60.0, 9.0), (84.0, 4.0), (100.0, 1.8)],
        loss: [3.0, 3.5, 0.8],
        mass: &[(28.0, 0.030), (60.0, 0.0075), (100.0, 0.0022)],
        scatter: 0.03,
        head: Mallet { mass: 0.011, k: 0.0, p: 2.2, relax: 6e-5 },
        felt: &[(28.0, 5e7), (60.0, 9e8), (100.0, 6e10)],
        pluck: None,
        place: 0.30,
        end: 0.45,
        middle: 0.12,
        aim: 0.002,
        patch: 0.05,
        speed: 3.2,
        span: 26.0,
        tube: None,
        pickup: Some(Pickup { gap: 0.0026, corner: 6000.0, gain: 32.0 }),
        case: &[],
        grit: (0.0, 0.2),
        damper: &[(28.0, 0.25), (100.0, 0.08)],
        loud: &[(28.0, 0.0), (60.0, 0.0), (84.0, 5.0), (100.0, 10.0)],
        spread: 0.0,
        knobs: MalletParams { damp: 1.0, ..KNOBS },
    },
    Make {
        // a felt hammer on a steel reed between two charged plates
        names: &["epiano=reed"],
        lo: 33,
        hi: 96,
        beam: Beam::Clamped,
        lines: &[line(1.0, 1.0, 1, 0.0), line(6.6, 6.2, 2, -6.0), line(17.5, 16.5, 3, -12.0)],
        ring: &[(33.0, 6.0), (60.0, 4.0), (96.0, 1.2)],
        loss: [6.0, 9.0, 0.8],
        mass: &[(33.0, 0.0160), (60.0, 0.0040), (96.0, 0.0012)],
        scatter: 0.02,
        head: Mallet { mass: 0.006, k: 0.0, p: 2.3, relax: 1e-4 },
        felt: &[(33.0, 1e8), (60.0, 1.2e9), (96.0, 3e10)],
        pluck: None,
        place: 0.45,
        end: 0.70,
        middle: 0.25,
        aim: 0.002,
        patch: 0.08,
        speed: 2.6,
        span: 26.0,
        tube: None,
        pickup: Some(Pickup { gap: 0.0020, corner: 700.0, gain: 4.0 }),
        case: &[],
        grit: (0.0, 0.2),
        damper: &[(33.0, 0.2), (96.0, 0.08)],
        loud: &[(33.0, 0.0), (60.0, 0.0), (84.0, 6.0), (96.0, 10.0)],
        spread: 0.0,
        knobs: MalletParams { damp: 1.0, pickup: 0.35, ..KNOBS },
    },
];
