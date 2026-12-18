// src/piano/board.rs
//
// The soundboard, the air round it and the two microphones.
//
// One set of modes does two jobs, which is what makes the instrument hang
// together:
//   - seen from the bridge it is the admittance Y(w): how much the bridge
//     gives under a string's force. That sets how fast each partial of each
//     note drains into the board, and couples the strings of a unison
//     (string.rs), so a partial that lands on a board mode is loud and
//     short and its neighbour between two modes is soft and long.
//   - seen from the microphones it is the impulse response from a force on
//     the bridge to the pressure at each side.
//
// The statistics are from Ege, Boutillon and Rebillat (2013), measured on an
// upright's board: modes about 22 Hz apart at the bottom, 0.05-0.06 per Hz
// up to 1.1 kHz, loss factors of 1-3 %. The mean admittance (about 1e-3 s/kg
// falling above 1 kHz) is from general knowledge of measured bridges,
// checked against the prompt decay it gives. The overall shape of the
// radiated sound (`tilt_db`) was fitted by octaves to the Iowa recordings
// named in scale.rs. The mode shapes themselves are drawn at random, once,
// from a fixed seed: no drawing of a real board stands behind them.

use super::scale::Preset;
use crate::rng::{self, Rng};
use crate::spectral::fft;
use std::f64::consts::PI;

/// Driving points along the bridge.
pub const ZONES: usize = 6;
/// Samples the instrument renders at a time.
pub const BLOCK: usize = 64;

/// How a piano's board was built and set up: everything the instruments
/// differ in here but their tone (`tilt_db`).
struct Make {
    /// what its modes, and their patterns at the microphones, are drawn from
    seed: u32,
    air_seed: u32,
    /// mean mobility of the long bridge at the bottom, s/kg
    give: f64,
    /// its share of that at the bass bridge, and what it gains or loses on
    /// the way to the long bridge and to the treble: how much, over what part
    /// of the length
    foot: (f64, (f64, f64), (f64, f64)),
    /// how far Re Y may stray from its mean, as factors
    hold: (f64, f64),
    /// whether the rim soaks up the lowest modes
    rim: bool,
    /// how far a mode may lean to one microphone
    lean: f64,
    /// the bass bridge's presence: dB, Hz, width in e-folds
    low: (f64, f64, f64),
    /// whether its keys were evened out one by one (`voicing`)
    voiced: bool,
}

/// The grand.
const GRAND: Make = Make {
    seed: 8801,
    air_seed: 7701,
    give: 1.05e-3,
    // fitted to how fast 17 keys of the Iowa grand fall in their first
    // second (docs/piano-model.md)
    foot: (0.77, (0.37, 0.22), (0.46, 0.26)),
    hold: (0.4, 1.8),
    rim: false,
    lean: 0.35,
    low: (6.0, 1150.0, 0.9),
    voiced: false,
};
/// The brief grand: the same board on a bridge set up by ear, before the decay
/// was measured. films/water is mixed on it: change a number here and that
/// film's piano changes under its EQ.
const BRIEF: Make = Make { foot: (0.5, (0.5, 0.2), (-0.45, 0.25)), hold: (0.25, 2.2), ..GRAND };
/// The felt piano. Like a maker tapping planks, its seed was picked from
/// forty for having no dead or booming note in the middle octaves.
const FELT: Make = Make {
    seed: 9902,
    air_seed: 9902 ^ 0x5a5a,
    give: 0.88e-3,
    foot: (0.5, (0.5, 0.2), (-0.45, 0.25)),
    hold: (0.35, 1.6),
    rim: true,
    lean: 0.22,
    low: (8.5, 950.0, 0.85),
    voiced: true,
};

fn make(preset: Preset) -> &'static Make {
    match preset {
        Preset::Grand => &GRAND,
        Preset::Brief => &BRIEF,
        Preset::Felt => &FELT,
    }
}

struct Mode {
    f: f64,
    /// amplitude decay, 1/s
    sig: f64,
    /// deflection at each driving point
    phi: [f64; ZONES],
}

pub struct Board {
    modes: Vec<Mode>,
    /// mobility scale: Re Y averages `mean_y` at each mode
    ymodal: Vec<f64>,
    make: &'static Make,
}

/// Mean driving-point mobility of the long bridge, s/kg, `give` at the bottom.
fn mean_y(f: f64, give: f64) -> f64 {
    give / (1.0 + (f / 700.0).powi(2)).powf(0.42)
}

/// The radiated level against frequency, dB: `(Hz, dB)` anchors.
const TILT_GRAND: &[(f64, f64)] = &[
    (20.0, -20.0), (40.0, -14.0), (65.0, -9.0), (85.0, -5.0), (120.0, -2.0), (180.0, 0.0), (400.0, 1.0),
    (1000.0, 1.0), (2000.0, -1.0), (4000.0, -8.0), (6000.0, -14.0), (8000.0, -20.0), (16000.0, -34.0),
];
const TILT_FELT: &[(f64, f64)] = &[
    (20.0, -24.0), (40.0, -18.0), (65.0, -12.0), (85.0, -6.0), (120.0, -1.0), (180.0, 1.5), (400.0, 1.0),
    (1000.0, -4.0), (2000.0, -11.0), (4000.0, -21.0), (8000.0, -34.0), (16000.0, -50.0),
];

pub fn tilt_db(f: f64, preset: Preset) -> f64 {
    let t = if preset == Preset::Felt { TILT_FELT } else { TILT_GRAND };
    let x = f.clamp(t[0].0, t[t.len() - 1].0).ln();
    let mut i = 0;
    while i + 2 < t.len() && x > t[i + 1].0.ln() {
        i += 1;
    }
    let (a, b) = (t[i], t[i + 1]);
    a.1 + (b.1 - a.1) * (x - a.0.ln()) / (b.0.ln() - a.0.ln())
}

fn density(f: f64) -> f64 {
    // modes per Hz; above the audible-by-ear region it is packed denser so
    // the top is a wash and not a row of whistles
    if f < 1100.0 {
        0.045 + 0.012 * f / 1100.0
    } else {
        0.057 + 0.05 * ((f - 1100.0) / 6000.0).min(1.5)
    }
}

impl Board {
    pub fn new(preset: Preset, top: f64) -> Self {
        let make = make(preset);
        let mut r = Rng::new(rng::seed(make.seed));
        let first = if preset == Preset::Felt { 74.0 } else { 52.0 };
        let mut modes = Vec::new();
        let mut ymodal = Vec::new();
        let mut f = first;
        while f < top {
            let eta = 0.021 * (1.0 + 0.35 * r.bipolar() as f64) * if make.rim {
                1.0 + 1.6 / (1.0 + (f / 150.0).powi(4))
            } else if f < 140.0 {
                1.35
            } else {
                1.0
            };
            // a standing wave along the bridge: few half-waves for the low
            // modes, many for the high ones, crossed at a random angle
            let halves = 0.6 + (f / 110.0).sqrt() * 1.3 * r.unipolar() as f64;
            let ph = r.unipolar() as f64 * PI;
            let mut phi = [0.0; ZONES];
            for (z, p) in phi.iter_mut().enumerate() {
                let x = z as f64 / (ZONES - 1) as f64;
                *p = std::f64::consts::SQRT_2 * (PI * halves * x + ph).sin();
            }
            // mean Re Y of a row of modes with squared deflection 1 on
            // average is density / (4 M): solve the modal mass for the target
            ymodal.push(4.0 * mean_y(f, make.give) / density(f));
            modes.push(Mode { f, sig: PI * eta * f, phi });
            // modes repel: the spacing scatters by a third, not like dice
            f += (1.0 + 0.45 * r.bipolar() as f64) / density(f);
        }
        Board { modes, ymodal, make }
    }

    /// What the bridge gives on average at `x` (0..1) and `f`, s/kg.
    pub fn mean(&self, x: f64, f: f64) -> f64 {
        mean_y(f, self.make.give) * self.footing(x)
    }

    /// How the bridge gives at `x`, as a share of the long bridge's mean.
    fn footing(&self, x: f64) -> f64 {
        let (bass, (mid, over), (top, wide)) = self.make.foot;
        bass + mid * ((x - 0.2) / over).clamp(0.0, 1.0) + top * ((x - 0.6) / wide).clamp(0.0, 1.0)
    }

    /// Admittance at bridge position `x` (0..1) and frequency `f`: (re, im).
    /// The real part is held to within a factor or two of its local mean:
    /// a real bridge has two feet and a rim to share the load, so no single
    /// mode swallows a string whole and none leaves it hanging.
    pub fn admittance(&self, x: f64, f: f64) -> (f64, f64) {
        let (z, t) = zone_of(x);
        let w = 2.0 * PI * f;
        let (mut re, mut im) = (0.0, 0.0);
        for (m, &y) in self.modes.iter().zip(&self.ymodal) {
            let wm = 2.0 * PI * m.f;
            let phi = m.phi[z] * (1.0 - t) + m.phi[z + 1] * t;
            // iw / (wm^2 - w^2 + 2 i sig w)
            let (a, b) = (wm * wm - w * w, 2.0 * m.sig * w);
            let d = a * a + b * b;
            re += y * phi * phi * w * b / d;
            im += y * phi * phi * w * a / d;
        }
        let (foot, mean) = (self.footing(x), self.mean(x, f));
        let (least, most) = self.make.hold;
        let (re, im) = (re * foot, im * foot);
        (re.clamp(least * mean, most * mean), im.clamp(-1.5 * mean, 1.5 * mean))
    }

    /// Impulse responses, `[zone][side]`, from bridge force to the mics.
    pub fn responses(&self, sr: f64, preset: Preset) -> Vec<[Vec<f32>; 2]> {
        let n = (0.75 * sr) as usize;
        let mut out: Vec<[Vec<f32>; 2]> = (0..ZONES).map(|_| [vec![0.0; n], vec![0.0; n]]).collect();
        let mut r = Rng::new(rng::seed(self.make.air_seed));
        for m in &self.modes {
            if m.f > 0.46 * sr {
                break;
            }
            // a mode of amplitude a and decay s averages a^2 d / (4 s) in
            // power over its neighbourhood: solve a for the wanted level
            let a = 10f64.powf(tilt_db(m.f, preset) / 20.0) * (4.0 * m.sig / density(m.f)).sqrt();
            // the two mics hear the lobes of the mode's pattern: in phase
            // while the wavelength is long, on their own above
            let far = (m.f / 260.0).min(1.0);
            let ang = far * PI * 0.42 * r.bipolar() as f64;
            let lean = self.make.lean * r.bipolar() as f64;
            let gl = (0.25 * PI + lean).cos() * std::f64::consts::SQRT_2;
            let gr = (0.25 * PI + lean).sin() * std::f64::consts::SQRT_2;
            let (dl, dr) = (ang, -ang);
            let w = 2.0 * PI * m.f / sr;
            let len = ((9.5 / m.sig * sr) as usize).min(n);
            let dec = (-m.sig / sr).exp();
            let (cw, sw) = (w.cos() * dec, w.sin() * dec);
            let (mut c, mut s) = (1.0f64, 0.0f64);
            // the two sides as cos/sin mixtures of one oscillator
            let (lc, ls, rc, rs) = (gl * dl.cos(), gl * dl.sin(), gr * dr.cos(), gr * dr.sin());
            let mut g = [[0.0f32; 2]; ZONES];
            for (z, g) in g.iter_mut().enumerate() {
                // player's side: the bass end leans left, the treble right
                let pan = 0.16 * (z as f64 / (ZONES - 1) as f64 * 2.0 - 1.0);
                // the bass bridge drives the broad back of the board, which
                // speaks best an octave or two above its strings
                let low = ((3.4 - z as f64) / 1.8).clamp(0.0, 1.0);
                let (lift, at, wide) = self.make.low;
                let a = a * 10f64.powf(low * lift * (-((m.f / at).ln() / wide).powi(2)).exp() / 20.0);
                // ... though heavy strings on a stiff corner are no louder
                let a = a * 10f64.powf(-8.0 * (1.0 - z as f64 / 2.5).clamp(0.0, 1.0) / 20.0);
                *g = [(a * m.phi[z] * (1.0 - pan) / sr) as f32, (a * m.phi[z] * (1.0 + pan) / sr) as f32];
            }
            for i in 0..len {
                let l = (c * lc - s * ls) as f32;
                let rr = (c * rc - s * rs) as f32;
                for z in 0..ZONES {
                    out[z][0][i] += g[z][0] * l;
                    out[z][1][i] += g[z][1] * rr;
                }
                let t = c * cw - s * sw;
                s = c * sw + s * cw;
                c = t;
            }
        }
        for z in &mut out {
            for ch in z.iter_mut() {
                // the pressure starts from nothing: a force cannot move wood
                // at once (0.12 ms), and the end is let down gently
                // a board smaller than the wave it would make only pushes air
                // round its own edge: fourth order down below 80 Hz
                highpass(ch, 80.0, sr);
                let rise = (1.2e-4 * sr).max(1.0);
                for (i, v) in ch.iter_mut().enumerate().take(4 * rise as usize) {
                    *v *= 1.0 - (-(i as f64 + 0.5) / rise).exp() as f32;
                }
                let fade = n / 5;
                for i in 0..fade {
                    ch[n - 1 - i] *= i as f32 / fade as f32;
                }
            }
        }
        out
    }
}

/// How loud each key would come out through `h`, as the technician hears it
/// before voicing: `keys` gives its bridge position, partial 1 and strike
/// point. Returns a gain per key that brings it most of the way to the
/// average of its neighbours, within 5 dB. A board's modes make one note
/// boom and the next one shy; a tuned and voiced piano has had that evened
/// out hammer by hammer, and what is left is character.
pub fn voicing(h: &[[Vec<f32>; 2]], keys: &[(f64, f64, f64)], sr: f64, preset: Preset) -> Vec<f32> {
    if !make(preset).voiced {
        return vec![1.0; keys.len()];
    }
    // (the last few hundredths of a second are faded to nothing anyway)
    let n = h[0][0].len().next_power_of_two().min(crate::spectral::FFT_MAX);
    // left and right in one transform, split by its symmetry
    let spec: Vec<(Vec<f32>, Vec<f32>)> = h
        .iter()
        .map(|h| {
            let (mut re, mut im) = (h[0].clone(), h[1].clone());
            re.resize(n, 0.0);
            im.resize(n, 0.0);
            fft(&mut re, &mut im, false);
            (re, im)
        })
        .collect();
    let level: Vec<f64> = keys
        .iter()
        .map(|&(x, hz, strike)| {
            let (z, t) = zone_of(x);
            let mix = |k: usize| {
                let at = |v: usize| {
                    (
                        spec[z].0[v] as f64 * (1.0 - t) + spec[z + 1].0[v] as f64 * t,
                        spec[z].1[v] as f64 * (1.0 - t) + spec[z + 1].1[v] as f64 * t,
                    )
                };
                // (bin 0 is its own mirror)
                let (a, b) = (at(k), at((n - k) % n));
                // |L|^2 + |R|^2
                0.5 * (a.0 * a.0 + a.1 * a.1 + b.0 * b.0 + b.1 * b.1)
            };
            let mut e = 0.0;
            for m in 1..=8 {
                let f = m as f64 * hz;
                let k = (f / sr * n as f64).round() as usize;
                if k < 1 || k + 1 >= n / 2 {
                    break;
                }
                // the blow's spectrum and the ear's, roughly
                let g = (m as f64 * PI * strike).sin() / (1.0 + (f / (350.0 + 1.2 * hz)).powi(2));
                let ear = f * f / (f * f + 9e4);
                e += g * g * ear * (mix(k - 1) + 2.0 * mix(k) + mix(k + 1)) * 0.25;
            }
            10.0 * (e + 1e-30).log10()
        })
        .collect();
    (0..keys.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(5), (i + 6).min(keys.len()));
            let mean = level[a..b].iter().sum::<f64>() / (b - a) as f64;
            10f64.powf((0.8 * (mean - level[i])).clamp(-5.0, 5.0) / 20.0) as f32
        })
        .collect()
}

/// Fourth-order Butterworth high pass, in place.
fn highpass(x: &mut [f32], f: f64, sr: f64) {
    let k = (PI * f / sr).tan();
    for q in [0.541_196_1, 1.306_563] {
        let n = 1.0 / (1.0 + k / q + k * k);
        let (a1, a2) = (2.0 * (k * k - 1.0) * n, (1.0 - k / q + k * k) * n);
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for v in x.iter_mut() {
            let i = *v as f64;
            let o = n * i + s1;
            s1 = -2.0 * n * i - a1 * o + s2;
            s2 = n * i - a2 * o;
            *v = o as f32;
        }
    }
}

/// The room the pair stands in: early reflections off lid, floor and walls
/// and a short diffuse tail, `[side in][side out]`. A plain small hall, there
/// so the instrument stands somewhere; a song's own reverb does the rest.
pub fn room(sr: f64, preset: Preset) -> Vec<[Vec<f32>; 2]> {
    let (t_low, t_high, len) = if preset == Preset::Felt { (0.45, 0.22, 0.6) } else { (1.0, 0.42, 1.25) };
    let n = (len * sr) as usize;
    let mut out: Vec<[Vec<f32>; 2]> = (0..2).map(|_| [vec![0.0; n], vec![0.0; n]]).collect();
    let mut r = Rng::new(rng::seed(6601));
    for i in 0..2 {
        for o in 0..2 {
            let h = &mut out[i][o];
            // early: a dozen arrivals, thinning in level with their path
            let mut t = 0.0035 + 0.002 * r.unipolar() as f64;
            for _ in 0..14 {
                let k = t * sr;
                let j = k as usize;
                let fr = (k - j as f64) as f32;
                let g = (0.9 * (0.0045 / t).powf(0.8)) as f32 * if r.bipolar() > 0.0 { 1.0 } else { -1.0 };
                if j + 3 < n {
                    // each wall takes the edge off
                    h[j] += 0.35 * g * (1.0 - fr);
                    h[j + 1] += g * (0.45 + 0.1 * fr);
                    h[j + 2] += 0.35 * g * fr;
                }
                t *= 1.0 + 0.32 * (0.4 + r.unipolar() as f64);
            }
            // diffuse: noise in two bands with their own decay, growing in
            // over the first 25 ms while the arrivals thicken
            let c = (-2.0 * PI * 1400.0 / sr).exp() as f32;
            let c2 = (-2.0 * PI * 6500.0 / sr).exp() as f32;
            let hp = (-2.0 * PI * 90.0 / sr).exp() as f32;
            let (mut lo, mut top, mut dc) = (0.0f32, 0.0f32, 0.0f32);
            for (k, v) in h.iter_mut().enumerate() {
                let ts = k as f64 / sr;
                let x = r.bipolar();
                top = x + c2 * (top - x);
                lo = top + c * (lo - top);
                dc = lo + hp * (dc - lo);
                let grow = 1.0 - (-ts / 0.025).exp();
                let el = (-6.91 * ts / t_low).exp() * grow;
                let eh = (-6.91 * ts / t_high).exp() * grow;
                *v += 0.11 * ((lo - dc) * 1.5 * el as f32 + (top - lo) * eh as f32);
            }
            let fade = n / 5;
            for k in 0..fade {
                h[n - 1 - k] *= k as f32 / fade as f32;
            }
            // half of each side crosses over
            let g = if i == o { 0.8 } else { 0.5 };
            h.iter_mut().for_each(|v| *v *= g);
        }
    }
    out
}

/// Which two driving points a bridge position lies between, and how far.
pub fn zone_of(x: f64) -> (usize, f64) {
    let p = x.clamp(0.0, 1.0) * (ZONES - 1) as f64;
    let z = (p as usize).min(ZONES - 2);
    (z, p - z as f64)
}

// ---------------------------------------------------------------------------
// Many inputs, one stereo output, one block at a time
// ---------------------------------------------------------------------------

/// Block lengths of the partitioned convolution. A tier of block B covers
/// taps from 2B up to where the next tier begins. What a block adds is thus
/// due only once the next one has come in, and is worked out meanwhile, a
/// share in every small block: none of them has to carry a big transform
/// and all its products at once.
const TIERS: [usize; 3] = [BLOCK, 512, 4096];

struct Tier {
    b: usize,
    parts: usize,
    inputs: usize,
    /// spectra of h_left + i h_right, [input][part][bin], interleaved apart
    hr: Vec<f32>,
    hi: Vec<f32>,
    /// spectra of past input blocks, a ring over parts
    xr: Vec<f32>,
    xi: Vec<f32>,
    at: usize,
    /// blocks the ring still holds something in, per input
    live: Vec<usize>,
    fill: usize,
    /// every input's block now coming in, the last one, the one before
    heard: [Vec<f32>; 3],
    outl: Vec<f32>,
    outr: Vec<f32>,
    /// the sum being worked out
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Tier {
    fn new(b: usize, h: &[[Vec<f32>; 2]], from: usize, to: usize) -> Self {
        let inputs = h.len();
        let parts = (to - from).div_ceil(b);
        let n = 2 * b;
        let (mut hr, mut hi) = (vec![0.0; inputs * parts * n], vec![0.0; inputs * parts * n]);
        for (i, h) in h.iter().enumerate() {
            for p in 0..parts {
                let (a, e) = (from + p * b, (from + (p + 1) * b).min(to));
                let o = (i * parts + p) * n;
                hr[o..o + e - a].copy_from_slice(&h[0][a..e]);
                hi[o..o + e - a].copy_from_slice(&h[1][a..e]);
                fft(&mut hr[o..o + n], &mut hi[o..o + n], false);
            }
        }
        Tier {
            b,
            parts,
            inputs,
            hr,
            hi,
            xr: vec![0.0; inputs * parts * n],
            xi: vec![0.0; inputs * parts * n],
            at: 0,
            live: vec![0; inputs],
            fill: 0,
            heard: std::array::from_fn(|_| vec![0.0; inputs * b]),
            outl: vec![0.0; b],
            outr: vec![0.0; b],
            re: vec![0.0; n],
            im: vec![0.0; n],
        }
    }

    /// Add this block's share to the output, then take the block in.
    fn run(&mut self, x: &[[f32; BLOCK]], l: &mut [f32; BLOCK], r: &mut [f32; BLOCK]) {
        for t in 0..BLOCK {
            l[t] += self.outl[self.fill + t];
            r[t] += self.outr[self.fill + t];
        }
        for (i, x) in x.iter().enumerate() {
            let o = i * self.b + self.fill;
            self.heard[0][o..o + BLOCK].copy_from_slice(x);
        }
        self.fill += BLOCK;
        if self.fill == self.b {
            self.fill = 0;
            self.outl.copy_from_slice(&self.re[self.b..]);
            self.outr.copy_from_slice(&self.im[self.b..]);
            self.re.fill(0.0);
            self.im.fill(0.0);
            self.heard.rotate_right(1);
            self.at = (self.at + self.parts - 1) % self.parts;
        }
        self.work(self.fill / BLOCK, self.b / BLOCK);
    }

    /// One of the `shares` in which the last block is worked out: for every
    /// input a transform and its products, and at the end the way back.
    fn work(&mut self, share: usize, shares: usize) {
        let each = 1 + self.parts;
        let steps = self.inputs * each + 1;
        for step in share * steps / shares..(share + 1) * steps / shares {
            match (step / each, step % each) {
                (i, _) if i == self.inputs => fft(&mut self.re, &mut self.im, true),
                (i, 0) => self.transform(i),
                (i, p) => self.multiply(i, p - 1),
            }
        }
    }

    /// The spectrum of an input's last two blocks, into the ring.
    fn transform(&mut self, i: usize) {
        let (b, n) = (self.b, 2 * self.b);
        let o = (i * self.parts + self.at) * n;
        let (xr, xi) = (&mut self.xr[o..o + n], &mut self.xi[o..o + n]);
        xr[..b].copy_from_slice(&self.heard[2][i * b..(i + 1) * b]);
        xr[b..].copy_from_slice(&self.heard[1][i * b..(i + 1) * b]);
        xi.fill(0.0);
        if xr.iter().any(|v| *v != 0.0) {
            fft(xr, xi, false);
            self.live[i] = self.parts;
        } else {
            self.live[i] = self.live[i].saturating_sub(1);
        }
    }

    /// Part `p` of an input's response times what came in `p` blocks ago.
    fn multiply(&mut self, i: usize, p: usize) {
        if self.live[i] == 0 {
            return;
        }
        let n = 2 * self.b;
        let xo = (i * self.parts + (self.at + p) % self.parts) * n;
        let ho = (i * self.parts + p) * n;
        let (xr, xi) = (&self.xr[xo..xo + n], &self.xi[xo..xo + n]);
        let (hr, hi) = (&self.hr[ho..ho + n], &self.hi[ho..ho + n]);
        let (re, im) = (&mut self.re[..n], &mut self.im[..n]);
        for k in 0..n {
            re[k] += xr[k] * hr[k] - xi[k] * hi[k];
            im[k] += xr[k] * hi[k] + xi[k] * hr[k];
        }
    }
}

/// Taps before the first tier begins.
const HEAD: usize = 2 * TIERS[0];

/// `inputs` mono signals each through its own stereo response, summed.
pub struct Convolver {
    /// the first taps, done directly: [input][side][tap]
    head: Vec<[[f32; HEAD]; 2]>,
    past: Vec<[f32; HEAD + BLOCK]>,
    tiers: Vec<Tier>,
    pub len: usize,
}

impl Convolver {
    pub fn new(h: &[[Vec<f32>; 2]]) -> Self {
        let len = h[0][0].len();
        let mut head = vec![[[0.0; HEAD]; 2]; h.len()];
        for (hd, h) in head.iter_mut().zip(h) {
            for s in 0..2 {
                hd[s].copy_from_slice(&h[s][..HEAD]);
            }
        }
        let mut tiers = Vec::new();
        for (i, &b) in TIERS.iter().enumerate() {
            let to = TIERS.get(i + 1).map_or(len, |&t| len.min(2 * t));
            if 2 * b < to {
                tiers.push(Tier::new(b, h, 2 * b, to));
            }
        }
        Convolver { head, past: vec![[0.0; HEAD + BLOCK]; h.len()], tiers, len }
    }

    pub fn process(&mut self, x: &[[f32; BLOCK]], l: &mut [f32; BLOCK], r: &mut [f32; BLOCK]) {
        for (i, x) in x.iter().enumerate() {
            let past = &mut self.past[i];
            past.copy_within(BLOCK.., 0);
            past[HEAD..].copy_from_slice(x);
            if past.iter().all(|v| *v == 0.0) {
                continue;
            }
            for k in 0..HEAD {
                let (a, b) = (self.head[i][0][k], self.head[i][1][k]);
                let src = &past[HEAD - k..HEAD - k + BLOCK];
                for t in 0..BLOCK {
                    l[t] += a * src[t];
                    r[t] += b * src[t];
                }
            }
        }
        for t in &mut self.tiers {
            t.run(x, l, r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The partitioned convolution is the plain one.
    #[test]
    fn partitions_add_up_to_the_convolution() {
        let mut r = Rng::new(5);
        let n = 9000;
        let h: Vec<[Vec<f32>; 2]> = (0..2)
            .map(|_| {
                let mut v = || (0..n).map(|i| r.bipolar() * (-(i as f32) / 3000.0).exp()).collect::<Vec<f32>>();
                [v(), v()]
            })
            .collect();
        let mut c = Convolver::new(&h);
        let total = 12 * 1024;
        let x: Vec<Vec<f32>> = (0..2).map(|_| (0..total).map(|_| r.bipolar()).collect()).collect();
        let (mut ol, mut or) = (Vec::new(), Vec::new());
        for b in 0..total / BLOCK {
            let blk: Vec<[f32; BLOCK]> = x.iter().map(|x| x[b * BLOCK..(b + 1) * BLOCK].try_into().unwrap()).collect();
            let (mut l, mut rr) = ([0.0; BLOCK], [0.0; BLOCK]);
            c.process(&blk, &mut l, &mut rr);
            ol.extend_from_slice(&l);
            or.extend_from_slice(&rr);
        }
        for t in [0usize, 63, 64, 700, 5000, 9100, 12287] {
            for (side, o) in [&ol, &or].iter().enumerate() {
                let want: f64 = (0..2)
                    .map(|i| (0..n.min(t + 1)).map(|k| h[i][side][k] as f64 * x[i][t - k] as f64).sum::<f64>())
                    .sum();
                assert!((want - o[t] as f64).abs() < 2e-3, "t {t} side {side}: {want} {}", o[t]);
            }
        }
    }

    /// The bridge gives about a thousandth of a metre a second per newton,
    /// and is always passive.
    #[test]
    fn admittance_is_passive_and_in_range() {
        let b = Board::new(Preset::Grand, 12000.0);
        let mut mean = 0.0;
        for i in 0..200 {
            let (re, _) = b.admittance(0.4, 100.0 + 5.0 * i as f64);
            assert!(re > 0.0);
            mean += re / 200.0;
        }
        assert!((5e-4..2e-3).contains(&mean), "{mean}");
    }
}
