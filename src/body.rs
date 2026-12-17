// src/body.rs
//
// Bodies: a track inside a modelled object or room (`track bell body=glass`,
// or the whole mix bus with a `body cathedral` line), heard through a
// convolution with an impulse response generated here from the body's
// physics, and a morph that carries it from one body into another
// (`body=room..cathedral`, `automate bell.body_morph`). Nothing is sampled
// or downloaded.
//
// Every body is one parametric model, so any two can be blended into a
// plausible third:
//   - modes: the structure's own resonances, each a frequency, a decay
//     (T60) and a level: a wine glass's ring modes (m = 2..7 of a thin ring,
//     f ∝ m(m²-1)/sqrt(m²+1): ratios 1, 2.83, 5.42, 8.77, 12.9, 17.7 over
//     760 Hz, off the equal-tempered notes as a real glass is, each a
//     slightly split doublet that beats, as a real glass does), a steel box's panel bending modes (f_mn = (π/2) sqrt(D/ρh)
//     ((m/a)² + (n/b)²) for 1.2 mm steel), plywood panels and a port for
//     the wooden crate, a 2 m tube's axial series (n c / 2L), a room's own
//     low modes. Struck, each rises from zero as a decaying sine.
//   - the cavity: a shoebox (dims, metres) whose early reflections come
//     from the image-source method out to 1.5 mixing times (sqrt(V) ms),
//     walls reflecting sqrt(1-α) with α from Sabine's T60 = 0.161 V / (S α),
//     and whose diffuse tail is noise at the level the diffuse field holds
//     against the direct sound (4/R against 1/(4π d²), R = S α / (1-α)),
//     every frequency decaying at its own T60: shaped frame by frame in a
//     short-time transform from three anchors (250 Hz and below, 1-2 kHz,
//     8 kHz and up, log-frequency between), so there are no crossovers
//   - the direct path, from the source to the listener
// Times are measured from the direct sound's arrival, so a body adds no
// delay of its own, and the response is scaled to unit energy, so a
// broadband part keeps its loudness inside any body. A long-ringing mode
// gives a steady tone right on it far more than that (a glass mode, 4 s
// long and half a hertz wide, +40 dB), as a real body does; the glass's
// modes sit between the equal-tempered notes. Left and right are two
// listening points an ear spacing apart (less in a small body); each mode
// reaches both with one sign and size, a moment apart, as a wave from its
// own direction, and the tails are independent noise.
//
// Bodies: glass, metal (a steel box), wood (a wooden crate), tube (a 2 m
// steel tube), room, hall, cathedral.
//
// Morph: `body_morph` 0..1 runs through 17 bodies, the two ends and 15
// interpolated between them (dimensions and decay times geometrically,
// the modes paired in order of frequency, the unmatched ones fading), all
// generated in parallel before the first sample, and crossfades between
// the two nearest. Every body shares one input history, so a body the
// morph arrives at already rings with everything played into the track
// before; the ones on either side of the two are kept worked out as well,
// so that arriving costs little.
//
// The convolution is partitioned in tiers, so it adds no latency: the
// first 64 taps direct, taps 64-2047 in 64-sample blocks, 2048-32767 in
// 2048-sample blocks, each computed the moment its input is complete; the
// rest in 16384-sample blocks (FFT 32768). Those start two blocks in, not
// one, so each has a whole block's time to be worked out, and that is what
// it takes: a few pieces of it every 64 samples, never all at once.

use std::sync::Arc;

use crate::rng;
use crate::spectral::{fft, fft_piece, fft_pieces, work, CHUNK};

/// Taps convolved directly, sample by sample.
const DIRECT: usize = 64;
/// The tiers worked out a block at a time: (block length, the tap where
/// the tier ends). A tier of block B starts at tap B (the previous tier's
/// end), so a block is wanted the moment its input is complete.
const TIERS: [(usize, usize); 2] = [(64, 2048), (2048, 2 * FAR)];
/// The block length of everything after that.
const FAR: usize = 16384;
/// Samples from one slice of the far blocks' work to the next.
const SLICE: usize = 64;
/// Pieces (of CHUNK numbers) in a slice for a body the morph has just come
/// near: the longest there is takes 16 slices at 48 kHz, 21 ms, or twice that
/// if a block ends meanwhile. A morph from end to end in less than 0.7 s can
/// be there sooner; what is missing then is done at once, as all of it was
/// before there were slices, and that block is late.
const CATCH_UP: usize = 13;
/// Bodies kept at hand in a morph: the two it is between, and the next on
/// either side.
const AT_HAND: usize = 4;
/// The longest impulse response, seconds.
const MAX_IR_S: f32 = 12.0;
/// Bodies a morph passes through, end to end.
const MORPH_STEPS: usize = 16;
const SOUND_C: f32 = 343.0;

/// One of the bodies a song can name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyKind {
    Glass,
    Metal,
    Wood,
    Tube,
    Room,
    Hall,
    Cathedral,
}

impl BodyKind {
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "glass" => Self::Glass,
            "metal" => Self::Metal,
            "wood" => Self::Wood,
            "tube" => Self::Tube,
            "room" => Self::Room,
            "hall" => Self::Hall,
            "cathedral" => Self::Cathedral,
            _ => return None,
        })
    }

    pub const NAMES: &'static str = "glass, metal, wood, tube, room, hall, cathedral";

    pub fn spec(self) -> BodySpec {
        let mut seed = rng::seed(match self {
            Self::Glass => 11,
            Self::Metal => 12,
            Self::Wood => 13,
            Self::Tube => 14,
            Self::Room => 15,
            Self::Hall => 16,
            Self::Cathedral => 17,
        });
        match self {
            Self::Glass => {
                // a thin ring's flexural modes, m = 2..7, each a doublet
                let ring = |m: f32| m * (m * m - 1.0) / (m * m + 1.0).sqrt();
                let f1 = 760.0;
                let t60 = [4.0, 3.2, 2.4, 1.8, 1.3, 1.0];
                let gain = [1.0, 0.6, 0.45, 0.3, 0.22, 0.15];
                let mut modes = Vec::new();
                for (i, m) in (2..=7).enumerate() {
                    let f = f1 * ring(m as f32) / ring(2.0);
                    modes.push(Mode { freq: f, t60: t60[i], gain: gain[i] });
                    modes.push(Mode { freq: f * 1.0015, t60: t60[i], gain: 0.7 * gain[i] });
                }
                BodySpec {
                    dims: [0.07, 0.07, 0.11],
                    t60: [0.12, 0.08, 0.05],
                    modes,
                    mode_share: 0.95,
                    direct: 0.0,
                }
            }
            Self::Metal => {
                // 1.2 mm steel panels: E 200 GPa, ν 0.3, ρ 7850
                let k = plate_coefficient(200e9, 0.3, 7850.0, 0.0012);
                let mut modes = Vec::new();
                for &(a, b) in &[(0.6f32, 0.45f32), (0.6, 0.35), (0.45, 0.35)] {
                    plate_modes(&mut modes, k, a, b, 150.0, 8000.0, 40, &mut seed, |f| {
                        (3.0 * (f / 400.0).powf(-0.4)).clamp(0.4, 3.5)
                    });
                }
                BodySpec {
                    dims: [0.6, 0.45, 0.35],
                    t60: [0.8, 0.6, 0.35],
                    modes,
                    mode_share: 0.5,
                    direct: 0.1,
                }
            }
            Self::Wood => {
                // 12 mm plywood: E 8 GPa, ν 0.3, ρ 600; and the port
                let k = plate_coefficient(8e9, 0.3, 600.0, 0.012);
                let mut modes = vec![Mode { freq: 140.0, t60: 0.3, gain: 1.0 }];
                for &(a, b) in &[(0.5f32, 0.35f32), (0.5, 0.3)] {
                    plate_modes(&mut modes, k, a, b, 150.0, 4000.0, 15, &mut seed, |f| {
                        (0.35 * (f / 300.0).powf(-0.5)).clamp(0.06, 0.4)
                    });
                }
                BodySpec {
                    dims: [0.5, 0.35, 0.3],
                    t60: [0.3, 0.18, 0.08],
                    modes,
                    mode_share: 0.4,
                    direct: 0.25,
                }
            }
            Self::Tube => {
                // the axial series of a 2 m tube, and a few shell modes
                let mut modes: Vec<Mode> = (1..=40)
                    .map(|n| {
                        let f = n as f32 * SOUND_C / 4.0;
                        Mode {
                            freq: f,
                            t60: (1.6 * (f / 100.0).powf(-0.3)).clamp(0.3, 1.6),
                            gain: 1.0 / (n as f32).sqrt(),
                        }
                    })
                    .collect();
                for _ in 0..10 {
                    modes.push(Mode {
                        freq: rng::range(&mut seed, 1000.0, 6000.0),
                        t60: 1.5,
                        gain: 0.3,
                    });
                }
                BodySpec {
                    dims: [2.0, 0.08, 0.08],
                    t60: [1.2, 0.9, 0.5],
                    modes,
                    mode_share: 0.7,
                    direct: 0.05,
                }
            }
            Self::Room => {
                // the room's own low modes, below 150 Hz
                let dims = [4.5f32, 3.6, 2.7];
                let mut modes = Vec::new();
                for nx in 0..4 {
                    for ny in 0..4 {
                        for nz in 0..3 {
                            if nx + ny + nz == 0 {
                                continue;
                            }
                            let f = 0.5
                                * SOUND_C
                                * ((nx as f32 / dims[0]).powi(2)
                                    + (ny as f32 / dims[1]).powi(2)
                                    + (nz as f32 / dims[2]).powi(2))
                                .sqrt();
                            if f < 150.0 {
                                modes.push(Mode { freq: f, t60: 0.6, gain: 1.0 });
                            }
                        }
                    }
                }
                BodySpec {
                    dims,
                    t60: [0.55, 0.45, 0.35],
                    modes,
                    mode_share: 0.05,
                    direct: 1.0,
                }
            }
            Self::Hall => BodySpec {
                dims: [32.0, 22.0, 14.0],
                t60: [2.4, 2.0, 1.3],
                modes: Vec::new(),
                mode_share: 0.0,
                direct: 1.0,
            },
            Self::Cathedral => BodySpec {
                dims: [80.0, 30.0, 35.0],
                t60: [8.0, 6.5, 3.5],
                modes: Vec::new(),
                mode_share: 0.0,
                direct: 1.0,
            },
        }
    }
}

/// sqrt(D / ρh) × π/2 for a plate: f_mn = this × ((m/a)² + (n/b)²).
fn plate_coefficient(e: f32, nu: f32, rho: f32, h: f32) -> f32 {
    let d = e * h * h * h / (12.0 * (1.0 - nu * nu));
    std::f32::consts::FRAC_PI_2 * (d / (rho * h)).sqrt()
}

/// About `keep` of an a × b plate's bending modes between lo and hi Hz,
/// chosen at random, each with the decay `t60(f)`.
#[allow(clippy::too_many_arguments)]
fn plate_modes(
    out: &mut Vec<Mode>,
    k: f32,
    a: f32,
    b: f32,
    lo: f32,
    hi: f32,
    keep: usize,
    seed: &mut u32,
    t60: impl Fn(f32) -> f32,
) {
    let mut all = Vec::new();
    for m in 1..80 {
        for n in 1..80 {
            let f = k * ((m as f32 / a).powi(2) + (n as f32 / b).powi(2));
            if f >= lo && f <= hi {
                all.push(f);
            }
        }
    }
    let p = (keep as f32 / all.len().max(1) as f32).min(1.0);
    for f in all {
        if rng::unipolar(seed) < p {
            out.push(Mode {
                freq: f,
                t60: t60(f),
                gain: rng::range(seed, 0.4, 1.0) / (f / 300.0).sqrt(),
            });
        }
    }
}

/// One resonance: Hz, seconds to fall 60 dB, amplitude.
#[derive(Clone, Copy, Debug)]
pub struct Mode {
    pub freq: f32,
    pub t60: f32,
    pub gain: f32,
}

/// A body, in the one parametric form every body shares.
#[derive(Clone, Debug)]
pub struct BodySpec {
    /// The cavity, metres.
    pub dims: [f32; 3],
    /// The cavity's decay below 500 Hz, in the middle and above 4 kHz.
    pub t60: [f32; 3],
    pub modes: Vec<Mode>,
    /// The modes' share of the response's energy.
    pub mode_share: f32,
    /// The direct path's level against the physical one (0 = the
    /// listener only hears the body, as inside a glass).
    pub direct: f32,
}

impl BodySpec {
    /// The body `t` of the way from `a` to `b`.
    pub fn between(a: &BodySpec, b: &BodySpec, t: f32) -> BodySpec {
        let t = t.clamp(0.0, 1.0);
        let geo = |x: f32, y: f32| x.max(1e-6).powf(1.0 - t) * y.max(1e-6).powf(t);
        let lin = |x: f32, y: f32| x + (y - x) * t;
        let mut ma = a.modes.clone();
        let mut mb = b.modes.clone();
        ma.sort_by(|x, y| x.freq.total_cmp(&y.freq));
        mb.sort_by(|x, y| x.freq.total_cmp(&y.freq));
        let n = ma.len().max(mb.len());
        let mut modes = Vec::with_capacity(n);
        for i in 0..n {
            match (ma.get(i), mb.get(i)) {
                (Some(x), Some(y)) => modes.push(Mode {
                    freq: geo(x.freq, y.freq),
                    t60: geo(x.t60, y.t60),
                    gain: lin(x.gain, y.gain),
                }),
                (Some(x), None) => modes.push(Mode { gain: x.gain * (1.0 - t), ..*x }),
                (None, Some(y)) => modes.push(Mode { gain: y.gain * t, ..*y }),
                (None, None) => {}
            }
        }
        BodySpec {
            dims: [geo(a.dims[0], b.dims[0]), geo(a.dims[1], b.dims[1]), geo(a.dims[2], b.dims[2])],
            t60: [geo(a.t60[0], b.t60[0]), geo(a.t60[1], b.t60[1]), geo(a.t60[2], b.t60[2])],
            modes,
            mode_share: lin(a.mode_share, b.mode_share),
            direct: lin(a.direct, b.direct),
        }
    }

    /// The response's length at `sr`: until its slowest part has fallen
    /// 63 dB, past the mixing time.
    fn ir_len(&self, sr: f32) -> usize {
        let longest = self
            .modes
            .iter()
            .filter(|m| m.gain > 0.0)
            .map(|m| m.t60)
            .chain(self.t60.iter().copied())
            .fold(0.0f32, f32::max);
        (((longest * 1.05 + self.mixing_time()) * sr) as usize).clamp(2048, (MAX_IR_S * sr) as usize)
    }

    /// When the reflections have become a diffuse field: sqrt(V) ms.
    fn mixing_time(&self) -> f32 {
        let [lx, ly, lz] = self.dims;
        ((lx * ly * lz).sqrt() * 0.001).clamp(0.001, 0.1)
    }

    /// The body's impulse response at `sr`: (left, right), unit energy.
    pub fn impulse_response(&self, sr: f32, seed: u32) -> (Vec<f32>, Vec<f32>) {
        let len = self.ir_len(sr);
        let t_mix = self.mixing_time();
        let [lx, ly, lz] = self.dims;
        let vol = lx * ly * lz;
        let area = 2.0 * (lx * ly + lx * lz + ly * lz);
        let mut out = [vec![0.0f32; len], vec![0.0f32; len]];
        let mut modal = [vec![0.0f32; len], vec![0.0f32; len]];
        // Sabine's absorption for the middle band, and the diffuse field
        let alpha = (0.161 * vol / (area * self.t60[1].max(0.01))).clamp(0.01, 0.95);
        let beta = (1.0 - alpha).sqrt();
        let r_const = area * alpha / (1.0 - alpha);
        let src = [0.35 * lx, 0.6 * ly, 0.4 * lz];
        // two listening points an ear spacing apart (less in a small body)
        let sep = (0.1 * lx).min(0.17);
        for c in 0..2 {
            let mut s = seed ^ rng::seed(c as u32 + 101);
            let listener = [0.55 * lx + (c as f32 - 0.5) * sep, 0.3 * ly, 0.5 * lz];
            let dist = |p: [f32; 3]| {
                ((p[0] - listener[0]).powi(2) + (p[1] - listener[1]).powi(2) + (p[2] - listener[2]).powi(2))
                    .sqrt()
            };
            let d0 = dist(src).max(0.01);
            let h = &mut out[c];
            // the direct path, at the response's start
            h[0] += self.direct;
            // early reflections: image sources out to 1.5 mixing times
            let reach = SOUND_C * 1.5 * t_mix + d0;
            let span = |l: f32| (reach / (2.0 * l)).ceil() as i32 + 1;
            let mut early_e = 0.0f32;
            let mut images = 0;
            'img: for nx in -span(lx)..=span(lx) {
                for ny in -span(ly)..=span(ly) {
                    for nz in -span(lz)..=span(lz) {
                        for u in 0..8u32 {
                            let (ux, uy, uz) = ((u & 1) as i32, ((u >> 1) & 1) as i32, ((u >> 2) & 1) as i32);
                            let order = (2 * nx - ux).abs() + (2 * ny - uy).abs() + (2 * nz - uz).abs();
                            if order == 0 {
                                continue;
                            }
                            let mirror = |n: i32, flip: i32, l: f32, p: f32| {
                                2.0 * n as f32 * l + if flip == 1 { -p } else { p }
                            };
                            let d = dist([
                                mirror(nx, ux, lx, src[0]),
                                mirror(ny, uy, ly, src[1]),
                                mirror(nz, uz, lz, src[2]),
                            ]);
                            if d > reach {
                                continue;
                            }
                            let t = (d - d0) / SOUND_C * sr;
                            if t < 0.0 || t as usize + 1 >= len {
                                continue;
                            }
                            let g = beta.powi(order) * d0 / d;
                            let i = t as usize;
                            let f = t - i as f32;
                            h[i] += g * (1.0 - f);
                            h[i + 1] += g * f;
                            early_e += g * g;
                            images += 1;
                            if images >= 6000 {
                                break 'img;
                            }
                        }
                    }
                }
            }
            // the diffuse tail: the field's energy against the unit direct
            // sound (4/R against 1/4πd²), less what the reflections hold
            let rev_e = (4.0 / r_const.max(1e-6)) * 4.0 * std::f32::consts::PI * d0 * d0;
            let tail_e = (rev_e - early_e).max(0.1 * rev_e);
            let tail = diffuse_tail(self.t60, len, sr, &mut s);
            // it fades in over the mixing time, from half a mixing time on
            let t0 = ((t_mix * sr) as usize).max(1);
            let fade = |n: usize| {
                if n < t0 / 2 {
                    0.0
                } else if n < t0 / 2 + t0 {
                    let u = (n - t0 / 2) as f32 / t0 as f32;
                    0.5 - 0.5 * (std::f32::consts::PI * u).cos()
                } else {
                    1.0
                }
            };
            let env_e: f32 = tail.iter().enumerate().map(|(n, v)| (v * fade(n)).powi(2)).sum();
            let g = (tail_e / env_e.max(1e-12)).sqrt();
            for (n, v) in tail.iter().enumerate() {
                h[n] += g * fade(n) * v;
            }
        }
        // the modes: struck, each rises from zero as a decaying sine. The
        // listening points are close, so a mode reaches both with one sign
        // and size, a moment apart, as a wave from its own direction
        let mut ms = seed ^ rng::seed(77);
        for mode in &self.modes {
            // every mode draws, heard or not, so a morph's neighbours agree
            let sign = if rng::unipolar(&mut ms) < 0.5 { -1.0 } else { 1.0 };
            let a = sign * rng::range(&mut ms, 0.6, 1.0) as f64 * mode.gain as f64;
            let lag = (0.5 * sep * rng::range(&mut ms, -1.0, 1.0) / SOUND_C * sr) as f64;
            if mode.gain <= 0.0 || mode.freq >= 0.45 * sr {
                continue;
            }
            let w = std::f64::consts::TAU * mode.freq as f64 / sr as f64;
            let decay = (-6.9078 / (mode.t60.max(0.005) as f64 * sr as f64)).exp();
            let (cw, sw) = (w.cos() * decay, w.sin() * decay);
            let base = (0.5 * sep / SOUND_C * sr) as f64;
            for (c, m) in modal.iter_mut().enumerate() {
                let d = base + if c == 0 { -lag } else { lag };
                let start = d.ceil().max(0.0) as usize;
                let ph = w * (start as f64 - d);
                let (mut re, mut im) = (a * ph.cos(), a * ph.sin());
                for v in m.iter_mut().skip(start) {
                    *v += im as f32;
                    (re, im) = (re * cw - im * sw, re * sw + im * cw);
                }
            }
        }
        // the shares: the modes hold mode_share of the energy, the cavity
        // and the direct path the rest; then unit energy overall
        let energy = |v: &[Vec<f32>; 2]| -> f32 {
            0.5 * v.iter().map(|h| h.iter().map(|x| x * x).sum::<f32>()).sum::<f32>()
        };
        let share = self.mode_share.clamp(0.0, 1.0);
        let (ec, em) = (energy(&out), energy(&modal));
        let gc = if ec > 0.0 { ((1.0 - share) / ec).sqrt() } else { 0.0 };
        let gm = if em > 0.0 { (share / em).sqrt() } else { 0.0 };
        for c in 0..2 {
            for n in 0..len {
                out[c][n] = out[c][n] * gc + modal[c][n] * gm;
            }
        }
        let total = energy(&out);
        let g = if total > 0.0 { 1.0 / total.sqrt() } else { 0.0 };
        for h in out.iter_mut() {
            for v in h.iter_mut() {
                *v *= g;
            }
        }
        let [l, r] = out;
        (l, r)
    }
}

/// The decay at `f` Hz from a body's three bands: `t60[0]` at 250 Hz and
/// below, `t60[1]` from 1 to 2 kHz, `t60[2]` at 8 kHz and above, and
/// geometric between, along log frequency.
fn t60_at(t60: [f32; 3], f: f32) -> f32 {
    let lf = f.max(1.0).log2();
    let (a, b, c, d) = (250f32.log2(), 1000f32.log2(), 2000f32.log2(), 8000f32.log2());
    let geo = |x: f32, y: f32, u: f32| x.max(1e-3).powf(1.0 - u) * y.max(1e-3).powf(u);
    if lf <= a {
        t60[0]
    } else if lf < b {
        geo(t60[0], t60[1], (lf - a) / (b - a))
    } else if lf <= c {
        t60[1]
    } else if lf < d {
        geo(t60[1], t60[2], (lf - c) / (d - c))
    } else {
        t60[2]
    }
}

/// A diffuse field's decay: white noise shaped frame by frame in a
/// short-time transform, each bin falling at its own frequency's T60 from
/// frame to frame, and within a frame at the middle band's (so the frames'
/// seams carry no steps), every gain at most one.
fn diffuse_tail(t60: [f32; 3], len: usize, sr: f32, seed: &mut u32) -> Vec<f32> {
    const N: usize = 1024;
    const HOP: usize = N / 4;
    let tref = t60[1].max(0.005);
    let x: Vec<f32> = (0..len).map(|_| rng::bipolar(seed)).collect();
    let win: Vec<f32> =
        (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect();
    // the within-frame decay about the frame's centre
    let inner: Vec<f32> = (0..N)
        .map(|i| win[i] * (-6.9078 * (i as f32 - N as f32 / 2.0) / (tref * sr)).exp())
        .collect();
    let rate: Vec<f32> =
        (0..=N / 2).map(|k| 6.9078 / t60_at(t60, k as f32 * sr / N as f32).max(0.005)).collect();
    let mut out = vec![0.0f32; len];
    let (mut re, mut im) = (vec![0.0f32; N], vec![0.0f32; N]);
    // Hann in and out at a quarter-frame hop sums to 1.5
    let mut start = HOP as isize - N as isize;
    while start < len as isize {
        let t = (start as f32 + N as f32 / 2.0) / sr;
        if t > 0.0 && rate.iter().all(|r| r * t > 40.0) {
            break;
        }
        for i in 0..N {
            let n = start + i as isize;
            re[i] = if n >= 0 && (n as usize) < len { x[n as usize] * inner[i] } else { 0.0 };
            im[i] = 0.0;
        }
        fft(&mut re, &mut im, false);
        for k in 0..N {
            let g = (-rate[k.min(N - k)] * t.max(0.0)).exp();
            re[k] *= g;
            im[k] *= g;
        }
        fft(&mut re, &mut im, true);
        for i in 0..N {
            let n = start + i as isize;
            if n >= 0 && (n as usize) < len {
                out[n as usize] += re[i] * win[i] / 1.5;
            }
        }
        start += HOP as isize;
    }
    out
}

/// A transform's real and imaginary parts.
type Spectrum = (Vec<f32>, Vec<f32>);

/// One impulse response: its direct taps, each tier's partitions and the
/// far ones. Each partition is the transform of left + i·right, so one
/// inverse transform gives both channels.
struct Ir {
    direct: Vec<(f32, f32)>,
    tiers: Vec<Vec<Spectrum>>,
    far: Vec<Spectrum>,
}

impl Ir {
    fn new(l: &[f32], r: &[f32]) -> Self {
        let len = l.len().max(r.len());
        let at = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(0.0);
        let partitions = |b: usize, from: usize, end: usize| -> Vec<Spectrum> {
            (from..end.min(len))
                .step_by(b)
                .map(|start| {
                    let (mut re, mut im) = (vec![0.0f32; 2 * b], vec![0.0f32; 2 * b]);
                    for k in 0..b {
                        re[k] = at(l, start + k);
                        im[k] = at(r, start + k);
                    }
                    fft(&mut re, &mut im, false);
                    (re, im)
                })
                .collect()
        };
        Self {
            direct: (0..DIRECT).map(|i| (at(l, i), at(r, i))).collect(),
            tiers: TIERS.iter().map(|&(b, end)| partitions(b, b, end)).collect(),
            far: partitions(FAR, 2 * FAR, usize::MAX),
        }
    }
}

/// y += x h, bin by bin. Never inlined: the compiler knows that slices do
/// not overlap only where they are a function's arguments.
#[inline(never)]
fn add_product(yr: &mut [f32], yi: &mut [f32], (xr, xi): (&[f32], &[f32]), (hr, hi): (&[f32], &[f32])) {
    // equal-length slices, so the loop runs without bounds checks and
    // vectorises
    let n = yr.len();
    let (yi, xr, xi, hr, hi) = (&mut yi[..n], &xr[..n], &xi[..n], &hr[..n], &hi[..n]);
    for k in 0..n {
        yr[k] += xr[k] * hr[k] - xi[k] * hi[k];
        yi[k] += xr[k] * hi[k] + xi[k] * hr[k];
    }
    work::add(n);
}

/// One tier's shared input: the last two blocks, and the transforms of
/// every block window still inside the longest response (newest at head).
#[derive(Clone)]
struct Tier {
    b: usize,
    fill: usize,
    inb: Vec<f32>,
    fdl: Vec<Spectrum>,
    head: usize,
    yr: Vec<f32>,
    yi: Vec<f32>,
}

impl Tier {
    fn new(b: usize, parts: usize) -> Self {
        Self {
            b,
            fill: 0,
            inb: vec![0.0; 2 * b],
            fdl: vec![(vec![0.0; 2 * b], vec![0.0; 2 * b]); parts.max(1)],
            head: 0,
            yr: vec![0.0; 2 * b],
            yi: vec![0.0; 2 * b],
        }
    }

    /// The block just completed: transform the window, push it.
    fn push(&mut self) {
        self.head = (self.head + 1) % self.fdl.len();
        let (re, im) = &mut self.fdl[self.head];
        re.copy_from_slice(&self.inb);
        im.iter_mut().for_each(|v| *v = 0.0);
        fft(re, im, false);
        self.inb.copy_within(self.b.., 0);
    }

    /// The coming block's output for one response's partitions: partition
    /// p (taps (p+1)b..(p+2)b) against the window that ended p blocks ago.
    fn block(&mut self, parts: &[Spectrum], out: &mut [(f32, f32)]) {
        let depth = parts.len().min(self.fdl.len());
        if depth == 0 {
            out.iter_mut().for_each(|v| *v = (0.0, 0.0));
            return;
        }
        self.yr.fill(0.0);
        self.yi.fill(0.0);
        let len = self.fdl.len();
        for (p, (hr, hi)) in parts.iter().enumerate().take(depth) {
            let (xr, xi) = &self.fdl[(self.head + len - p) % len];
            add_product(&mut self.yr, &mut self.yi, (xr, xi), (hr, hi));
        }
        fft(&mut self.yr, &mut self.yi, true);
        for (i, o) in out.iter_mut().enumerate() {
            *o = (self.yr[self.b + i], self.yi[self.b + i]);
        }
    }
}

/// Pieces it takes to go through a far window once, and through a block.
const PER_WINDOW: usize = 2 * FAR / CHUNK;
const PER_BLOCK: usize = FAR / CHUNK;

/// The far blocks' shared input, and the work on them. Partition p (taps
/// (p+2)B..(p+3)B) against the window that ended p blocks before the block
/// now coming in gives what is heard in the block after it. All of that is
/// cut into pieces of CHUNK numbers, and every SLICE samples does its share.
///
/// Held still or morphing slowly, a slice is at most one piece of the
/// window, CATCH_UP for a body just come near, and for each of the others an
/// even share of its block: 1 piece at 48 kHz, 5 for the longest response at
/// 384 kHz. A block that sounds is never unfinished: `turn` and `play` see to
/// that.
#[derive(Clone)]
struct Far {
    fill: usize,
    /// Three blocks: the one coming in, and the window of the two before it
    input: Vec<f32>,
    coming: usize,
    /// The transforms of the windows, newest at head. One more than the
    /// longest response has partitions: a response taken up in mid-block
    /// still finds what the block before had. Empty if none is this long.
    windows: Vec<Spectrum>,
    head: usize,
    /// Windows that have come in, at most all of them; the rest is silence
    seen: usize,
    /// Pieces done of the newest one's transform
    done: usize,
}

/// One response's output from the far blocks.
#[derive(Clone)]
struct Tail {
    /// The block sounding, and the next
    now: Vec<(f32, f32)>,
    next: Vec<(f32, f32)>,
    /// `now` is finished
    ready: bool,
    /// Which of them is being worked out, and the pieces of it done
    ahead: bool,
    done: usize,
    yr: Vec<f32>,
    yi: Vec<f32>,
}

impl Far {
    fn new(parts: usize) -> Self {
        let on = usize::from(parts > 0);
        Self {
            fill: 0,
            input: vec![0.0; on * 3 * FAR],
            coming: 0,
            windows: vec![(vec![0.0; 2 * FAR], vec![0.0; 2 * FAR]); on * (parts + 1)],
            head: 0,
            seen: 0,
            done: PER_WINDOW + fft_pieces(2 * FAR),
        }
    }

    /// Whether any response reaches this far.
    fn on(&self) -> bool {
        !self.windows.is_empty()
    }

    fn tail(&self) -> Tail {
        let on = usize::from(self.on());
        Tail {
            now: vec![(0.0, 0.0); on * FAR],
            next: vec![(0.0, 0.0); on * FAR],
            ready: false,
            ahead: false,
            done: 0,
            yr: vec![0.0; on * 2 * FAR],
            yi: vec![0.0; on * 2 * FAR],
        }
    }

    /// The newest window is transformed.
    fn heard(&self) -> bool {
        self.done == PER_WINDOW + fft_pieces(2 * FAR)
    }

    /// How many of a response's partitions have anything to say in the next
    /// block (`ahead`) or in this one.
    fn depth(&self, parts: &[Spectrum], ahead: bool) -> usize {
        parts.len().min(self.seen.saturating_sub(usize::from(!ahead)))
    }

    /// The pieces that block comes in.
    fn pieces(&self, parts: &[Spectrum], ahead: bool) -> usize {
        match self.depth(parts, ahead) {
            0 => PER_BLOCK,
            depth => depth * PER_WINDOW + fft_pieces(2 * FAR) + PER_BLOCK,
        }
    }

    /// One more piece of the newest window's transform.
    fn hear(&mut self) {
        let (re, im) = &mut self.windows[self.head];
        if self.done < PER_WINDOW {
            let at = self.done * CHUNK;
            let from = (self.coming + 1 + at / FAR) % 3 * FAR + at % FAR;
            re[at..][..CHUNK].copy_from_slice(&self.input[from..][..CHUNK]);
            im[at..][..CHUNK].fill(0.0);
            work::add(CHUNK);
        } else {
            fft_piece(re, im, false, self.done - PER_WINDOW);
        }
        self.done += 1;
    }

    /// One more piece of a response's output. False if there is none to do,
    /// or it has to wait for the newest window.
    fn answer(&self, parts: &[Spectrum], t: &mut Tail) -> bool {
        let (depth, all) = (self.depth(parts, t.ahead), self.pieces(parts, t.ahead));
        let sums = depth * PER_WINDOW;
        if t.done == all {
            return false;
        } else if t.done < sums {
            // from the oldest window, so that the newest has time
            let p = depth - 1 - t.done / PER_WINDOW;
            if t.ahead && p == 0 && !self.heard() {
                return false;
            }
            let len = self.windows.len();
            let (xr, xi) = &self.windows[(self.head + len - p - usize::from(!t.ahead)) % len];
            let (hr, hi) = &parts[p];
            let k = t.done % PER_WINDOW * CHUNK..(t.done % PER_WINDOW + 1) * CHUNK;
            let (yr, yi) = (&mut t.yr[k.clone()], &mut t.yi[k.clone()]);
            if p == depth - 1 {
                yr.fill(0.0);
                yi.fill(0.0);
            }
            add_product(yr, yi, (&xr[k.clone()], &xi[k.clone()]), (&hr[k.clone()], &hi[k]));
        } else if t.done < all - PER_BLOCK {
            fft_piece(&mut t.yr, &mut t.yi, true, t.done - sums);
        } else {
            let at = (t.done + PER_BLOCK - all) * CHUNK;
            let out = if t.ahead { &mut t.next } else { &mut t.now };
            // (the inverse transform's 1/N; no partition, no sound)
            let scale = if depth == 0 { 0.0 } else { 1.0 / (2 * FAR) as f32 };
            let y = t.yr[FAR + at..].iter().zip(&t.yi[FAR + at..]);
            for (o, (re, im)) in out[at..][..CHUNK].iter_mut().zip(y) {
                *o = (re * scale, im * scale);
            }
            work::add(CHUNK);
        }
        t.done += 1;
        if t.done == all && !t.ahead {
            (t.ready, t.ahead, t.done) = (true, true, 0);
        }
        true
    }

    /// Take a response up: from this block, or from the next if this one is
    /// over before it could be ready.
    fn begin(&self, parts: &[Spectrum], t: &mut Tail) {
        let left = (FAR - self.fill) / SLICE;
        let late = left * CATCH_UP < self.pieces(parts, false);
        (t.ready, t.ahead, t.done) = (!self.on(), late, 0);
    }

    /// This block's output is wanted now, finished or not.
    fn finish(&self, parts: &[Spectrum], t: &mut Tail) {
        if t.ahead && !t.ready {
            (t.ahead, t.done) = (false, 0);
        }
        while !t.ready {
            self.answer(parts, t);
        }
    }

    /// One sample in, and the work that falls due with it.
    fn process(&mut self, x: f32, irs: &[Ir], voices: &mut [Voice]) {
        self.input[self.coming * FAR + self.fill] = x;
        self.fill += 1;
        if self.fill == FAR {
            self.turn(irs, voices);
        }
        if self.fill % SLICE == 0 {
            self.slice(irs, voices);
        }
    }

    /// A block has ended: what was next sounds now, and the block that came
    /// in completes a window.
    fn turn(&mut self, irs: &[Ir], voices: &mut [Voice]) {
        debug_assert!(self.heard(), "a far window is lost: {} pieces of it done", self.done);
        for v in voices.iter_mut() {
            let (Some(i), t) = (v.index, &mut v.tail) else { continue };
            std::mem::swap(&mut t.now, &mut t.next);
            let finished = t.ahead && t.done == self.pieces(&irs[i].far, true);
            if finished || !t.ahead {
                t.done = 0;
            }
            // Begun but not finished, it goes on as this block's
            (t.ready, t.ahead) = (finished, finished);
        }
        self.fill = 0;
        self.coming = (self.coming + 1) % 3;
        self.head = (self.head + 1) % self.windows.len();
        self.seen = (self.seen + 1).min(self.windows.len());
        self.done = 0;
        for v in voices.iter_mut().filter(|v| v.sounds) {
            if let Some(i) = v.index {
                self.finish(&irs[i].far, &mut v.tail);
            }
        }
    }

    /// This slice's share: a piece of the newest window, and of every
    /// response so much that it is done in time. Those the morph has only
    /// just come near share CATCH_UP pieces, and so much at most goes to
    /// one that is not heard yet.
    fn slice(&mut self, irs: &[Ir], voices: &mut [Voice]) {
        if !self.heard() {
            self.hear();
        }
        let left = (FAR - self.fill) / SLICE;
        let mut spare = CATCH_UP;
        for v in voices {
            let Some(i) = v.index else { continue };
            let (parts, t) = (&irs[i].far, &mut v.tail);
            let late = !t.ready;
            let due = (self.pieces(parts, true) - if late { 0 } else { t.done }).div_ceil(left);
            let share = match (late, v.sounds) {
                (true, _) => spare,
                (false, true) => due,
                (false, false) => due.min(CATCH_UP),
            };
            let did = (0..share).take_while(|_| self.answer(parts, t)).count();
            if late {
                spare -= did;
            }
        }
    }
}

/// A response at hand, with each tier's output block (kept up only while it
/// sounds) and its far output (kept up all along).
#[derive(Clone)]
struct Voice {
    index: Option<usize>,
    sounds: bool,
    outs: Vec<Vec<(f32, f32)>>,
    tail: Tail,
}

/// A mono-in, stereo-out convolver with no latency, over one shared
/// input history, playing one or two neighbours of its responses and able to
/// start any at any sample.
#[derive(Clone)]
struct Convolver {
    hist: Vec<f32>,
    hpos: usize,
    tiers: Vec<Tier>,
    far: Far,
    irs: Arc<Vec<Ir>>,
    /// Response i is at hand in place i modulo their number
    voices: Vec<Voice>,
    /// The first of the responses sounding, and how many they are
    playing: (usize, usize),
}

impl Convolver {
    fn new(irs: Vec<Ir>) -> Self {
        let longest = |parts: &dyn Fn(&Ir) -> usize| irs.iter().map(parts).max().unwrap_or(0);
        let tiers = TIERS.iter().enumerate();
        let tiers = tiers.map(|(t, &(b, _))| Tier::new(b, longest(&|ir| ir.tiers[t].len()))).collect();
        let far = Far::new(longest(&|ir| ir.far.len()));
        let voice = Voice {
            index: None,
            sounds: false,
            outs: TIERS.iter().map(|&(b, _)| vec![(0.0, 0.0); b]).collect(),
            tail: far.tail(),
        };
        Self {
            hist: vec![0.0; DIRECT],
            hpos: 0,
            tiers,
            far,
            voices: vec![voice; irs.len().min(AT_HAND)],
            irs: Arc::new(irs),
            playing: (0, 0),
        }
    }

    /// Play exactly these responses, `n` (one or two) from `first` on. One
    /// newly played gets this block's output from the shared history, so it
    /// rings with everything already played in, as if it had been playing
    /// all along. Its neighbours come to hand, to be ready when they are
    /// wanted.
    fn play(&mut self, first: usize, n: usize) {
        self.playing = (first, n);
        let places = self.voices.len();
        let at_hand = first.saturating_sub(1)..(first + n + 1).min(self.irs.len());
        for v in &mut self.voices {
            if v.index.is_some_and(|i| !at_hand.contains(&i)) {
                (v.index, v.sounds) = (None, false);
            }
        }
        for i in at_hand {
            let (ir, v) = (&self.irs[i], &mut self.voices[i % places]);
            if v.index.is_none() {
                v.index = Some(i);
                self.far.begin(&ir.far, &mut v.tail);
            }
            let sounds = (first..first + n).contains(&i);
            if sounds && !v.sounds {
                for ((tier, parts), out) in self.tiers.iter_mut().zip(&ir.tiers).zip(&mut v.outs) {
                    tier.block(parts, out);
                }
                self.far.finish(&ir.far, &mut v.tail);
            }
            v.sounds = sounds;
        }
    }

    /// One sample in; each playing response's (left, right) through `each`.
    fn process(&mut self, x: f32, mut each: impl FnMut(usize, (f32, f32))) {
        self.hist[self.hpos] = x;
        for tier in self.tiers.iter_mut() {
            tier.inb[tier.b + tier.fill] = x;
        }
        let (first, n) = self.playing;
        for i in first..first + n {
            let (ir, v) = (&self.irs[i], &self.voices[i % self.voices.len()]);
            let (mut l, mut r) = (0.0f32, 0.0f32);
            for (k, &(hl, hr)) in ir.direct.iter().enumerate() {
                let s = self.hist[(self.hpos + DIRECT - k) % DIRECT];
                l += hl * s;
                r += hr * s;
            }
            for (tier, out) in self.tiers.iter().zip(&v.outs) {
                let (a, b) = out[tier.fill];
                l += a;
                r += b;
            }
            if self.far.on() {
                let (a, b) = v.tail.now[self.far.fill];
                l += a;
                r += b;
            }
            each(i, (l, r));
        }
        self.hpos = (self.hpos + 1) % DIRECT;
        for (t, tier) in self.tiers.iter_mut().enumerate() {
            tier.fill += 1;
            if tier.fill == tier.b {
                tier.fill = 0;
                tier.push();
                for v in self.voices.iter_mut().filter(|v| v.sounds) {
                    if let Some(i) = v.index {
                        tier.block(&self.irs[i].tiers[t], &mut v.outs[t]);
                    }
                }
            }
        }
        if self.far.on() {
            self.far.process(x, &self.irs, &mut self.voices);
        }
    }
}

/// The body insert on a strip or the bus: one body, or a morph between two.
#[derive(Clone)]
pub struct Body {
    conv: Convolver,
    morphs: bool,
    mix: f32,
    mix_now: f32,
    morph: f32,
    /// (in single precision the glide would stop 7e-5 short of 1, and two
    /// bodies would play on where one is meant)
    morph_now: f64,
    k: f32,
    fresh: bool,
}

impl Body {
    pub fn new(sample_rate: f32, a: BodyKind, b: Option<BodyKind>) -> Self {
        Self::from_specs(sample_rate, a.spec(), b.map(BodyKind::spec))
    }

    /// Every body the morph passes through is generated here, side by
    /// side on as many threads, so nothing is built mid-song.
    pub fn from_specs(sample_rate: f32, a: BodySpec, b: Option<BodySpec>) -> Self {
        let specs: Vec<BodySpec> = match &b {
            Some(b) => (0..=MORPH_STEPS)
                .map(|i| BodySpec::between(&a, b, i as f32 / MORPH_STEPS as f32))
                .collect(),
            None => vec![a.clone()],
        };
        let seed = rng::seed(0xb0d1);
        let irs: Vec<Ir> = std::thread::scope(|scope| {
            let jobs: Vec<_> = specs
                .iter()
                .map(|spec| {
                    scope.spawn(move || {
                        let (l, r) = spec.impulse_response(sample_rate, seed);
                        Ir::new(&l, &r)
                    })
                })
                .collect();
            jobs.into_iter().map(|j| j.join().expect("a body generates")).collect()
        });
        let mut conv = Convolver::new(irs);
        conv.play(0, 1);
        Self {
            conv,
            morphs: b.is_some(),
            mix: 1.0,
            mix_now: 1.0,
            morph: 0.0,
            morph_now: 0.0,
            k: crate::smoothing::approach(0.05, sample_rate),
            fresh: true,
        }
    }

    /// Bodies playing side by side would all work out their 2048-sample
    /// blocks in the same 64 samples. Each of 32 places has its own, the
    /// first few far apart. A body's clock starts with its track's first
    /// note, so this parts tracks that begin together. For before the
    /// first sample.
    pub fn sit(&mut self, place: usize) {
        if self.fresh {
            let places = TIERS[1].0 / SLICE;
            let turn = (place % places).reverse_bits() >> (usize::BITS - places.ilog2());
            self.conv.tiers[1].fill = turn * SLICE;
        }
    }

    pub fn set_mix(&mut self, v: f32) {
        self.mix = v.clamp(0.0, 1.0);
        if self.fresh {
            self.mix_now = self.mix;
        }
    }

    pub fn set_morph(&mut self, v: f32) {
        self.morph = v.clamp(0.0, 1.0);
        if self.fresh {
            self.morph_now = self.morph as f64;
        }
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.fresh = false;
        self.mix_now += (self.mix - self.mix_now) * self.k;
        let (lo, frac) = if self.morphs {
            let to = self.morph as f64;
            self.morph_now += (to - self.morph_now) * self.k as f64;
            if (to - self.morph_now).abs() < 1e-9 {
                self.morph_now = to;
            }
            let s = self.morph_now * MORPH_STEPS as f64;
            let lo = (s.floor() as usize).min(MORPH_STEPS - 1);
            (lo, (s - lo as f64).clamp(0.0, 1.0) as f32)
        } else {
            (0, 0.0)
        };
        // the one or two bodies the morph stands between
        let (first, n) = if frac <= 0.0 {
            (lo, 1)
        } else if frac >= 1.0 {
            (lo + 1, 1)
        } else {
            (lo, 2)
        };
        if self.conv.playing != (first, n) {
            self.conv.play(first, n);
        }
        let x = 0.5 * (l + r);
        let (mut wl, mut wr) = (0.0f32, 0.0f32);
        self.conv.process(x, |i, (a, b)| {
            // the neighbours are nearly the same body, so they add in
            // amplitude: a linear crossfade
            let g = if n == 1 {
                1.0
            } else if i == lo {
                1.0 - frac
            } else {
                frac
            };
            wl += a * g;
            wr += b * g;
        });
        let m = self.mix_now;
        (l * (1.0 - m) + wl * m, r * (1.0 - m) + wr * m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn run(c: &mut Convolver, x: f32) -> (f32, f32) {
        let mut y = (0.0, 0.0);
        c.process(x, |_, s| y = s);
        y
    }

    /// A delta impulse response convolves to identity, and a delta
    /// anywhere in the response (the direct taps, each block tier, the far
    /// blocks, their seams) delays by exactly its position; a random
    /// response matches the textbook sum sample for sample; and a response
    /// started midway rings with what was played before it started.
    #[test]
    fn a_delta_convolves_to_identity_and_any_response_matches_direct() {
        let x: Vec<f32> = (0..90000).map(|n| ((n * 7919) % 1013) as f32 / 506.0 - 1.0).collect();
        for at in [0usize, 63, 64, 2047, 2048, 16383, 16384, 30000, 32767, 32768, 49151, 49152, 69999] {
            let mut h = vec![0.0f32; 70000];
            h[at] = 1.0;
            let mut c = Convolver::new(vec![Ir::new(&h, &h)]);
            c.play(0, 1);
            for (n, &v) in x.iter().enumerate() {
                let y = run(&mut c, v);
                let want = if n >= at { x[n - at] } else { 0.0 };
                assert!(
                    (y.0 - want).abs() < 1e-5 && (y.1 - want).abs() < 1e-5,
                    "a delta at {at}: sample {n} is {y:?}, want {want}"
                );
            }
        }
        let mut s = 99u32;
        let hl: Vec<f32> = (0..60000).map(|_| rng::bipolar(&mut s) * 0.02).collect();
        let hr: Vec<f32> = (0..60000).map(|_| rng::bipolar(&mut s) * 0.02).collect();
        let direct = |n: usize| {
            let (mut l, mut r) = (0.0f64, 0.0f64);
            for k in 0..=n.min(59999) {
                l += hl[k] as f64 * x[n - k] as f64;
                r += hr[k] as f64 * x[n - k] as f64;
            }
            (l as f32, r as f32)
        };
        // response 1 plays from the start; response 0 (silence) until
        // sample 19001, then response 1 takes over mid-block
        let silent = vec![0.0f32; 10];
        let mut c = Convolver::new(vec![Ir::new(&silent, &silent), Ir::new(&hl, &hr)]);
        c.play(1, 1);
        let mut late = c.clone();
        late.play(0, 1);
        let (mut worst, mut loudest) = (0.0f32, 0.0f32);
        for n in 0..90000 {
            if n == 19001 {
                late.play(1, 1);
            }
            let (y, z) = (run(&mut c, x[n]), run(&mut late, x[n]));
            if n % 97 == 0 || (19001..19100).contains(&n) {
                let (l, r) = direct(n);
                loudest = loudest.max(l.abs()).max(r.abs());
                worst = worst.max((y.0 - l).abs()).max((y.1 - r).abs());
                if n >= 19001 {
                    worst = worst.max((z.0 - l).abs()).max((z.1 - r).abs());
                }
            }
        }
        let db = 20.0 * (worst / loudest).log10();
        println!("partitioned against direct: {worst:.2e} at worst, {db:.1} dB under the peak");
        assert!(worst < 1e-4, "partitioned against direct: {worst}");
    }

    /// The longest body there is, struck by a click as loud as a track can
    /// be, answers with its own response; and full-scale noise in it is the
    /// textbook sum. Both to 120 dB under the loudest sample.
    #[test]
    fn a_click_in_the_cathedral_is_the_cathedral() {
        let spec = BodyKind::Cathedral.spec();
        let (h, _) = spec.impulse_response(SR, rng::seed(0xb0d1));
        let mut s = 21u32;
        let long = h.len() + 2 * SR as usize;
        let click = (0..long).map(|n| if n == 777 { 1.0 } else { 0.0 }).collect::<Vec<f32>>();
        let noise = (0..long).map(|_| rng::bipolar(&mut s)).collect::<Vec<f32>>();
        for (name, x, every) in [("click", click, 1), ("noise", noise, 4001)] {
            let mut body = Body::from_specs(SR, spec.clone(), None);
            let y: Vec<f32> = x.iter().map(|&x| body.process(x, x).0).collect();
            let hits: Vec<(usize, f64)> = (0..long).filter(|&n| x[n] != 0.0).map(|n| (n, x[n] as f64)).collect();
            let (mut worst, mut squares, mut count) = (0.0f64, 0.0f64, 0);
            for n in (0..long).step_by(every) {
                let near = hits.partition_point(|hit| hit.0 + h.len() <= n)..hits.partition_point(|hit| hit.0 <= n);
                let want: f64 = hits[near].iter().map(|&(at, v)| v * h[n - at] as f64).sum();
                let off = y[n] as f64 - want;
                (worst, squares, count) = (worst.max(off.abs()), squares + off * off, count + 1);
            }
            let loudest = y.iter().fold(0.0f32, |m, v| m.max(v.abs())) as f64;
            let db = |v: f64| 20.0 * v.log10();
            let (peak, rms, under) = (db(worst), db((squares / count as f64).sqrt()), db(worst / loudest));
            println!("most off, {name}: {peak:.1} dB full scale (rms {rms:.1}), {under:.1} dB from the loudest sample");
            assert!(under < -120.0, "{name}: {under:.1} dB");
        }
    }

    /// A response taken up at any moment, in passing or in a leap, sounds to
    /// the bit as if it had been playing all along: whether it was ready at
    /// hand, half worked out, or not begun.
    #[test]
    fn whoever_is_late_for_the_cathedral_hears_the_same_sermon() {
        let mut s = 5u32;
        let lengths = [70_000, 40_000, 90_000, 33_000, 20_000, 60_000, 52_000];
        let irs = lengths.map(|len| {
            let mut noise = || (0..len).map(|_| rng::bipolar(&mut s) * 0.02).collect::<Vec<f32>>();
            Ir::new(&noise(), &noise())
        });
        let mut late = Convolver::new(irs.into());
        let mut seated: Vec<Convolver> = vec![late.clone(); lengths.len()];
        seated.iter_mut().enumerate().for_each(|(i, c)| c.play(i, 1));
        late.play(0, 1);
        let (mut change, mut found_ready, mut found_not) = (0, 0, 0);
        let last = lengths.len() - 1;
        for n in 0..240_000 {
            if n == change {
                let draw = rng::next_u32(&mut s) as usize;
                let first = match draw % 4 {
                    0 => draw / 7 % last,
                    1 => late.playing.0.saturating_sub(1),
                    _ => (late.playing.0 + 1).min(last - 1),
                };
                let count = 1 + draw / 64 % 2;
                for i in first..first + count {
                    let v = &late.voices[i % AT_HAND];
                    match v.index == Some(i) && v.tail.ready {
                        true if !v.sounds => found_ready += 1,
                        true => {}
                        false => found_not += 1,
                    }
                }
                late.play(first, count);
                change += [1, 65, 700, 2_500, 6_000, 17_000][draw / 256 % 6];
            }
            let x = rng::bipolar(&mut s);
            let want: Vec<(f32, f32)> = seated.iter_mut().map(|c| run(c, x)).collect();
            let mut heard = 0;
            late.process(x, |i, y| {
                heard += 1;
                let same = y.0.to_bits() == want[i].0.to_bits() && y.1.to_bits() == want[i].1.to_bits();
                assert!(same, "sample {n}, response {i}: {y:?}, all along {:?}", want[i]);
            });
            assert_eq!(heard, late.playing.1);
        }
        println!("{found_ready} taken up ready, {found_not} not");
        assert!(found_ready > 5 && found_not > 5, "{found_ready} ready, {found_not} not: a dull walk");
    }

    /// The longest response at the highest rate a host has asked for: the
    /// far blocks are finished before they are wanted, and evenly.
    #[test]
    fn the_longest_sermon_ends_in_time() {
        let parts = ((MAX_IR_S * 384_000.0) as usize - 2 * FAR).div_ceil(FAR);
        // (silence takes as long as anything)
        let irs = (0..AT_HAND).map(|_| Ir {
            direct: vec![(0.0, 0.0); DIRECT],
            tiers: vec![Vec::new(); TIERS.len()],
            far: (0..parts).map(|_| (vec![0.0; 2 * FAR], vec![0.0; 2 * FAR])).collect(),
        });
        let mut c = Convolver::new(irs.collect());
        // as if it had been going for a long time
        c.far.seen = c.far.windows.len();
        c.play(1, 2);
        let mut most = [0usize; 3];
        for (block, most) in most.iter_mut().enumerate() {
            for slice in 1..=FAR / SLICE {
                let before = work::done();
                for n in 1..=SLICE {
                    if (slice, n) == (FAR / SLICE, SLICE) {
                        // its last sample: the next block is there, only the
                        // two that were late to come may need this one too
                        for (i, v) in c.voices.iter().enumerate().filter(|v| v.1.sounds || block > 0) {
                            let all = c.far.pieces(&c.irs[i].far, true);
                            let done = v.tail.done;
                            assert!(v.tail.ready && done == all, "block {block}, body {i}: {done} of {all}");
                        }
                    }
                    run(&mut c, 0.0);
                }
                *most = (work::done() - before).max(*most);
            }
        }
        println!("most {most:?} in three blocks of {parts} partitions");
        // one piece of the window, five for each body, and the other tiers' own
        assert!(most[2] < 21 * CHUNK + 40_000, "{most:?}");
    }

    /// No 64 samples carry the cathedral alone: a track morphing into it, as
    /// fast as songs/bodies.song does, never has more to work out in them
    /// than the 2048-sample blocks, a body arriving and the slices of the
    /// far blocks come to together. (With the far blocks in one piece it was
    /// 2.5 million, all in one sample.)
    #[test]
    fn many_hands_carry_the_cathedral() {
        let mut body = Body::new(SR, BodyKind::Room, Some(BodyKind::Cathedral));
        let (mut s, mut most, mut sum, mut loud) = (3u32, (0, 0.0), 0, 0.0f32);
        let blocks = 5 * 48_000 / 64;
        for block in 0..blocks {
            let seconds = block as f32 * 64.0 / SR;
            body.set_morph((seconds - 0.5) / 2.2);
            let before = work::done();
            for _ in 0..64 {
                let x = rng::bipolar(&mut s);
                loud = loud.max(body.process(x, x).0.abs());
            }
            let did = work::done() - before;
            sum += did;
            if did > most.0 {
                most = (did, seconds);
            }
        }
        println!("most {} at {:.3} s, {} on average", most.0, most.1, sum / blocks);
        assert!(loud > 0.1, "a silent cathedral");
        assert!(most.0 < 460_000, "{} in the 64 samples at {:.3} s", most.0, most.1);
    }

    /// Four bodies side by side take turns with their longer blocks: none
    /// of them sounds different for it, and the most there is to do in 64
    /// samples is under half of what it is when they all sit in one place.
    #[test]
    fn a_choir_breathes_in_turns() {
        let choir = |places: [usize; 4]| {
            let mut bodies = places.map(|place| {
                let mut body = Body::new(SR, BodyKind::Metal, None);
                body.sit(place);
                body
            });
            let (mut s, mut most, mut sound) = (11u32, 0usize, Vec::new());
            for _ in 0..600 {
                let before = work::done();
                for _ in 0..64 {
                    let x = rng::bipolar(&mut s);
                    sound.push(bodies.each_mut().map(|b| b.process(x, x).0));
                }
                most = most.max(work::done() - before);
            }
            (most, sound)
        };
        let ((together, one), (in_turns, other)) = (choir([0; 4]), choir([0, 1, 2, 3]));
        println!("most {together} together, {in_turns} in turns");
        assert!(in_turns * 2 < together, "{in_turns} in turns, {together} together");
        let apart = one.iter().flatten().zip(other.iter().flatten());
        let apart = apart.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(apart < 1e-5, "a place changes the sound by {apart}");
    }

    /// The decay of a response: Schroeder's backward integral, the slope
    /// from -5 to -25 dB, extrapolated to 60.
    fn t60(h: &[f32]) -> f32 {
        let mut e: Vec<f64> = h.iter().map(|v| (v * v) as f64).collect();
        for i in (0..e.len() - 1).rev() {
            e[i] += e[i + 1];
        }
        let total = e[0];
        let db = |i: usize| 10.0 * (e[i] / total).log10();
        let a = (0..e.len()).find(|&i| db(i) < -5.0).unwrap();
        let b = (0..e.len()).find(|&i| db(i) < -25.0).unwrap();
        3.0 * (b - a) as f32 / SR
    }

    /// An octave band of a response (a constant-peak band-pass, Q 1.41).
    fn octave(h: &[f32], f: f32) -> Vec<f32> {
        let w = std::f32::consts::TAU * f / SR;
        let alpha = w.sin() / (2.0 * 1.41);
        let a0 = 1.0 + alpha;
        let (b0, b2, a1, a2) = (alpha / a0, -alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        h.iter()
            .map(|&x| {
                let y = b0 * x + b2 * x2 - a1 * y1 - a2 * y2;
                (x2, x1, y2, y1) = (x1, x, y1, y);
                y
            })
            .collect()
    }

    /// A cathedral decays at its middle T60 in the 1 kHz octave and faster
    /// at 8 kHz, a room at its own; both keep unit energy; and a glass
    /// rings at a ring's mode ratios (1, 2.83, 5.42, 8.77 over 760 Hz).
    #[test]
    fn bodies_decay_and_ring_as_built() {
        let (cl, cr) = BodyKind::Cathedral.spec().impulse_response(SR, 5);
        let (rl, _) = BodyKind::Room.spec().impulse_response(SR, 5);
        let (c1k, c8k, r1k) = (t60(&octave(&cl, 1000.0)), t60(&octave(&cl, 8000.0)), t60(&octave(&rl, 1000.0)));
        assert!((5.8..7.2).contains(&c1k), "cathedral 1 kHz T60 {c1k:.2} s (built 6.5)");
        assert!((2.8..4.2).contains(&c8k), "cathedral 8 kHz T60 {c8k:.2} s (built 3.5)");
        assert!((0.38..0.52).contains(&r1k), "room 1 kHz T60 {r1k:.2} s (built 0.45)");
        // every body: finite, at unit energy
        for k in [
            BodyKind::Glass,
            BodyKind::Metal,
            BodyKind::Wood,
            BodyKind::Tube,
            BodyKind::Room,
            BodyKind::Hall,
        ] {
            let (l, r) = k.spec().impulse_response(SR, 5);
            let e = 0.5 * l.iter().chain(&r).map(|v| v * v).sum::<f32>();
            assert!((e - 1.0).abs() < 1e-3, "{k:?} energy {e:.4}");
        }
        let e = 0.5 * cl.iter().chain(&cr).map(|v| v * v).sum::<f32>();
        assert!((e - 1.0).abs() < 1e-3, "cathedral energy {e:.4}");
        let (gl, _) = BodyKind::Glass.spec().impulse_response(SR, 5);
        let amp = |f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (n, &v) in gl.iter().enumerate().take(96000) {
                let ph = std::f64::consts::TAU * f as f64 * n as f64 / SR as f64;
                re += v as f64 * ph.cos();
                im += v as f64 * ph.sin();
            }
            (re * re + im * im).sqrt()
        };
        for ratio in [1.0f32, 2.829, 5.423, 8.770] {
            let f = 760.0 * ratio;
            let (on, off) = (amp(f), amp(f * 1.06));
            assert!(on > 10.0 * off, "glass mode at {f:.0} Hz: {on:.3} against {off:.3} beside it");
        }
    }

    /// The morph runs from one body to the other: halfway it decays
    /// between the two, and the insert at morph 0 and morph 1 is each end's
    /// response exactly.
    #[test]
    fn the_morph_carries_one_body_into_the_other() {
        let a = BodyKind::Room.spec();
        let b = BodyKind::Cathedral.spec();
        let seed = rng::seed(0xb0d1);
        let band = |spec: &BodySpec| {
            let (l, _) = spec.impulse_response(SR, seed);
            t60(&octave(&l, 1000.0))
        };
        let (ta, tm, tb) = (band(&a), band(&BodySpec::between(&a, &b, 0.5)), band(&b));
        assert!(ta < tm && tm < tb, "room {ta:.2} < halfway {tm:.2} < cathedral {tb:.2}");
        let click = |m: f32| -> Vec<f32> {
            let mut body = Body::from_specs(SR, a.clone(), Some(b.clone()));
            body.set_morph(m);
            (0..48000).map(|n| body.process(if n == 0 { 1.0 } else { 0.0 }, 0.0).0).collect()
        };
        for m in [0.0, 1.0] {
            let y = click(m);
            let (h, _) = BodySpec::between(&a, &b, m).impulse_response(SR, seed);
            for (n, &v) in y.iter().enumerate() {
                // a click of 1 on the left is 0.5 into the body
                let want = 0.5 * h.get(n).copied().unwrap_or(0.0);
                assert!((v - want).abs() < 1e-5, "morph {m} at {n}: {v} against {want}");
            }
        }
    }

    /// A morph arrives: a moment after the knob has stopped at an end, or on
    /// one of the bodies between, that one plays alone.
    #[test]
    fn the_pilgrim_gets_there() {
        let mut body = Body::new(SR, BodyKind::Glass, Some(BodyKind::Metal));
        for (morph, alone) in [(0.0, 0), (1.0, 16), (0.25, 4), (0.75, 12), (0.0, 0)] {
            body.set_morph(morph);
            for _ in 0..2 * 48_000 {
                body.process(0.1, 0.1);
            }
            assert_eq!(body.conv.playing, (alone, 1), "morph {morph} rests at {}", body.morph_now);
        }
    }

    /// body_mix 0 is a wire.
    #[test]
    fn mix_zero_is_dry() {
        let mut body = Body::new(SR, BodyKind::Metal, None);
        body.set_mix(0.0);
        for n in 0..5000 {
            let v = ((n * 31) % 17) as f32 / 17.0 - 0.5;
            assert_eq!(body.process(v, -v), (v, -v));
        }
    }
}

