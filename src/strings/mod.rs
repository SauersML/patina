// src/strings/mod.rs
//
// Bowed strings, twice:
//
//   violin.rs        one violin, played by itself: every string, the bridge and the
//                    body as physics, each pushing back on the others. Built from
//     string.rs      a string as its modes, in both planes
//     excite.rs      bow, bounce, pizzicato and touches
//     stop.rs        the left hand: slides and vibrato
//     bridge.rs      the bridge
//     body.rs        air, plates and f-holes, and the two microphones
//     bank.rs        all of those joined up
//   section.rs       violins, violas, cellos and basses, one player or many
//   family.rs        who those are and how they are tuned
//   violin_score.rs  what both read
//   metrics.rs       what the tests measure with

pub mod bank;
pub mod body;
pub mod bridge;
pub mod excite;
pub mod family;
#[cfg(test)]
mod metrics;
pub mod section;
pub mod stop;
pub mod string;
pub mod violin;
pub mod violin_score;

use std::f64::consts::PI;

/// Air density, kg/m^3 (Hess 2013).
pub const RHO_AIR: f64 = 1.205;

/// Speed of sound in air, m/s (Hess 2013).
pub const C_AIR: f64 = 343.0;

/// SIMD lane width for deterministic interleaved partial sums.
pub const LANES: usize = 4;

/// Allowed range of Schelleng similarity scaling (`body_size=`).
pub const BODY_SIZE: (f64, f64) = (0.8, 1.3);

/// Two microphones' positions, m, in the body's frame (x from the tail end
/// along the body toward the neck, y across toward the bass side +, z out of
/// the top).
pub type Mics = [[f64; 3]; 2];

/// One string as manufactured (SI units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StringPhys {
    /// Open pitch it is strung for, MIDI note (standard tuning).
    pub note: f32,
    /// Linear mass density, kg/m.
    pub mu: f64,
    /// Load-bearing core diameter (bending and axial stiffness), m.
    pub d_core: f64,
    /// Young's modulus of the core, Pa.
    pub e: f64,
    /// Woodhouse 2012 eq. 4 loss model: frequency-independent internal friction.
    pub eta_f: f64,
    /// Air-damping term, 1/s (loss factor is `eta_a / omega`).
    pub eta_a: f64,
    /// Bending loss factor (applies to the `EI` share of restoring force).
    pub eta_b: f64,
}

impl StringPhys {
    /// Bending stiffness `E * I` of the core, N m^2.
    #[inline]
    pub fn ei(&self) -> f64 {
        self.e * PI * self.d_core.powi(4) / 64.0
    }

    /// Axial stiffness `E * A` of the core, N (Kirchhoff-Carrier tension modulation).
    #[inline]
    pub fn ea(&self) -> f64 {
        self.e * PI * self.d_core * self.d_core / 4.0
    }
}

/// Core diameter whose bending stiffness is `ei` at Young's modulus `e`
/// (`I = pi d^4 / 64`).
#[inline]
pub fn core_for_ei(ei: f64, e: f64) -> f64 {
    (64.0 * ei / (PI * e)).powf(0.25)
}

/// Per-note / per-track deterministic humanization seed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HumanSeed {
    /// Track identity (FNV-1a hash of track name; 0 outside a song).
    pub track: u64,
}

impl HumanSeed {
    /// A song track's seed: FNV-1a of its name.
    pub fn for_track(name: &str) -> Self {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in name.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        HumanSeed { track: h }
    }

    /// Mix an extra 64-bit key into a hash (splitmix64 finalizer).
    #[inline]
    pub fn mix(mut h: u64, x: u64) -> u64 {
        h ^= x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^ (h >> 31)
    }
}

/// Convert a MIDI note number to Hz (A4 = 69 = 440 Hz).
#[inline]
pub fn midi_to_hz(midi: f64) -> f64 {
    440.0 * ((midi - 69.0) / 12.0).exp2()
}

/// Tension `T` (N) that places the first partial of a stiff string at `f1` Hz.
#[inline]
pub fn solve_tension(mu: f64, ei: f64, l: f64, f1: f64) -> f64 {
    4.0 * l * l * mu * f1 * f1 - PI * PI * ei / (l * l)
}

/// Cubic Hermite smoothstep on `[0, 1]`.
#[inline]
pub fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Each row's four SIMD lanes added pairwise: `(l0 + l1) + (l2 + l3)`.
#[inline(always)]
pub fn pairwise<const N: usize>(acc: &[[f64; LANES]; N]) -> [f64; N] {
    let mut r = [0.0; N];
    for i in 0..N {
        r[i] = (acc[i][0] + acc[i][1]) + (acc[i][2] + acc[i][3]);
    }
    r
}

/// Single 4-lane pairwise sum.
#[inline(always)]
pub fn pairwise4(acc: &[f64; LANES]) -> f64 {
    (acc[0] + acc[1]) + (acc[2] + acc[3])
}

/// `sum w * (a - b)` in deterministic 4-lane interleaved order.
#[inline(always)]
pub fn dot_diff(w: &[f64], a: &[f64], b: &[f64]) -> f64 {
    let k = w.len();
    let (a, b) = (&a[..k], &b[..k]);
    let mut s = [0.0f64; LANES];
    let whole = k - k % LANES;
    for ((w4, a4), b4) in w[..whole]
        .chunks_exact(LANES)
        .zip(a.chunks_exact(LANES))
        .zip(b.chunks_exact(LANES))
    {
        for l in 0..LANES {
            s[l] += w4[l] * (a4[l] - b4[l]);
        }
    }
    let mut r = pairwise4(&s);
    for i in whole..k {
        r += w[i] * (a[i] - b[i]);
    }
    r
}

/// `x.clamp(-lim, lim)` for `lim > 0` without `f64::clamp`'s ordering assert,
/// so inner loops vectorize cleanly.
#[inline(always)]
pub fn clamp_sym(x: f64, lim: f64) -> f64 {
    let x = if x < -lim { -lim } else { x };
    if x > lim { lim } else { x }
}

/// Standard Thomastik Dominant 135 medium violin string set (`L0 = 328 mm`,
/// `0 = E5 .. 3 = G3`, RFC §4.1: Pickering 1991, Woodhouse 2005/2014).
pub fn violin_dominant_strings() -> [StringPhys; 4] {
    const E_STEEL: f64 = 2.0e11;
    const E_SYNTH: f64 = 4.5e9;
    [
        // 0: E5 (659.25 Hz), plain steel, T = 76.0 N, mu = 0.406 g/m, EI = 44.8e-6 N m^2
        StringPhys {
            note: 76.0,
            mu: 0.406e-3,
            d_core: core_for_ei(44.8e-6, E_STEEL),
            e: E_STEEL,
            eta_f: 6.0e-5,
            eta_a: 1.0,
            eta_b: 0.5e-2,
        },
        // 1: A4 (440.00 Hz), synthetic/Al, T = 54.0 N, mu = 0.648 g/m, EI = 4.5e-6 N m^2
        StringPhys {
            note: 69.0,
            mu: 0.648e-3,
            d_core: core_for_ei(4.5e-6, E_SYNTH),
            e: E_SYNTH,
            eta_f: 1.5e-4,
            eta_a: 1.1,
            eta_b: 1.8e-2,
        },
        // 2: D4 (293.66 Hz), synthetic/Al, T = 48.0 N, mu = 1.294 g/m, EI = 7.5e-6 N m^2
        StringPhys {
            note: 62.0,
            mu: 1.294e-3,
            d_core: core_for_ei(7.5e-6, E_SYNTH),
            e: E_SYNTH,
            eta_f: 1.8e-4,
            eta_a: 1.2,
            eta_b: 2.0e-2,
        },
        // 3: G3 (196.00 Hz), synthetic/Ag, T = 46.0 N, mu = 2.783 g/m, EI = 11.5e-6 N m^2
        StringPhys {
            note: 55.0,
            mu: 2.783e-3,
            d_core: core_for_ei(11.5e-6, E_SYNTH),
            e: E_SYNTH,
            eta_f: 2.0e-4,
            eta_a: 1.2,
            eta_b: 2.2e-2,
        },
    ]
}
