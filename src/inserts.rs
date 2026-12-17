// src/inserts.rs
//
// A track strip's inserts: the things a console channel puts between the
// tape return and the fader. Every one is OUT by default, and out means
// bit-identical: a strip that never had an insert set never runs one.
//
//   Eq3      low shelf, peaking mid, high shelf (RBJ cookbook biquads)
//   StripFilter  automatable resonant multimode filter (LP/BP/HP, 24 or 12
//            dB/oct ZDF/TPT SVF) with pre-drive into stage saturation
//   Dist     a drive stage with six circuits on a switch: tanh, hard
//            clip, foldback, a one-sided tanh (the four waveshapers
//            antialiased by first-order ADAA), bitcrush and sample-rate
//            reduction (the two lo-fi converters, deliberately
//            un-antialiased: their aliasing is the sound)
//   Ott      three bands, each pulled towards the same level (`ott=`)
//   Shaper   a tempo-synced volume shaper: a named curve (`pump`, `saw`,
//            `ramp`, `sine`, `square`, `tri`) or a trance-gate step
//            pattern (`x.x.xx.x`), riding the song's beat clock
//   Imager   the stereo image (`stereo=`): narrows a track toward mono,
//            or widens it, a mono source too, without touching its mono
//            sum, all of it or only its top (`stereo_from=`)
//   MonoBelow  no side under a frequency (`mono_below=`), and the mono sum
//            untouched too
//
// Levels here are BUS units: the strip runs in volts, and the caller
// converts with the same factor the strip compressor uses, so "1.0" is
// 0 dBFS at unity master volume and a drive threshold means the same
// thing on every track.

use std::f64::consts::{LN_10, LN_2, PI};

use crate::voice_manager::DcBlocker;

/// First-order antiderivative antialiasing for a memoryless shaper `f`
/// with antiderivative `big_f` (Parker et al., DAFx-16):
/// y[n] = (F(x[n]) - F(x[n-1])) / (x[n] - x[n-1]), falling back to
/// f(midpoint) when the step is too small to divide by. In f64: the
/// antiderivatives grow with the drive, and f32 differences of them are
/// audibly noisy at the ill-conditioned edge.
#[derive(Clone, Copy, Default)]
struct Adaa1 {
    x1: f64,
    f1: f64,
}

impl Adaa1 {
    fn seed(&mut self, x: f64, big_f: fn(f64) -> f64) {
        self.x1 = x;
        self.f1 = big_f(x);
    }

    #[inline]
    fn process(&mut self, x: f64, f: fn(f64) -> f64, big_f: fn(f64) -> f64) -> f64 {
        let f0 = big_f(x);
        let dx = x - self.x1;
        let y = if dx.abs() < 1e-6 {
            f(0.5 * (x + self.x1))
        } else {
            (f0 - self.f1) / dx
        };
        self.x1 = x;
        self.f1 = f0;
        y
    }
}

fn tanh_f(x: f64) -> f64 {
    x.tanh()
}

/// ln(cosh(x)), stable for large |x|.
fn ln_cosh(x: f64) -> f64 {
    let a = x.abs();
    a + (-2.0 * a).exp().ln_1p() - LN_2
}

fn clip_f(x: f64) -> f64 {
    x.clamp(-1.0, 1.0)
}

fn clip_big_f(x: f64) -> f64 {
    let a = x.abs();
    if a <= 1.0 {
        0.5 * x * x
    } else {
        a - 0.5
    }
}

/// Triangle foldback: unity inside +/-1, and every excursion past a rail
/// reflects back off it (period 4 in the input).
fn fold_f(x: f64) -> f64 {
    let u = (x + 1.0).rem_euclid(4.0);
    1.0 - (u - 2.0).abs()
}

/// Antiderivative of `fold_f`, piecewise quadratic and periodic (each
/// period integrates to zero), so it stays bounded at any drive.
fn fold_big_f(x: f64) -> f64 {
    let u = (x + 1.0).rem_euclid(4.0);
    if u <= 2.0 {
        0.5 * u * u - u
    } else {
        3.0 * (u - 2.0) - 0.5 * (u * u - 4.0)
    }
}

/// The distortion's circuit switch (`dist_mode`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DistMode {
    Tanh,
    Clip,
    Fold,
    Crush,
    Rate,
    OneSided,
}

impl DistMode {
    pub fn from_value(v: f32) -> Self {
        match v.round() as i32 {
            i32::MIN..=0 => DistMode::Tanh,
            1 => DistMode::Clip,
            2 => DistMode::Fold,
            3 => DistMode::Crush,
            4 => DistMode::Rate,
            _ => DistMode::OneSided,
        }
    }

    fn shaper(self) -> Option<(fn(f64) -> f64, fn(f64) -> f64)> {
        match self {
            DistMode::Tanh | DistMode::OneSided => Some((tanh_f, ln_cosh)),
            DistMode::Clip => Some((clip_f, clip_big_f)),
            DistMode::Fold => Some((fold_f, fold_big_f)),
            DistMode::Crush | DistMode::Rate => None,
        }
    }
}

/// The waveshapers' drive at full `dist`, dB.
pub const DIST_MAX_DRIVE_DB: f64 = 36.0;

/// How far off centre the one-sided circuit rests at full drive, in the
/// shaper's own units (the fuzz's operating point, fuzz.rs). A shaper
/// centred on zero makes only odd-order products, so two notes never
/// give their plain difference; off centre they do, and G3 with E4 plays
/// a C3. The offset grows with the drive, so `dist` near 0 is still
/// next to nothing.
const ONE_SIDED_BIAS: f64 = 0.9;

/// A strip's drive stage. `dist` (0..1) is the amount: for the four
/// waveshapers it is input drive (0..+36 dB, and the output comes back
/// down by half the drive in dB, so a harder setting is denser and a bit
/// louder rather than 36 dB louder); for bitcrush it is the word length
/// (16 bits down to 2); for rate reduction the hold rate (the full rate
/// down 7 octaves, 48 kHz -> 375 Hz). `dist_mix` blends it with the dry
/// signal.
#[derive(Clone)]
pub struct Dist {
    amount: f32,
    amount_cur: f32,
    mix: f32,
    mix_cur: f32,
    mode: DistMode,
    smooth_k: f32,
    adaa: [Adaa1; 2],
    held: [f32; 2],
    phase: f32,
    /// What the one-sided circuit's uneven clipping leaves at 0 Hz.
    dc: [DcBlocker; 2],
    sample_rate: f32,
    /// Running since the last bypass; a shaper coming back in seeds its
    /// ADAA memory from the signal so its first quotient spans one step.
    running: bool,
}

impl Dist {
    pub fn new(sample_rate: f32) -> Self {
        Dist {
            amount: 0.0,
            amount_cur: 0.0,
            mix: 1.0,
            mix_cur: 1.0,
            mode: DistMode::Tanh,
            smooth_k: crate::smoothing::approach(crate::smoothing::KNOB_SMOOTH_S, sample_rate),
            adaa: [Adaa1::default(); 2],
            held: [0.0; 2],
            phase: 0.0,
            dc: [DcBlocker::new(sample_rate); 2],
            sample_rate,
            running: false,
        }
    }

    pub fn set_amount(&mut self, v: f32) {
        if v.is_finite() {
            self.amount = v.clamp(0.0, 1.0);
        }
    }

    pub fn set_mix(&mut self, v: f32) {
        if v.is_finite() {
            self.mix = v.clamp(0.0, 1.0);
        }
    }

    /// Guarded: re-asserting the switch position must not reseed the
    /// shaper memory (design.md, setter idempotence).
    pub fn set_mode(&mut self, v: f32) {
        let mode = DistMode::from_value(v);
        if mode != self.mode {
            self.mode = mode;
            self.running = false;
        }
    }

    pub fn mode(&self) -> DistMode {
        self.mode
    }

    /// Whether the stage is in the signal path at all.
    pub fn is_active(&self) -> bool {
        self.amount > 0.0 || self.amount_cur > 1e-5
    }

    /// One stereo sample in bus units.
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.amount_cur += (self.amount - self.amount_cur) * self.smooth_k;
        self.mix_cur += (self.mix - self.mix_cur) * self.smooth_k;
        if self.amount == 0.0 && self.amount_cur <= 1e-5 {
            self.amount_cur = 0.0;
            self.running = false;
            return (l, r);
        }
        let a = self.amount_cur as f64;
        let input = [l, r];
        let mut wet = [0.0f32; 2];
        match self.mode.shaper() {
            Some((f, big_f)) => {
                let g = (a * DIST_MAX_DRIVE_DB / 20.0 * LN_10).exp();
                let out_g = 1.0 / g.sqrt();
                let one_sided = self.mode == DistMode::OneSided;
                let bias = ONE_SIDED_BIAS * (1.0 - 1.0 / g);
                let rest = f(bias);
                if one_sided && !self.running {
                    self.dc = [DcBlocker::new(self.sample_rate); 2];
                }
                for c in 0..2 {
                    let mut u = input[c] as f64 * g;
                    if one_sided {
                        u += bias;
                    }
                    if !self.running {
                        self.adaa[c].seed(u, big_f);
                    }
                    let y = self.adaa[c].process(u, f, big_f);
                    wet[c] = if one_sided {
                        self.dc[c].process(((y - rest) * out_g) as f32)
                    } else {
                        (y * out_g) as f32
                    };
                }
            }
            None if self.mode == DistMode::Crush => {
                let bits = 16.0 - 14.0 * a;
                let q = (bits - 1.0).exp2();
                for c in 0..2 {
                    wet[c] = ((input[c] as f64 * q).round() / q) as f32;
                }
            }
            None => {
                // Sample-and-hold at the reduced rate: a fractional
                // clock, so the rate sweeps smoothly under automation
                let step = (-7.0 * a).exp2() as f32;
                self.phase += step;
                if self.phase >= 1.0 || !self.running {
                    self.phase = self.phase.fract();
                    self.held = input;
                }
                wet = self.held;
            }
        }
        self.running = true;
        let m = self.mix_cur;
        if m >= 1.0 {
            // fully wet is exactly the wet signal (the blend's arithmetic
            // would leave the dry signal's rounding in it)
            return (wet[0], wet[1]);
        }
        (l + m * (wet[0] - l), r + m * (wet[1] - r))
    }
}

/// Three bands, each pulled towards the same level (`ott=`): what is louder
/// comes down, what is softer comes up, so a sound stays dense and bright
/// whatever its filters do. `amount` (0..1) is how much of the way, in dB:
/// at 0.5, two moments 20 dB apart end up 10 dB apart.
///
/// The bands are three octaves each, 30 Hz to 15 kHz, and get a third of
/// -18 dBFS each (mean power, a full-scale square being 0): a sound with as
/// much in every octave leans towards -18. One-pole cuts part them. They are
/// shallow, but they add up to the input exactly, and no two bands are ever in
/// opposite phase: whatever the gains, a lone tone never falls into a hole
/// between them.
///
/// A band is never turned up more than 12 dB, and the further it is under
/// FLOOR the less it moves. From an amount of 0.5 up, hiss at -80 dBFS comes
/// up by 0.1 dB, at -70 by 1, at -60 by 6 and at -50 by 10, and the end of a
/// note from -48 to about -37.
///
/// A gain comes down as fast as the level is known and goes up slower. So a
/// hit after a pause comes in at its own level, not on a gain that shot up as
/// it began. Over a tail that has already come up it starts louder, until the
/// gain is down again: nothing here looks ahead.
///
/// A plain part of the strip, not a box: turning it in while playing asks
/// for no memory.
#[derive(Clone)]
pub struct Ott {
    /// In the path from the moment its amount leaves 0 until it is back
    /// there and every gain is 1 again.
    on: bool,
    amount: f32,
    amount_cur: f32,
    /// What lies under each cut, of both sides.
    under: [[f32; 2]; 2],
    cut_k: [f32; 2],
    /// Each band's mean power, both sides together.
    power: [f32; 3],
    /// Its gain, on its way to what the power asked for.
    gain: [f32; 3],
    step: [f32; 3],
    /// Samples until the gains are worked out again.
    left: usize,
    power_k: f32,
    rise_k: f32,
    amount_k: f32,
}

impl Ott {
    /// Where the bands part, Hz.
    const CUTS: [f32; 2] = [240.0, 1920.0];
    /// The power each is pulled to: a third of -18 dBFS.
    const TARGET: f32 = 0.005_283;
    /// 12 dB up.
    const MOST: f32 = 4.0;
    /// How long a band's power is averaged.
    const MEAN_S: f32 = 0.010;
    /// How slowly a gain goes up. (As fast as it comes down, it shoots up
    /// while a sound begins, and it follows the swings of a low tone and bends
    /// it: at 0.5, 41 Hz at -12 dBFS got 2.3 % of harmonics, and gets 0.3 %
    /// this way. In 20 ms the quiet moments of a drum loop come up by 0.4 to
    /// 1.3 dB more, its hits stand out less, and a bass is no fuller.)
    const RISE_S: f32 = 0.050;
    /// -60 dBFS: here a band moves half as far as it would, 10 dB lower a
    /// tenth.
    const FLOOR: f32 = 1e-6;
    /// The gains are worked out every 8 samples and reached in a line.
    const EVERY: usize = 8;

    pub fn new(sample_rate: f32) -> Self {
        use crate::smoothing::{approach, one_pole, KNOB_SMOOTH_S};
        Self {
            on: false,
            amount: 0.0,
            amount_cur: 0.0,
            under: [[0.0; 2]; 2],
            cut_k: Self::CUTS.map(|hz| one_pole(hz, sample_rate)),
            power: [0.0; 3],
            gain: [1.0; 3],
            step: [0.0; 3],
            left: 0,
            power_k: approach(Self::MEAN_S, sample_rate),
            rise_k: approach(Self::RISE_S, sample_rate / Self::EVERY as f32),
            amount_k: approach(KNOB_SMOOTH_S, sample_rate / Self::EVERY as f32),
        }
    }

    /// Turn it, gliding there, or `at_once` (before the first note).
    pub fn set_amount(&mut self, v: f32, at_once: bool) {
        if !v.is_finite() {
            return;
        }
        self.amount = v.clamp(0.0, 1.0);
        if self.amount > 0.0 && !self.on {
            // in from out: nothing is left from the last time
            self.on = true;
            self.amount_cur = 0.0;
            self.under = [[0.0; 2]; 2];
            (self.power, self.gain, self.step) = ([0.0; 3], [1.0; 3], [0.0; 3]);
            self.left = 0;
        }
        if at_once {
            self.amount_cur = self.amount;
        }
    }

    pub fn is_active(&self) -> bool {
        self.on
    }

    /// One stereo sample in bus units.
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.left == 0 {
            self.work_out_the_gains();
        }
        self.left -= 1;
        for (gain, step) in self.gain.iter_mut().zip(self.step) {
            *gain += step;
        }
        let mut out = [0.0f32; 2];
        let mut power = [0.0f32; 3];
        for (c, x) in [l, r].into_iter().enumerate() {
            for (under, k) in self.under.iter_mut().zip(self.cut_k) {
                under[c] += k * (x - under[c]);
            }
            let [low, upto] = [self.under[0][c], self.under[1][c]];
            for (i, band) in [low, upto - low, x - upto].into_iter().enumerate() {
                out[c] += band * self.gain[i];
                power[i] += 0.5 * band * band;
            }
        }
        for (mean, now) in self.power.iter_mut().zip(power) {
            *mean += (now - *mean) * self.power_k;
        }
        (out[0], out[1])
    }

    fn work_out_the_gains(&mut self) {
        use crate::smoothing::flush;
        self.left = Self::EVERY;
        if self.amount == 0.0 && self.gain.iter().all(|g| (g - 1.0).abs() < 1e-5) {
            // turned out, and a wire again: it leaves the path
            self.on = false;
            return;
        }
        self.amount_cur = flush(self.amount_cur + (self.amount - self.amount_cur) * self.amount_k);
        for i in 0..3 {
            let power = flush(self.power[i]);
            self.power[i] = power;
            let all = (0.5 * self.amount_cur * (Self::TARGET / (power + 1e-20)).ln()).exp().min(Self::MOST);
            let to = 1.0 + (all - 1.0) * power / (power + Self::FLOOR);
            let way = to - self.gain[i];
            // (Turned to 0, the last bit of the way up goes in one go, 0.02 dB:
            // a slow one would be too small for an f32 next to 1, and never
            // arrive. Only then: a gain that climbs gently is never further
            // behind than that, and would not be slowed at all.)
            let arrives = self.amount == 0.0 && way < 2e-3;
            let way = if way > 0.0 && !arrives { way * self.rise_k } else { way };
            self.step[i] = way / Self::EVERY as f32;
        }
        self.under = self.under.map(|sides| sides.map(flush));
    }
}

/// One RBJ biquad, transposed direct form II, stereo, in f64 (a 20 Hz
/// shelf at 192 kHz puts the poles a hair from the unit circle).
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Biquad {
    fn identity() -> Self {
        Biquad {
            b: [1.0, 0.0, 0.0],
            a: [0.0, 0.0],
            z: [[0.0; 2]; 2],
        }
    }

    fn set(&mut self, b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) {
        self.b = [b0 / a0, b1 / a0, b2 / a0];
        self.a = [a1 / a0, a2 / a0];
    }

    #[inline]
    fn process(&mut self, c: usize, x: f64) -> f64 {
        let z = &mut self.z[c];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }

    /// A second-order Butterworth low-pass or high-pass.
    fn butterworth(hz: f64, high: bool, sample_rate: f32) -> Self {
        let (sin, cos) = (2.0 * PI * hz / sample_rate as f64).sin_cos();
        let alpha = sin / 2f64.sqrt();
        let mut f = Self::identity();
        let (b0, b1) = match high {
            true => (0.5 * (1.0 + cos), -1.0 - cos),
            false => (0.5 * (1.0 - cos), 1.0 - cos),
        };
        f.set(b0, b1, b0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha);
        f
    }

    /// Let a tail that nobody hears end, before its numbers turn denormal.
    fn flush(&mut self) {
        for z in self.z.iter_mut().flatten().filter(|z| z.abs() < 1e-30) {
            *z = 0.0;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum BandKind {
    LowShelf,
    Peak,
    HighShelf,
}

#[derive(Clone)]
struct Band {
    kind: BandKind,
    gain_db: f32,
    freq: f32,
    q: f32,
    /// In the path once its gain has ever left 0 dB; it then stays in
    /// (a band at 0 dB is the identity), so riding a gain back through
    /// zero never drops the filter's memory mid-note.
    on: bool,
    filt: Biquad,
}

impl Band {
    fn new(kind: BandKind, freq: f32) -> Self {
        Band {
            kind,
            gain_db: 0.0,
            freq,
            q: 0.7,
            on: false,
            filt: Biquad::identity(),
        }
    }

    fn design(&mut self, sample_rate: f32) {
        let fs = sample_rate as f64;
        let f0 = (self.freq as f64).clamp(10.0, 0.45 * fs);
        let w0 = 2.0 * PI * f0 / fs;
        let (sn, cs) = w0.sin_cos();
        let big_a = 10f64.powf(self.gain_db as f64 / 40.0);
        match self.kind {
            BandKind::Peak => {
                let alpha = sn / (2.0 * (self.q as f64).max(0.05));
                self.filt.set(
                    1.0 + alpha * big_a,
                    -2.0 * cs,
                    1.0 - alpha * big_a,
                    1.0 + alpha / big_a,
                    -2.0 * cs,
                    1.0 - alpha / big_a,
                );
            }
            BandKind::LowShelf | BandKind::HighShelf => {
                // Shelf slope S = 1: the steepest shelf without a bump
                let alpha = sn / 2.0 * std::f64::consts::SQRT_2;
                let k = 2.0 * big_a.sqrt() * alpha;
                let (ap, am) = (big_a + 1.0, big_a - 1.0);
                if self.kind == BandKind::LowShelf {
                    self.filt.set(
                        big_a * (ap - am * cs + k),
                        2.0 * big_a * (am - ap * cs),
                        big_a * (ap - am * cs - k),
                        ap + am * cs + k,
                        -2.0 * (am + ap * cs),
                        ap + am * cs - k,
                    );
                } else {
                    self.filt.set(
                        big_a * (ap + am * cs + k),
                        -2.0 * big_a * (am + ap * cs),
                        big_a * (ap + am * cs - k),
                        ap - am * cs + k,
                        2.0 * (am - ap * cs),
                        ap - am * cs - k,
                    );
                }
            }
        }
    }
}

/// Which knob of the three-band EQ a strip setting turns.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EqKnob {
    LowGain,
    LowFreq,
    MidGain,
    MidFreq,
    MidQ,
    HighGain,
    HighFreq,
}

impl EqKnob {
    /// The knob a song's parameter turns, if it is one of the EQ's.
    pub fn of_param(p: crate::song::Param) -> Option<EqKnob> {
        use crate::song::Param as P;
        match p {
            P::EqLow => Some(EqKnob::LowGain),
            P::EqLowFreq => Some(EqKnob::LowFreq),
            P::EqMid => Some(EqKnob::MidGain),
            P::EqMidFreq => Some(EqKnob::MidFreq),
            P::EqMidQ => Some(EqKnob::MidQ),
            P::EqHigh => Some(EqKnob::HighGain),
            P::EqHighFreq => Some(EqKnob::HighFreq),
            _ => None,
        }
    }
}

/// A channel EQ: low shelf (default corner 100 Hz), peaking mid (1 kHz,
/// Q 0.7), high shelf (8 kHz); every gain in dB, every band out at 0 dB.
#[derive(Clone)]
pub struct Eq3 {
    bands: [Band; 3],
    sample_rate: f32,
}

impl Eq3 {
    pub fn new(sample_rate: f32) -> Self {
        Eq3 {
            bands: [
                Band::new(BandKind::LowShelf, 100.0),
                Band::new(BandKind::Peak, 1000.0),
                Band::new(BandKind::HighShelf, 8000.0),
            ],
            sample_rate,
        }
    }

    /// Turn one knob. Guarded: re-asserting a setting is free and leaves
    /// the filters' memory alone.
    pub fn set(&mut self, knob: EqKnob, v: f32) {
        if !v.is_finite() {
            return;
        }
        let (band, field) = match knob {
            EqKnob::LowGain => (0, 0),
            EqKnob::LowFreq => (0, 1),
            EqKnob::MidGain => (1, 0),
            EqKnob::MidFreq => (1, 1),
            EqKnob::MidQ => (1, 2),
            EqKnob::HighGain => (2, 0),
            EqKnob::HighFreq => (2, 1),
        };
        let b = &mut self.bands[band];
        let slot = match field {
            0 => &mut b.gain_db,
            1 => &mut b.freq,
            _ => &mut b.q,
        };
        if *slot == v {
            return;
        }
        *slot = v;
        if b.gain_db != 0.0 {
            b.on = true;
        }
        b.design(self.sample_rate);
    }

    pub fn is_active(&self) -> bool {
        self.bands.iter().any(|b| b.on)
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut x = [l as f64, r as f64];
        for b in self.bands.iter_mut().filter(|b| b.on) {
            for (c, v) in x.iter_mut().enumerate() {
                *v = b.filt.process(c, *v);
            }
        }
        (x[0] as f32, x[1] as f32)
    }
}

/// Strip filter response and slope switch (`flt_mode`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FltMode {
    /// 24 dB/oct (4-pole cascaded TPT SVF) lowpass.
    Lp24,
    /// 24 dB/oct (two cascaded 2-pole TPT SVF) bandpass, unity peak.
    Bp24,
    /// 24 dB/oct (4-pole cascaded TPT SVF) highpass.
    Hp24,
    /// 12 dB/oct (2-pole TPT SVF) lowpass.
    Lp12,
    /// 12 dB/oct (2-pole TPT SVF) bandpass, unity peak.
    Bp12,
    /// 12 dB/oct (2-pole TPT SVF) highpass.
    Hp12,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum SvfKind {
    Lp,
    Bp,
    Hp,
}

impl FltMode {
    pub fn from_value(v: f32) -> Self {
        match v.round() as i32 {
            i32::MIN..=0 => FltMode::Lp24,
            1 => FltMode::Bp24,
            2 => FltMode::Hp24,
            3 => FltMode::Lp12,
            4 => FltMode::Bp12,
            _ => FltMode::Hp12,
        }
    }

    #[inline]
    fn is_4pole(self) -> bool {
        matches!(self, FltMode::Lp24 | FltMode::Bp24 | FltMode::Hp24)
    }

    #[inline]
    fn kind(self) -> SvfKind {
        match self {
            FltMode::Lp24 | FltMode::Lp12 => SvfKind::Lp,
            FltMode::Bp24 | FltMode::Bp12 => SvfKind::Bp,
            FltMode::Hp24 | FltMode::Hp12 => SvfKind::Hp,
        }
    }
}

/// Pre-drive at full `flt_drive`, dB.
pub const FLT_MAX_DRIVE_DB: f64 = 24.0;

#[inline]
fn svf_step(v0: f64, g: f64, k: f64, ic1: &mut f64, ic2: &mut f64, kind: SvfKind) -> f64 {
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    let a3 = g * a2;
    let v3 = v0 - *ic2;
    let v1 = a1 * *ic1 + a2 * v3;
    let v2 = *ic2 + a2 * *ic1 + a3 * v3;
    *ic1 = 2.0 * v1 - *ic1;
    *ic2 = 2.0 * v2 - *ic2;
    match kind {
        SvfKind::Lp => v2,
        SvfKind::Bp => k * v1,
        SvfKind::Hp => v0 - k * v1 - v2,
    }
}

#[inline]
fn soft_sat(u: f64, sat_k: f64) -> f64 {
    if sat_k <= 1e-9 {
        u
    } else {
        (u * sat_k).tanh() / sat_k
    }
}

/// Automatable resonant multimode strip filter (TPT/ZDF SVF in f64).
/// Audio-rate smoothed in log-frequency, Q, pre-drive and wet/dry mix so
/// fast sweeps and snap openings stay zipper-free and unconditionally
/// stable. At `flt_drive = 0` it is strictly linear; above 0 the pre-drive
/// pushes both the input and resonant stage peaks into smooth tanh
/// saturation with gentle gain compensation.
#[derive(Clone)]
pub struct StripFilter {
    sample_rate: f64,
    max_cutoff: f64,
    mode: FltMode,
    log_cutoff: f64,
    log_cutoff_cur: f64,
    q: f64,
    q_cur: f64,
    drive: f64,
    drive_cur: f64,
    mix: f64,
    mix_cur: f64,
    smooth_k: f64,
    s1_ic1: [f64; 2],
    s1_ic2: [f64; 2],
    s2_ic1: [f64; 2],
    s2_ic2: [f64; 2],
    fresh: bool,
}

impl StripFilter {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate as f64;
        let max_cutoff = (0.46 * sr).min(20_000.0).max(20.0);
        let lc = max_cutoff.log2();
        let q = std::f64::consts::FRAC_1_SQRT_2;
        StripFilter {
            sample_rate: sr,
            max_cutoff,
            mode: FltMode::Lp24,
            log_cutoff: lc,
            log_cutoff_cur: lc,
            q,
            q_cur: q,
            drive: 0.0,
            drive_cur: 0.0,
            mix: 1.0,
            mix_cur: 1.0,
            smooth_k: crate::smoothing::approach(0.003, sample_rate) as f64,
            s1_ic1: [0.0; 2],
            s1_ic2: [0.0; 2],
            s2_ic1: [0.0; 2],
            s2_ic2: [0.0; 2],
            fresh: true,
        }
    }

    /// Guarded: re-asserting the same mode leaves integrator state untouched.
    pub fn set_mode(&mut self, v: f32) {
        if !v.is_finite() {
            return;
        }
        let mode = FltMode::from_value(v);
        if mode != self.mode {
            if mode.is_4pole() && !self.mode.is_4pole() {
                self.s2_ic1 = [0.0; 2];
                self.s2_ic2 = [0.0; 2];
            }
            self.mode = mode;
        }
    }

    pub fn mode(&self) -> FltMode {
        self.mode
    }

    pub fn set_cutoff(&mut self, v: f32) {
        if v.is_finite() {
            let lc = (v as f64).clamp(20.0, self.max_cutoff).log2();
            self.log_cutoff = lc;
            if self.fresh {
                self.log_cutoff_cur = lc;
            }
        }
    }

    pub fn set_q(&mut self, v: f32) {
        if v.is_finite() {
            let q = (v as f64).clamp(0.5, 20.0);
            self.q = q;
            if self.fresh {
                self.q_cur = q;
            }
        }
    }

    pub fn set_drive(&mut self, v: f32) {
        if v.is_finite() {
            let d = (v as f64).clamp(0.0, 1.0);
            self.drive = d;
            if self.fresh {
                self.drive_cur = d;
            }
        }
    }

    pub fn set_mix(&mut self, v: f32) {
        if v.is_finite() {
            let m = (v as f64).clamp(0.0, 1.0);
            self.mix = m;
            if self.fresh {
                self.mix_cur = m;
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.mix > 0.0 || self.mix_cur > 1e-5
    }

    /// One stereo sample in bus units.
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.fresh = false;
        let sk = self.smooth_k;
        self.log_cutoff_cur += (self.log_cutoff - self.log_cutoff_cur) * sk;
        self.q_cur += (self.q - self.q_cur) * sk;
        self.drive_cur += (self.drive - self.drive_cur) * sk;
        self.mix_cur += (self.mix - self.mix_cur) * sk;
        if self.mix == 0.0 && self.mix_cur <= 1e-5 {
            self.mix_cur = 0.0;
            self.s1_ic1 = [0.0; 2];
            self.s1_ic2 = [0.0; 2];
            self.s2_ic1 = [0.0; 2];
            self.s2_ic2 = [0.0; 2];
            return (l, r);
        }
        let fc = self.log_cutoff_cur.exp2().clamp(20.0, self.max_cutoff);
        let g = (PI * fc / self.sample_rate).tan();
        let kind = self.mode.kind();
        let is_4pole = self.mode.is_4pole();
        let (k1, k2) = match self.mode {
            FltMode::Lp24 | FltMode::Hp24 => {
                // 4th-order Butterworth pole Qs at default q = 1/sqrt(2)
                // (zero passband ripple, -3 dB at fc, -24 dB/oct stopband),
                // scaled smoothly so Q1 * Q2 = q for resonant peaks.
                const Q1_BUTT: f64 = 1.306_562_964_876_376_6;
                const Q2_BUTT: f64 = 0.541_196_100_146_197;
                let s = (self.q_cur / std::f64::consts::FRAC_1_SQRT_2).sqrt();
                (1.0 / (Q1_BUTT * s), 1.0 / (Q2_BUTT * s))
            }
            FltMode::Bp24 => {
                let k = 1.0 / self.q_cur;
                (k, k)
            }
            FltMode::Lp12 | FltMode::Bp12 | FltMode::Hp12 => (1.0 / self.q_cur, 0.0),
        };
        let driven = self.drive_cur > 1e-6;
        let (pre, post, sat_k) = if driven {
            let pre = (self.drive_cur * FLT_MAX_DRIVE_DB / 20.0 * LN_10).exp();
            (pre, pre.powf(-0.6), self.drive_cur * 1.25)
        } else {
            (1.0, 1.0, 0.0)
        };
        let input = [l as f64, r as f64];
        let mut wet = [0.0f32; 2];
        for c in 0..2 {
            let x = input[c] * pre;
            let mut y = svf_step(x, g, k1, &mut self.s1_ic1[c], &mut self.s1_ic2[c], kind);
            if driven {
                y = soft_sat(y, sat_k);
            }
            if is_4pole {
                y = svf_step(y, g, k2, &mut self.s2_ic1[c], &mut self.s2_ic2[c], kind);
                if driven {
                    y = soft_sat(y, sat_k);
                }
            }
            wet[c] = (y * post) as f32;
        }
        let m = self.mix_cur as f32;
        if m >= 1.0 {
            return (wet[0], wet[1]);
        }
        (l + m * (wet[0] - l), r + m * (wet[1] - r))
    }
}

/// A volume shaper's curve over one cycle: 1 = open, 0 = fully shaped.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeCurve {
    /// The sidechain pump: shut at the downbeat, an ease-out back to
    /// open by three quarters of the cycle.
    Pump,
    /// Rising ramp, shut to open.
    Saw,
    /// Falling ramp, open to shut.
    Ramp,
    /// Shut at the downbeat, open at half-cycle.
    Sine,
    /// Open the first half, shut the second.
    Square,
    /// Shut, open at half-cycle, shut.
    Tri,
    /// A trance gate: one level per step.
    Steps(Vec<f32>),
}

/// A transient detector, the key of `duck_from=TRACK.onset`: a fast peak
/// follower (0.3 ms attack, 15 ms release) against a slow one (100 ms)
/// that trails it. An onset is the fast follower jumping 6 dB over the
/// slow one, above -50 dBFS, at most once per 40 ms and only after the
/// level has fallen back toward the slow follower, so a held note fires
/// once and a drum loop fires on each hit.
#[derive(Clone, Debug)]
pub struct OnsetDetector {
    fast: f32,
    slow: f32,
    att: f32,
    rel: f32,
    slow_k: f32,
    hold: u32,
    refractory: u32,
    armed: bool,
}

impl OnsetDetector {
    const RISE: f32 = 2.0;
    const REARM: f32 = 1.4;
    const FLOOR: f32 = 0.003_162;

    pub fn new(sample_rate: f32) -> Self {
        Self {
            fast: 0.0,
            slow: 0.0,
            att: crate::smoothing::approach(0.0003, sample_rate),
            rel: (-1.0 / (0.015 * sample_rate)).exp(),
            slow_k: crate::smoothing::approach(0.1, sample_rate),
            hold: 0,
            refractory: (0.04 * sample_rate) as u32,
            armed: true,
        }
    }

    /// One sample of the source (mono, at bus scale): true on an onset.
    #[inline]
    pub fn step(&mut self, x: f32) -> bool {
        let a = x.abs();
        if !a.is_finite() {
            return false;
        }
        if a > self.fast {
            self.fast += (a - self.fast) * self.att;
        } else {
            self.fast *= self.rel;
        }
        self.slow += (self.fast - self.slow) * self.slow_k;
        if self.hold > 0 {
            self.hold -= 1;
        }
        if !self.armed && self.fast < Self::REARM * self.slow {
            self.armed = true;
        }
        if self.armed && self.hold == 0 && self.fast > Self::FLOOR && self.fast > Self::RISE * self.slow
        {
            self.armed = false;
            self.hold = self.refractory;
            return true;
        }
        false
    }
}

/// How far a track pulls others down by sounding, the key of
/// `duck_from=TRACK.level`: its level over some 20 ms on a dB scale, 1 from
/// `full` (dBFS, rms) up, 0 from `SPAN_DB` below that, a straight line between.
/// It remembers nothing older: a part of a song has to dip as the whole does.
#[derive(Clone, Debug)]
pub struct LevelKey {
    /// The mean square.
    square: f32,
    k: f32,
    n: u32,
    /// 0 to 1.
    pub depth: f32,
    /// The most a dip may deepen in one sample when no `duck_attack=` is set:
    /// 5 ms for all of it. A loud note out of silence is read as loud within a
    /// sample, and nothing covers the click that would make in a held pad.
    pub quickest: f32,
}

impl LevelKey {
    /// From none to all of the dip. In recordings of 40 solo singers
    /// (vocadito) the soft notes lie some 11 dB under the loud ones, and the
    /// loudest tenth of the rests some 27: wide enough for the first, narrow
    /// enough to leave out most of the second.
    pub const SPAN_DB: f32 = 24.0;
    /// `duck_level=` when nobody says. From the same 40 takes: here each of
    /// them gets at least 0.6 of the dip on average while it is sung, and 0.18
    /// is left in the rests; at -24 eight of them got less than half.
    pub const FULL_DB: f32 = -33.0;

    pub fn new(sample_rate: f32) -> Self {
        Self { square: 0.0, k: crate::smoothing::approach(0.02, sample_rate), n: 0, depth: 0.0, quickest: 1.0 / (0.005 * sample_rate) }
    }

    /// One sample of the source, at bus scale.
    #[inline]
    pub fn step(&mut self, l: f32, r: f32, full: f32) {
        let x = 0.5 * (l * l + r * r);
        if x.is_finite() {
            self.square = crate::smoothing::flush(self.square + (x - self.square) * self.k);
        }
        // (the level moves far slower than that)
        if self.n % 16 == 0 {
            let db = 10.0 * self.square.max(1e-12).log10();
            self.depth = (1.0 + (db - full) / Self::SPAN_DB).clamp(0.0, 1.0);
        }
        self.n = self.n.wrapping_add(1);
    }
}

/// A duck that takes down only part of the spectrum (`duck_from=kick:..200`):
/// the strip parted at every edge its keys name, each part with its own gain.
/// The parts are the differences of one-pole low-passes, so they add up to the
/// strip again and no phase turns. 6 dB an octave is gentle: a band of 800 Hz
/// to 5 kHz goes down by 10 to 11 dB at most, and what is next to it a little.
#[derive(Clone, Debug)]
pub struct SplitDuck {
    sample_rate: f32,
    /// Going up.
    edges: Vec<SplitEdge>,
    /// The gain of the part under each edge, and of the one over the last:
    /// of the middle, and of the difference between the speakers.
    gain: Vec<[f32; 2]>,
    /// ...and what they all are where no band goes down.
    all: f32,
}

#[derive(Clone, Debug)]
struct SplitEdge {
    hz: f32,
    k: f32,
    /// Everything under it, middle and difference.
    low: [f32; 2],
}

impl SplitDuck {
    /// The sides go half as far down as the middle, where the voice is that
    /// asks for the room: a wide pad stays wide around it. Not so in a band
    /// that is open at the bottom: a kick is in both speakers, and a wide bass
    /// would have wider lows on every one. (On a group bus, whose tracks are
    /// panned already, a part hard left comes back on the right in the band,
    /// inverted, by the formula 15 dB under what it was at full depth.)
    const SIDES: f32 = 0.5;

    pub fn new(sample_rate: f32) -> Self {
        Self { sample_rate, edges: Vec::new(), gain: vec![[1.0; 2]], all: 1.0 }
    }

    /// Part the strip where a band `from..to` (Hz) begins and ends; 0 and
    /// infinity are its open ends.
    pub fn split(&mut self, (from, to): (f32, f32)) {
        for hz in [from, to] {
            let known = self.edges.iter().any(|e| e.hz == hz);
            if known || hz <= 0.0 || !hz.is_finite() {
                continue;
            }
            let at = self.edges.iter().position(|e| e.hz > hz).unwrap_or(self.edges.len());
            let k = crate::smoothing::one_pole(hz, self.sample_rate);
            self.edges.insert(at, SplitEdge { hz, k, low: [0.0; 2] });
            self.gain.push([1.0; 2]);
        }
    }

    /// This sample every part has the gain `all`, unless a band goes deeper.
    pub fn set_all(&mut self, all: f32) {
        self.all = all;
        self.gain.fill([all; 2]);
    }

    /// ...as this one does, if `1 - dip` is less than what it has.
    pub fn dip(&mut self, (from, to): (f32, f32), dip: f32) {
        let sides = if from <= 0.0 { 1.0 } else { Self::SIDES };
        let mut low = 0.0;
        for (i, gain) in self.gain.iter_mut().enumerate() {
            let high = self.edges.get(i).map_or(f32::INFINITY, |e| e.hz);
            if from <= low && high <= to {
                gain[0] = gain[0].min(1.0 - dip);
                gain[1] = gain[1].min(1.0 - sides * dip);
            }
            low = high;
        }
    }

    /// One stereo sample. With nothing down it is the input times `all`,
    /// to the bit.
    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let x = [0.5 * (l + r), 0.5 * (l - r)];
        let top = self.gain[self.edges.len()];
        let mut less = [(top[0] - self.all) * x[0], (top[1] - self.all) * x[1]];
        for (edge, part) in self.edges.iter_mut().zip(self.gain.windows(2)) {
            for c in 0..2 {
                let low = edge.low[c] + edge.k * (x[c] - edge.low[c]);
                // (one broken sample may not break the band for good)
                if low.is_finite() {
                    edge.low[c] = crate::smoothing::flush(low);
                }
                less[c] += (part[0][c] - part[1][c]) * edge.low[c];
            }
        }
        (l * self.all + less[0] + less[1], r * self.all + less[0] - less[1])
    }
}

/// One Schroeder all-pass section: flat magnitude, a phase that turns
/// fast across frequency.
#[derive(Clone)]
struct Allpass {
    buf: Vec<f32>,
    pos: usize,
    g: f32,
}

impl Allpass {
    fn new(len: usize, g: f32) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            pos: 0,
            g,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        // w[n] = x[n] + g w[n-D], y[n] = w[n-D] - g w[n]:
        // (z^-D - g) / (1 - g z^-D)
        let delayed = self.buf[self.pos];
        let w = x + self.g * delayed;
        self.buf[self.pos] = w;
        self.pos = (self.pos + 1) % self.buf.len();
        delayed - self.g * w
    }
}

/// The strip's stereo image (`stereo=`, 0..2). At 1 the track passes
/// untouched. Under 1 its side is scaled down (0 = mono). Over 1 it is
/// widened the way an imager's "stereoize" does, so a mono source widens
/// too: the side gains the track's own mid through a chain of all-passes
/// (flat in level, its phase turning quickly across the band), so the
/// two speakers part ways, uncorrelated at 2, while their sum, the mono
/// mix, stays exactly the mid it was. Widening adds up to 3 dB of power
/// across the two speakers and none to the mono sum.
///
/// `stereo_from=` (Hz, 0 = everything) keeps that to the top: what the width
/// changes of the side goes through a high-pass of 12 dB an octave, and under
/// it the image stays as it was. (Two octaves down 1/257 of the power is left.
/// Narrowed that way, the side comes up by at most 2 dB just under
/// the corner, where the two are out of phase.)
#[derive(Clone)]
pub struct Imager {
    target: f32,
    width: f32,
    from: GlidingHighPass,
    k: f32,
    chain: [Allpass; 4],
}

impl Imager {
    pub fn new(sample_rate: f32) -> Self {
        // section lengths 0.77, 1.85, 3.1 and 4.4 ms, mutually prime at
        // 48 kHz: the phase turns a full cycle every few hundred Hz, so
        // a clap's or a pad's band decorrelates while a transient smears
        // over a few milliseconds of the side only
        let scale = sample_rate / 48000.0;
        let len = |n: f32| (n * scale).round() as usize;
        Self {
            target: 1.0,
            width: 1.0,
            from: GlidingHighPass::new(sample_rate),
            k: crate::smoothing::approach(0.005, sample_rate),
            chain: [
                Allpass::new(len(37.0), 0.5),
                Allpass::new(len(89.0), 0.5),
                Allpass::new(len(149.0), 0.5),
                Allpass::new(len(211.0), 0.5),
            ],
        }
    }

    pub fn set_width(&mut self, width: f32) {
        self.target = width.clamp(0.0, 2.0);
    }

    /// Only above this, Hz (0 = everything): gliding there, or `at_once`
    /// (before the first note).
    pub fn set_from(&mut self, hz: f32, at_once: bool) {
        self.from.set(hz, at_once);
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.width += (self.target - self.width) * self.k;
        let mid = 0.5 * (l + r);
        let side = 0.5 * (l - r);
        // the chain always runs, so a widening move starts from a settled
        // decorrelator instead of an empty one
        let mut d = mid;
        for ap in self.chain.iter_mut() {
            d = ap.process(d);
        }
        if self.width == 1.0 && self.target == 1.0 {
            return (l, r);
        }
        let (less, more) = (self.width.min(1.0), (self.width - 1.0).max(0.0));
        let side = if self.from.is_active() {
            side + self.from.process((side * (less - 1.0) + d * more) as f64) as f32
        } else {
            side * less + d * more
        };
        (mid + side, mid - side)
    }
}

/// A high-pass of 12 dB an octave for one signal (Hz, 0 = out). Turned under
/// sound it makes no step: it fades in and out, and its corner glides.
#[derive(Clone)]
struct GlidingHighPass {
    /// Where it is set; at 0 it is out, or fading out.
    hz: f32,
    /// The corner, on its way there.
    corner: f32,
    /// How much of the signal goes through the filter, 0..1.
    mix: f32,
    filt: Biquad,
    /// Samples until the corner moves again.
    left: usize,
    fade: f32,
    glide: f32,
    sample_rate: f32,
}

impl GlidingHighPass {
    /// In and out, start to end.
    const FADE_S: f32 = 0.03;
    /// The corner moves every 8 samples.
    const EVERY: usize = 8;

    fn new(sample_rate: f32) -> Self {
        Self {
            hz: 0.0,
            corner: 0.0,
            mix: 0.0,
            filt: Biquad::identity(),
            left: 0,
            fade: 1.0 / (Self::FADE_S * sample_rate),
            glide: crate::smoothing::approach(
                crate::smoothing::KNOB_SMOOTH_S,
                sample_rate / Self::EVERY as f32,
            ),
            sample_rate,
        }
    }

    /// Turn it, gliding there, or `at_once` (before the first note).
    fn set(&mut self, hz: f32, at_once: bool) {
        if !hz.is_finite() {
            return;
        }
        self.hz = hz.clamp(0.0, 0.45 * self.sample_rate);
        let on = self.hz > 0.0;
        if on && (at_once || self.mix == 0.0) {
            // it was out: no old memory, and nothing to glide from
            self.corner = self.hz;
            self.filt = Biquad::butterworth(self.corner as f64, true, self.sample_rate);
        }
        if at_once {
            self.mix = if on { 1.0 } else { 0.0 };
        }
    }

    fn is_active(&self) -> bool {
        self.hz > 0.0 || self.mix > 0.0
    }

    #[inline]
    fn process(&mut self, dry: f64) -> f64 {
        if self.left == 0 {
            self.left = Self::EVERY;
            self.move_the_corner();
            self.filt.flush();
        }
        self.left -= 1;
        let out = self.filt.process(0, dry);
        let step = if self.hz > 0.0 { self.fade } else { -self.fade };
        self.mix = (self.mix + step).clamp(0.0, 1.0);
        if self.mix < 1.0 {
            return dry + self.mix as f64 * (out - dry);
        }
        out
    }

    fn move_the_corner(&mut self) {
        if self.hz == 0.0 || self.corner == self.hz {
            return;
        }
        self.corner += (self.hz - self.corner) * self.glide;
        if (self.corner - self.hz).abs() < 1e-3 * self.hz {
            self.corner = self.hz;
        }
        let z = self.filt.z;
        self.filt = Biquad { z, ..Biquad::butterworth(self.corner as f64, true, self.sample_rate) };
    }
}

/// Everything under a frequency in the middle (`mono_below=`, Hz, 0 = out):
/// the side, half of left minus right, goes through a high-pass of 12 dB an
/// octave, and the sum of the two stays exactly what it was. A wide bass
/// keeps its width where it has overtones, and its lowest octaves reach both
/// speakers alike.
#[derive(Clone)]
pub struct MonoBelow {
    side: GlidingHighPass,
}

impl MonoBelow {
    pub fn new(sample_rate: f32) -> Self {
        Self { side: GlidingHighPass::new(sample_rate) }
    }

    /// Turn it, gliding there, or `at_once` (before the first note).
    pub fn set(&mut self, hz: f32, at_once: bool) {
        self.side.set(hz, at_once);
    }

    pub fn is_active(&self) -> bool {
        self.side.is_active()
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mid = 0.5 * (l + r);
        let side = self.side.process(0.5 * (l as f64 - r as f64)) as f32;
        (mid + side, mid - side)
    }
}

/// A tempo-synced volume shaper (`shape=` on a track line).
#[derive(Clone, Debug, PartialEq)]
pub struct Shaper {
    pub curve: ShapeCurve,
    /// Beats per cycle.
    pub beats: f64,
}

/// A trance-gate step's default length: a sixteenth note.
pub const GATE_STEP_BEATS: f64 = 0.25;

impl Shaper {
    /// `pump`, `saw`, `ramp`, `sine`, `square`, `tri` (one beat per cycle
    /// unless `beats` says otherwise), or a step pattern: `x` open, `.`
    /// `-` or `_` shut, `0`..`9` a level in ninths (`9` = open), one
    /// sixteenth per step unless `beats` gives the whole pattern's length.
    pub fn parse(spec: &str, beats: Option<f64>) -> Result<Self, String> {
        let curve = match spec {
            "pump" => ShapeCurve::Pump,
            "saw" => ShapeCurve::Saw,
            "ramp" => ShapeCurve::Ramp,
            "sine" => ShapeCurve::Sine,
            "square" => ShapeCurve::Square,
            "tri" => ShapeCurve::Tri,
            _ => {
                let steps = spec
                    .chars()
                    .map(|c| match c {
                        'x' | 'X' => Ok(1.0),
                        '.' | '-' | '_' => Ok(0.0),
                        '0'..='9' => Ok(c.to_digit(10).unwrap() as f32 / 9.0),
                        _ => Err(format!(
                            "shape '{}': a curve (pump saw ramp sine square tri) or a step \
                             pattern of x . and 0-9, got '{}'",
                            spec, c
                        )),
                    })
                    .collect::<Result<Vec<f32>, String>>()?;
                if steps.is_empty() {
                    return Err("shape= needs a curve or a step pattern".into());
                }
                ShapeCurve::Steps(steps)
            }
        };
        let beats = match beats {
            Some(b) => b,
            None => match &curve {
                ShapeCurve::Steps(s) => s.len() as f64 * GATE_STEP_BEATS,
                _ => 1.0,
            },
        };
        if !(beats.is_finite() && beats > 0.0) {
            return Err("shape_beats must be positive".into());
        }
        Ok(Shaper { curve, beats })
    }

    /// The curve's level at a song beat, 0..1.
    pub fn level(&self, beat: f64) -> f32 {
        let phase = (beat / self.beats).rem_euclid(1.0);
        let p = phase as f32;
        match &self.curve {
            ShapeCurve::Pump => {
                let t = (p / 0.75).min(1.0);
                (t * std::f32::consts::FRAC_PI_2).sin()
            }
            ShapeCurve::Saw => p,
            ShapeCurve::Ramp => 1.0 - p,
            ShapeCurve::Sine => 0.5 - 0.5 * (std::f32::consts::TAU * p).cos(),
            ShapeCurve::Square => {
                if p < 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            ShapeCurve::Tri => 1.0 - (2.0 * p - 1.0).abs(),
            ShapeCurve::Steps(s) => {
                let i = ((phase * s.len() as f64) as usize).min(s.len() - 1);
                s[i]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `stereo=`: 1 passes the track untouched, 0 folds it to mono, and 2
    /// turns a mono source into two uncorrelated speakers of the same
    /// level while the mono sum stays exactly what it was.
    #[test]
    fn the_imager_widens_a_mono_source_and_keeps_its_mono_sum() {
        let sr = 48000.0;
        let mut rng = 0x1234_5678u32;
        let mut noise = move || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let input: Vec<(f32, f32)> = (0..96000)
            .map(|_| {
                let (a, b) = (noise(), noise());
                (0.5 * a + 0.1 * b, 0.5 * a - 0.1 * b)
            })
            .collect();
        let run = |w: f32| -> Vec<(f32, f32)> {
            let mut im = Imager::new(sr);
            im.set_width(w);
            im.width = w;
            input.iter().map(|&(l, r)| im.process(l, r)).collect()
        };
        assert_eq!(run(1.0), input, "1 must pass the track bit for bit");
        for (&(l, r), &(a, b)) in run(0.0).iter().zip(&input) {
            assert_eq!(l, r, "0 must be mono");
            assert!((l - 0.5 * (a + b)).abs() < 1e-6);
        }
        // a mono source at 2
        let mono: Vec<f32> = (0..96000).map(|_| noise()).collect();
        let mut im = Imager::new(sr);
        im.set_width(2.0);
        im.width = 2.0;
        let out: Vec<(f32, f32)> = mono.iter().map(|&x| im.process(x, x)).collect();
        let (mut ll, mut rr, mut lr) = (0.0f64, 0.0f64, 0.0f64);
        for (&(l, r), &x) in out.iter().zip(&mono).skip(4800) {
            assert!((l + r - 2.0 * x).abs() < 1e-5, "the mono sum moved");
            ll += (l * l) as f64;
            rr += (r * r) as f64;
            lr += (l * r) as f64;
        }
        let rho = lr / (ll * rr).sqrt();
        assert!(rho.abs() < 0.1, "the speakers still correlate at {rho:.3}");
        let tilt = 10.0 * (ll / rr).log10();
        assert!(tilt.abs() < 0.5, "one speaker {tilt:.2} dB over the other");
    }

    /// `stereo=1.3 stereo_from=9000` on a source in the middle: at 12.5 kHz
    /// the side is 11.1 dB under the middle (0.3 is -10.5, and the high-pass
    /// takes 0.6), at 1 kHz it is as good as not there, and the mono sum
    /// stays. Narrowed from 5 kHz up, a side of 200 Hz stays whole.
    #[test]
    fn the_imager_leaves_what_is_under_its_corner() {
        let through = |hz: f32, wide: f32, from: f32, apart: f32| -> (f32, f32) {
            let mut im = Imager::new(SR);
            im.set_from(from, true);
            im.set_width(wide);
            im.width = wide;
            let x = sine(hz, 0.5, 48000);
            let y: Vec<(f32, f32)> = x.iter().map(|&v| im.process(v, apart * v)).collect();
            let sum = |v: f32| v + apart * v;
            assert!(x.iter().zip(&y).all(|(&x, y)| (y.0 + y.1 - sum(x)).abs() < 1e-6));
            let of = |part: fn(&(f32, f32)) -> f32| rms(&y[24000..].iter().map(part).collect::<Vec<_>>());
            (of(|y| 0.5 * (y.0 + y.1)), of(|y| 0.5 * (y.0 - y.1)))
        };
        let under = |hz: f32| {
            let (mid, side) = through(hz, 1.3, 9000.0, 1.0);
            20.0 * (side / mid).log10()
        };
        assert!((under(12_500.0) + 11.07).abs() < 0.1, "{:.2} dB", under(12_500.0));
        assert!(under(1000.0) < -48.0, "{:.2} dB", under(1000.0));
        let own = rms(&sine(200.0, 0.5, 48000)[24000..]);
        let (_, side) = through(200.0, 0.0, 5000.0, -1.0);
        assert!((side / own - 1.0).abs() < 0.005, "{}", side / own);
        let (_, side) = through(200.0, 0.0, 0.0, -1.0);
        assert_eq!(side, 0.0);
    }

    /// The corner turned in, across its range and out again under a wide
    /// tone: what it changes comes and goes without a step.
    #[test]
    fn stereo_from_moves_without_a_click() {
        let x = sine(40.0, 0.5, 72000);
        let own = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let mut im = Imager::new(SR);
        im.set_width(2.0);
        im.width = 2.0;
        let (mut last, mut most) = (0.0, 0.0f32);
        for (i, &v) in x.iter().enumerate() {
            match i {
                12300 => im.set_from(9000.0, false),
                24500 => im.set_from(100.0, false),
                36700 => im.set_from(9000.0, false),
                48100 => im.set_from(0.0, false),
                _ => {}
            }
            let y = im.process(v, v);
            let side = 0.5 * (y.0 - y.1);
            // (the all-passes fill first)
            if i > 4800 {
                most = most.max((side - last).abs());
            }
            last = side;
        }
        assert!(most < 1.5 * own, "a step of {most}, the tone's own is {own}");
        assert!(!im.from.is_active(), "at 0 it leaves the path");
    }

    const SR: f32 = 48000.0;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn antiderivatives_match_their_shapers() {
        for (f, big_f) in [
            (tanh_f as fn(f64) -> f64, ln_cosh as fn(f64) -> f64),
            (clip_f, clip_big_f),
            (fold_f, fold_big_f),
        ] {
            for i in -800..800 {
                let x = i as f64 * 0.01 + 0.003;
                let h = 1e-5;
                let d = (big_f(x + h) - big_f(x - h)) / (2.0 * h);
                assert!((d - f(x)).abs() < 1e-4, "F' != f at {x}: {d} vs {}", f(x));
            }
        }
        // foldback reflects off the rails
        assert!((fold_f(0.5) - 0.5).abs() < 1e-12);
        assert!((fold_f(1.5) - 0.5).abs() < 1e-12);
        assert!((fold_f(-1.5) + 0.5).abs() < 1e-12);
    }

    #[test]
    fn out_is_untouched_and_each_mode_does_its_job() {
        let x = sine(220.0, 0.5, 9600);
        // out: exactly the input
        let mut d = Dist::new(SR);
        for &v in &x {
            assert_eq!(d.process(v, -v), (v, -v));
        }
        let run = |mode: f32, amount: f32| -> Vec<f32> {
            let mut d = Dist::new(SR);
            d.set_mode(mode);
            d.set_amount(amount);
            // let the drive knob settle
            for _ in 0..4800 {
                d.process(0.0, 0.0);
            }
            x.iter().map(|&v| d.process(v, v).0).collect()
        };
        let peak = |y: &[f32]| y.iter().fold(0f32, |m, v| m.max(v.abs()));
        // tanh and clip squash the crest of a sine toward a square's
        for mode in [0.0, 1.0] {
            let y = run(mode, 1.0);
            let crest = 20.0 * (peak(&y[4800..]) / rms(&y[4800..])).log10();
            assert!(crest < 1.5, "mode {mode}: crest {crest:.2} dB");
        }
        // foldback never leaves the rails, at any drive
        let y = run(2.0, 1.0);
        assert!(peak(&y) <= 1.0 / (DIST_MAX_DRIVE_DB as f32 / 40.0 * 10f32.ln()).exp() + 1e-3);
        // bitcrush at full is two bits: a handful of levels
        let y = run(3.0, 1.0);
        let mut levels: Vec<i32> = y[4800..].iter().map(|v| (v * 1000.0).round() as i32).collect();
        levels.sort();
        levels.dedup();
        assert!(levels.len() <= 5, "bitcrush levels {levels:?}");
        // rate reduction holds each value for many samples
        let y = run(4.0, 1.0);
        let changes = y[4800..].windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes < 4800 / 100, "held {changes} changes");
    }

    /// 196 and 330 Hz, both at -12 dBFS. Centred on zero, the shaper makes
    /// nothing at their difference, 134 Hz; one-sided at `dist` 0.5 it lies
    /// 10.4 dB under the lower note (worked out from the curve beforehand),
    /// nothing is left at 0 Hz, and a touch of drive is hardly a change.
    #[test]
    fn one_sided_drive_plays_the_bass_between_two_notes() {
        let n = SR as usize;
        let x: Vec<f32> = sine(196.0, 0.25, 2 * n).iter().zip(sine(330.0, 0.25, 2 * n)).map(|(a, b)| a + b).collect();
        let run = |mode: f32, amount: f32| -> Vec<f32> {
            let mut d = Dist::new(SR);
            d.set_mode(mode);
            d.set_amount(amount);
            x.iter().map(|&v| d.process(v, v).0).skip(n).collect()
        };
        let level = |y: &[f32], hz: f64| -> f64 {
            let (mut re, mut im) = (0f64, 0f64);
            for (i, &v) in y.iter().enumerate() {
                let p = 2.0 * PI * hz * i as f64 / SR as f64;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            20.0 * (2.0 * re.hypot(im) / y.len() as f64 + 1e-12).log10()
        };
        let centred = run(0.0, 0.5);
        assert!(level(&centred, 134.0) - level(&centred, 196.0) < -80.0);
        let y = run(5.0, 0.5);
        let bass = level(&y, 134.0) - level(&y, 196.0);
        assert!((bass + 10.4).abs() < 0.5, "the bass lies at {bass:.2} dB");
        let rest = y.iter().sum::<f32>() / y.len() as f32;
        assert!(rest.abs() < 1e-3, "{rest} left at 0 Hz");
        let touch = 20.0 * (rms(&run(5.0, 0.01)) / rms(&x)).log10();
        assert!(touch.abs() < 0.5, "a touch of drive moved the level {touch:+.2} dB");
    }

    /// A tone on the left only: 60 Hz under a corner of 200 loses its side
    /// (0.0896 of it is left, as a second-order Butterworth says), 2 kHz
    /// keeps it, and the sum of left and right never changes.
    #[test]
    fn mono_below_takes_the_side_and_leaves_the_sum() {
        for (hz, left) in [(60.0, 0.0896), (2000.0, 1.0)] {
            let mut m = MonoBelow::new(SR);
            assert!(!m.is_active());
            m.set(200.0, true);
            let x = sine(hz, 0.5, 48000);
            let y: Vec<(f32, f32)> = x.iter().map(|&v| m.process(v, 0.0)).collect();
            assert!(x.iter().zip(&y).all(|(x, y)| (y.0 + y.1 - x).abs() < 1e-6));
            let side: Vec<f32> = y[24000..].iter().map(|y| y.0 - y.1).collect();
            let got = rms(&side) / rms(&x[24000..]);
            assert!((got - left).abs() < 0.003, "{hz} Hz keeps {got} of its side");
            let last = (0..96000).map(|_| m.process(0.0, 0.0)).last();
            assert_eq!(last, Some((0.0, 0.0)));
        }
    }

    /// Turned in, out, in again and across its range under a wide 40 Hz tone,
    /// it never makes a step larger than the tone's own.
    #[test]
    fn mono_below_moves_without_a_click() {
        let x: Vec<f32> = sine(40.0, 0.5, 84000);
        let own = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let mut m = MonoBelow::new(SR);
        m.set(100.0, true);
        let mut last = 0.0;
        for (i, &v) in x.iter().enumerate() {
            match i {
                12300 | 60300 => m.set(0.0, false),
                24500 | 48100 => m.set(100.0, false),
                36700 => m.set(2000.0, false),
                _ => {}
            }
            let y = if m.is_active() { m.process(v, -v).0 } else { v };
            assert!((y - last).abs() < 1.05 * own, "a step of {} at sample {i}", y - last);
            last = y;
            assert!(i != 24000 || (!m.is_active() && y == v), "at 0 it leaves the path");
        }
        assert!(!m.is_active());
    }

    /// Turned to 0 while a bass sounds and in again later, it remembers
    /// nothing of it: silence in, silence out.
    #[test]
    fn mono_below_comes_back_empty() {
        let mut m = MonoBelow::new(SR);
        m.set(200.0, true);
        for v in sine(60.0, 0.5, 12300) {
            m.process(v, -v);
        }
        m.set(0.0, false);
        for v in sine(60.0, 0.5, 2000) {
            m.process(v, -v);
        }
        assert!(!m.is_active());
        m.set(200.0, false);
        assert!((0..4800).all(|_| m.process(0.0, 0.0) == (0.0, 0.0)));
    }

    fn through_ott(amount: f32, hz: f32, dbfs: f32) -> f32 {
        let mut o = Ott::new(SR);
        o.set_amount(amount, true);
        let level = 10f32.powf(dbfs / 20.0) * 2f32.sqrt();
        let y: Vec<f32> = sine(hz, level, 48000).iter().map(|&v| o.process(v, v).0).collect();
        20.0 * rms(&y[24000..]).log10()
    }

    /// Half of the way at 0.5: 20 dB apart in, 10 dB apart out.
    #[test]
    fn ott_pulls_loud_and_soft_together() {
        for (hz, want) in [(80.0, [-25.4, -20.2, -15.1]), (9000.0, [-24.4, -19.0, -13.8])] {
            for (dbfs, want) in [-30.0, -20.0, -10.0].into_iter().zip(want) {
                let got = through_ott(0.5, hz, dbfs);
                assert!((got - want).abs() < 0.3, "{hz} Hz at {dbfs}: {got:.2}, not {want}");
            }
        }
    }

    /// The bands never cancel: a lone tone comes out about as loud wherever
    /// it lies, between two bands too.
    #[test]
    fn ott_has_no_hole_between_its_bands() {
        for amount in [0.5, 0.8, 1.0] {
            for hz in [60.0, 120.0, 240.0, 480.0, 680.0, 960.0, 1920.0, 3840.0, 7680.0] {
                let off = through_ott(amount, hz, -20.0) + 20.0;
                assert!((-1.5..3.5).contains(&off), "{hz} Hz at {amount}: {off:+.1} dB");
            }
        }
    }

    /// Turned to 0 under a tone it leaves the path, and comes back into it,
    /// without a step. At 192 kHz too, where every step of a gain is a quarter
    /// as large.
    #[test]
    fn ott_leaves_the_path_at_0() {
        for sr in [SR, 192_000.0] {
            let at = |seconds: f32| (seconds * sr) as usize;
            let (out, back) = (at(0.502), at(1.502));
            let w = std::f64::consts::TAU * 80.0 / sr as f64;
            let x: Vec<f32> = (0..at(2.0)).map(|i| 0.5 * (w * i as f64).sin() as f32).collect();
            let own = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            let mut o = Ott::new(sr);
            o.set_amount(0.5, true);
            let mut last = 0.0;
            for (i, &v) in x.iter().enumerate() {
                if i == out {
                    o.set_amount(0.0, false);
                }
                if i == back {
                    assert!(!o.is_active() && last == x[i - 1], "still in the path at {sr} Hz");
                    o.set_amount(0.5, false);
                }
                let y = if o.is_active() { o.process(v, v).0 } else { v };
                assert!((y - last).abs() < 1.1 * own, "a step of {} at sample {i}, {sr} Hz", y - last);
                last = y;
            }
            assert!(o.is_active());
        }
    }

    /// A low tone stays clean, at any sample rate: a gain that goes up slowly
    /// doesn't follow its swings. (As fast up as down, it gets 2.3 % of
    /// harmonics.)
    #[test]
    fn ott_leaves_a_low_tone_clean() {
        for sr in [SR, 192_000.0] {
            let w = std::f64::consts::TAU * 41.0 / sr as f64;
            let mut o = Ott::new(sr);
            o.set_amount(0.5, true);
            // a second to settle, and one to measure: 41 whole swings
            let n = sr as usize;
            let (mut sines, mut cosines, mut all) = (0.0, 0.0, 0.0);
            for i in 0..2 * n {
                let (sin, cos) = (w * i as f64).sin_cos();
                let v = 0.355 * sin as f32; // -12 dBFS
                let y = o.process(v, v).0 as f64;
                if i >= n {
                    sines += y * sin;
                    cosines += y * cos;
                    all += y * y;
                }
            }
            let tone = 2.0 * (sines * sines + cosines * cosines) / n as f64;
            let harmonics = 100.0 * ((all - tone).max(0.0) / tone).sqrt();
            assert!(harmonics < 0.5, "{harmonics:.2} % at {sr} Hz");
        }
    }

    /// Hits every half second, a thump and a click: the most the peak of one
    /// comes up, dB. After silence it comes in at about its own level. Over a
    /// tail at -40 dBFS the gains are up when it comes, and its start is
    /// louder.
    #[test]
    fn ott_lets_a_hit_in_at_its_level() {
        let every = SR as usize / 2;
        let tone = |hz: f32, t: f32| (std::f32::consts::TAU * hz * t).sin();
        for (tail, amount, most) in [(0.0, 0.5, 0.3), (0.0, 1.0, 0.6), (0.01, 0.5, 3.0), (0.01, 1.0, 7.7)] {
            let x: Vec<f32> = (0..6 * every)
                .map(|i| {
                    let (t, all) = ((i % every) as f32 / SR, i as f32 / SR);
                    let hit = 0.35 * tone(60.0, t) * (-t / 0.05).exp() + 0.15 * tone(3000.0, t) * (-t / 0.02).exp();
                    hit + tail * (tone(220.0, all) + tone(3000.0, all))
                })
                .collect();
            let mut o = Ott::new(SR);
            o.set_amount(amount, true);
            let y: Vec<f32> = x.iter().map(|&v| o.process(v, v).0).collect();
            let peak = |v: &[f32]| v[..960].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            for (n, (x, y)) in x.chunks(every).zip(y.chunks(every)).enumerate().skip(1) {
                let up = 20.0 * (peak(y) / peak(x)).log10();
                assert!(up < most, "hit {n} over a tail of {tail}, ott={amount}: {up:+.2} dB");
            }
        }
    }

    /// Hiss in a pause stays where it is, and silence becomes silence.
    #[test]
    fn ott_leaves_pauses_alone() {
        let mut o = Ott::new(SR);
        o.set_amount(1.0, true);
        let mut seed = 1u32;
        let hiss: Vec<f32> = (0..48000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed as f32 / u32::MAX as f32 - 0.5) * 3.46e-4 // -80 dBFS
            })
            .collect();
        let y: Vec<f32> = hiss.iter().map(|&v| o.process(v, v).0).collect();
        let up = 20.0 * (rms(&y) / rms(&hiss)).log10();
        assert!((-0.1..0.5).contains(&up), "hiss moved by {up:.2} dB");
        for v in sine(220.0, 0.5, 24000) {
            o.process(v, v);
        }
        let last = (0..48000).map(|_| o.process(0.0, 0.0)).last();
        assert_eq!(last, Some((0.0, 0.0)));
        assert!(o.power == [0.0; 3] && o.under == [[0.0; 2]; 2]);
    }

    /// The lo-fi converters change the grain, not the level: rate
    /// reduction holds samples of the signal and bitcrush rounds them, so
    /// a pad-like signal (detuned saws) keeps its RMS.
    #[test]
    fn the_lofi_modes_keep_the_level() {
        let n = 48000;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                [174.6f32, 176.1, 207.7, 261.6, 349.2]
                    .iter()
                    .map(|f| 0.03 * (2.0 * (t * f).fract() - 1.0))
                    .sum::<f32>()
            })
            .collect();
        for (mode, amount) in [(4.0, 0.1), (4.0, 0.5), (4.0, 0.8), (3.0, 0.5)] {
            let mut d = Dist::new(SR);
            d.set_mode(mode);
            d.set_amount(amount);
            for _ in 0..4800 {
                d.process(0.0, 0.0);
            }
            let y: Vec<f32> = x.iter().map(|&v| d.process(v, v).0).collect();
            let db = 20.0 * (rms(&y[4800..]) / rms(&x[4800..])).log10();
            assert!(db.abs() < 0.3, "mode {mode} at {amount}: {db:+.2} dB");
        }
    }

    #[test]
    fn eq_bands_cut_and_boost_where_they_sit() {
        let gain_at = |knob: EqKnob, db: f32, freq: f32| {
            let mut eq = Eq3::new(SR);
            eq.set(knob, db);
            let x = sine(freq, 0.1, 48000);
            let y: Vec<f32> = x.iter().map(|&v| eq.process(v, v).0).collect();
            20.0 * (rms(&y[24000..]) / rms(&x[24000..])).log10()
        };
        assert!((gain_at(EqKnob::LowGain, 6.0, 30.0) - 6.0).abs() < 0.5);
        assert!(gain_at(EqKnob::LowGain, 6.0, 5000.0).abs() < 0.2);
        assert!((gain_at(EqKnob::MidGain, -9.0, 1000.0) + 9.0).abs() < 0.3);
        assert!(gain_at(EqKnob::MidGain, -9.0, 60.0).abs() < 0.5);
        assert!((gain_at(EqKnob::HighGain, 6.0, 16000.0) - 6.0).abs() < 0.5);
        assert!(gain_at(EqKnob::HighGain, 6.0, 200.0).abs() < 0.2);
        // never touched: out, bit for bit
        let mut eq = Eq3::new(SR);
        eq.set(EqKnob::MidFreq, 400.0);
        assert!(!eq.is_active());
    }

    /// Automation re-asserts every value every block (design.md): the
    /// EQ must not redesign, and the drive switch must not reseed, when
    /// the setting has not changed.
    #[test]
    fn reasserting_a_setting_is_a_no_op() {
        let mut eq = Eq3::new(SR);
        eq.set(EqKnob::LowGain, 6.0);
        for v in sine(50.0, 0.3, 2000) {
            eq.process(v, v);
        }
        let z = eq.bands[0].filt.z;
        eq.set(EqKnob::LowGain, 6.0);
        eq.set(EqKnob::LowFreq, 100.0);
        assert_eq!(eq.bands[0].filt.z, z);
        let mut d = Dist::new(SR);
        d.set_mode(2.0);
        d.set_amount(0.5);
        for v in sine(50.0, 0.3, 2000) {
            d.process(v, v);
        }
        d.set_mode(2.0);
        assert!(d.running, "re-asserting the mode reseeded the shaper");
        d.set_mode(1.0);
        assert!(!d.running);
    }

    #[test]
    fn shapes_and_patterns() {
        let s = Shaper::parse("x..x", None).unwrap();
        assert_eq!(s.beats, 1.0);
        assert_eq!(s.level(0.0), 1.0);
        assert_eq!(s.level(0.3), 0.0);
        assert_eq!(s.level(0.8), 1.0);
        assert_eq!(s.level(1.3), 0.0, "cycles repeat");
        let p = Shaper::parse("pump", Some(2.0)).unwrap();
        assert!(p.level(0.0) < 1e-6 && (p.level(1.6) - 1.0).abs() < 1e-6);
        assert!(Shaper::parse("x?x", None).is_err());
        assert!(Shaper::parse("saw", Some(0.0)).is_err());
        let d = Shaper::parse("9.4", None).unwrap();
        assert_eq!(d.beats, 0.75);
        assert_eq!(d.level(0.1), 1.0);
        assert!((d.level(0.6) - 4.0 / 9.0).abs() < 1e-6);
    }

    #[test]
    fn strip_filter_slopes_modes_and_resonance() {
        let gain_db = |mode: f32, fc: f32, q: f32, test_hz: f32| -> f32 {
            let mut f = StripFilter::new(SR);
            f.set_mode(mode);
            f.set_cutoff(fc);
            f.set_q(q);
            let x = sine(test_hz, 0.1, 48000);
            let y: Vec<f32> = x.iter().map(|&v| f.process(v, v).0).collect();
            20.0 * (rms(&y[24000..]) / rms(&x[24000..])).log10()
        };
        assert!(gain_db(0.0, 2000.0, 0.7071, 200.0).abs() < 0.15);
        assert!((gain_db(0.0, 2000.0, 0.7071, 2000.0) + 3.01).abs() < 0.3);
        let lp24_oct = gain_db(0.0, 2000.0, 0.7071, 4000.0);
        assert!((lp24_oct + 24.5).abs() < 1.5, "LP24 +1 oct = {lp24_oct:.2} dB");
        let lp24_2oct = gain_db(0.0, 2000.0, 0.7071, 8000.0);
        assert!(lp24_2oct < -45.0, "LP24 +2 oct = {lp24_2oct:.2} dB");
        let lp12_oct = gain_db(3.0, 2000.0, 0.7071, 4000.0);
        assert!((lp12_oct + 12.4).abs() < 1.0, "LP12 +1 oct = {lp12_oct:.2} dB");
        assert!(gain_db(2.0, 2000.0, 0.7071, 10000.0).abs() < 0.2);
        let hp24_oct = gain_db(2.0, 2000.0, 0.7071, 1000.0);
        assert!((hp24_oct + 24.0).abs() < 1.2, "HP24 -1 oct = {hp24_oct:.2} dB");
        assert!(gain_db(1.0, 2000.0, 2.0, 2000.0).abs() < 0.3);
        assert!(gain_db(1.0, 2000.0, 2.0, 500.0) < -20.0);
        assert!(gain_db(1.0, 2000.0, 2.0, 8000.0) < -20.0);
        assert!(gain_db(4.0, 2000.0, 2.0, 2000.0).abs() < 0.3);
        let res_pk = gain_db(0.0, 2000.0, 4.0, 2000.0);
        assert!((res_pk - 12.0).abs() < 0.8, "LP24 Q=4 peak = {res_pk:.2} dB");
    }

    #[test]
    fn strip_filter_drive_saturates_and_sweeps_smoothly() {
        let run_peak = |drive: f32| -> f32 {
            let mut f = StripFilter::new(SR);
            f.set_mode(0.0);
            f.set_cutoff(1500.0);
            f.set_q(8.0);
            f.set_drive(drive);
            let x = sine(1500.0, 0.4, 24000);
            let y: Vec<f32> = x.iter().map(|&v| f.process(v, v).0).collect();
            y[12000..].iter().map(|v| v.abs()).fold(0.0f32, f32::max)
        };
        let clean_pk = run_peak(0.0);
        let sat_pk = run_peak(0.8);
        assert!(clean_pk > 2.5, "clean Q=8 peak should be hot: {clean_pk}");
        assert!(sat_pk < clean_pk * 0.5 && sat_pk > 0.1, "drive should compress peak: clean={clean_pk} sat={sat_pk}");

        let mut f = StripFilter::new(SR);
        f.set_mode(0.0);
        f.set_cutoff(250.0);
        f.set_q(6.0);
        let x = sine(800.0, 0.3, 4000);
        let mut prev = 0.0f32;
        let mut max_step = 0.0f32;
        for (i, &v) in x.iter().enumerate() {
            if i == 2000 {
                f.set_cutoff(16000.0);
            }
            let y = f.process(v, v).0;
            assert!(y.is_finite());
            if i >= 2000 {
                max_step = max_step.max((y - prev).abs());
            }
            prev = y;
        }
        assert!(max_step < 0.25, "hard cutoff step clicked: max_step={max_step}");

        let mut dry_f = StripFilter::new(SR);
        dry_f.set_cutoff(300.0);
        dry_f.set_mix(0.0);
        assert!(!dry_f.is_active());
        assert_eq!(dry_f.process(0.25, -0.5), (0.25, -0.5));
        let mut idemp = StripFilter::new(SR);
        idemp.set_mode(0.0);
        idemp.set_cutoff(1200.0);
        for &v in &x[..1000] {
            idemp.process(v, v);
        }
        let state = idemp.s1_ic1;
        idemp.set_mode(0.0);
        assert_eq!(idemp.s1_ic1, state);
    }
}
