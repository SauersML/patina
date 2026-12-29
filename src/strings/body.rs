// src/strings/body.rs
//
// The violin's body, and the two microphones before it.
//   - Air, top and back as three pistons on the cavity's spring, solved so that they
//     land on the published A0, B1- and B1+; and the corpus mode CBR beside them.
//   - The published plate modes above those, then drawn ones up to 12 kHz.
//   - Each mode sounds from its own cells of the top, as strongly as an orthotropic
//     plate in a finite box does (Maidanik 1962, Fahy); the back and the f-holes sound
//     from where they are. A bigger body is the same one in every length (Schelleng).
//   - A microphone hears every one of those places late by its distance.

use super::violin::VIOLIN_STRINGS;
use super::{Mics, BODY_SIZE, C_AIR, LANES, RHO_AIR};
use crate::lanes::SparseSums;
use crate::rng::Rng;
use std::f64::consts::PI;

/// Strings over the bridge, 0 the treble one.
const N: usize = VIOLIN_STRINGS;

/// Maximum microphone-to-body path length, m (sets delay-line ring length).
const MAX_MIC_M: f64 = 3.0;

/// Upper frequency ceiling for the drawn modes, Hz.
const TOP_HZ: f64 = 12_000.0;

/// The places that sound before the top's cells do: top, back, the two f-holes.
const FIXED: usize = 4;

/// String `s`'s place across the bridge, -1 (treble) to +1 (bass).
fn saddle(s: usize) -> f64 {
    let half = 0.5 * (N - 1) as f64;
    (s as f64 - half) / half
}

/// How a mode carries the bridge: as the low ones do, or tilted by some amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Even,
    Tilted,
}

/// One mode of the body.
#[derive(Clone, Debug)]
struct BodyMode {
    hz: f64,
    q: f64,
    /// Effective modal mass at unit participation, kg.
    mass: f64,
    /// Vertical participation at each string's saddle, a line across the bridge.
    phi: [f64; N],
    /// What it sounds from: (source, volume per unit q).
    src: Vec<(usize, f64)>,
}

/// Spatial geometry of the resonating body, m.
#[derive(Clone, Copy, Debug)]
pub struct BodyGeometry {
    pub bridge: [f64; 3],
    pub top: [f64; 3],
    pub back: [f64; 3],
    /// The f-holes: each sounds with half of the air between them.
    pub holes: [[f64; 3]; 2],
    pub hole_r: f64,
    /// Lower and upper bout outline circles `(x_center, radius)`.
    pub bouts: [(f64, f64); 2],
}

impl BodyGeometry {
    /// Scale the body about the bridge by `s` (Schelleng similarity scaling).
    pub fn scaled(&self, s: f64) -> Self {
        if s == 1.0 {
            return *self;
        }
        let b = self.bridge;
        let p = |v: [f64; 3]| std::array::from_fn(|i| b[i] + (v[i] - b[i]) * s);
        BodyGeometry {
            bridge: b,
            top: p(self.top),
            back: p(self.back),
            holes: self.holes.map(p),
            hole_r: self.hole_r * s,
            bouts: self.bouts.map(|(x, r)| (b[0] + (x - b[0]) * s, r * s)),
        }
    }

    /// Everywhere it sounds from: the `FIXED` places, then the top's cells, 4.7 cm wide.
    pub fn sources(&self) -> Vec<[f64; 3]> {
        let mut v = vec![self.top, self.back, self.holes[0], self.holes[1]];
        let r_max = self.bouts[0].1.max(self.bouts[1].1);
        let step = 0.45 * r_max;
        let margin = 0.5 * step;
        let mut x = self.bouts[0].0 - self.bouts[0].1 + margin;
        while x < self.bouts[1].0 + self.bouts[1].1 {
            let mut y = -r_max + margin;
            while y <= r_max - margin + 1e-9 {
                let inside = self.bouts.iter().any(|&(bx, r)| (x - bx).hypot(y) < r);
                if inside && self.holes.iter().all(|h| (x - h[0]).hypot(y - h[1]) > self.hole_r) {
                    v.push([x, y, 0.0]);
                }
                y += step;
            }
            x += step;
        }
        v
    }

    /// Default stereo microphone pair: 1 m from the bridge, ±30 degrees off the top normal.
    fn default_mics(&self) -> Mics {
        let b = self.bridge;
        [[b[0], b[1] - 0.5, b[2] + 0.866], [b[0], b[1] + 0.5, b[2] + 0.866]]
    }
}

/// Coupled three-piston (top / back / cavity air) low-mode inputs (SI units).
#[derive(Clone, Copy, Debug)]
pub struct LowModel {
    /// Where the coupled three shall land, A0, B1- and B1+, Hz.
    pub target: [f64; 3],
    /// Quality factors for the three coupled modes.
    pub q: [f64; 3],
    /// Top piston mass in vacuo, kg.
    pub m_top: f64,
    /// Back piston mass in vacuo, kg.
    pub m_back: f64,
    /// Back effective area as a fraction of top effective area.
    pub back_area: f64,
    /// Both f-holes' area, m^2.
    pub a_hole: f64,
    /// Cavity air volume, m^3.
    pub vol: f64,
    /// Rigid-wall cavity Helmholtz frequency, Hz.
    pub f_helm: f64,
}

/// The corpus mode CBR: one side of the body up, the other down.
#[derive(Clone, Copy, Debug)]
pub struct Cbr {
    pub hz: f64,
    pub q: f64,
    /// Target driving-point admittance peak, dB re 1 m/s/N.
    pub peak_db: f64,
    /// How much of the top's area each way it moves (a weak radiator).
    pub rad_scale: f64,
}

/// Orthotropic top-plate radiation parameters (RFC §1.2).
#[derive(Clone, Copy, Debug)]
pub struct PlateRadiationSpec {
    /// Soundboard area `A_p` at `body_size = 1.0`, m^2.
    pub plate_area: f64,
    /// Soundboard perimeter `P_p` at `body_size = 1.0`, m.
    pub plate_perim: f64,
    /// High-frequency localized braced-top mass `M_top` at `body_size = 1.0`, kg.
    pub m_top: f64,
    /// Low-frequency coupled whole-body structural mass `M_struct` at `body_size = 1.0`, kg.
    pub m_struct: f64,
    /// Bending-wave localization crossover frequency `f_loc` at `body_size = 1.0`, Hz.
    pub f_loc: f64,
    /// Along-grain (longitudinal) acoustic coincidence frequency `f_{c,L}` at `body_size = 1.0`, Hz.
    pub coinc_hz: f64,
    /// Cross-grain / along-grain stiffness ratio `D_T / D_L` (spruce ~ `1.0 / 12.0`).
    pub orthotropy_ratio: f64,
    /// Compact lower-bout breathing bell radius as a fraction of lower-bout radius (~`0.55`).
    pub t11_bout_frac: f64,
}

/// Everything an [`AcousticBody`] is built from.
#[derive(Clone, Debug)]
pub struct BodySpec {
    pub geo: BodyGeometry,
    pub low: LowModel,
    pub cbr: Cbr,
    /// Published higher modes: `(hz, q, shape, (m_y, n_x))`.
    pub published: Vec<(f64, f64, Shape, (u8, u8))>,
    /// Above this the modes are drawn, with Rayleigh gaps, Hz.
    pub stat_from_hz: f64,
    /// Statistical mean mode gap below `stat_knee_hz`, Hz.
    pub stat_gap_hz: f64,
    /// Frequency above which statistical mode gap grows, Hz.
    pub stat_knee_hz: f64,
    /// Growth exponent of statistical gap above knee (`0.6`).
    pub stat_gap_growth: f64,
    /// Piecewise log-linear mean bridge conductance `Re(Y)` curve `(hz, dB re 1 m/s/N)`.
    pub mean_conductance: Vec<(f64, f64)>,
    /// Peak vertical driving-point admittance of coupled low modes (bass side), dB re 1 m/s/N.
    pub top_peak_db: f64,
    /// Treble-foot admittance gain relative to bass foot (`0.48`: the soundpost).
    pub soundpost_treble_gain: f64,
    /// Orthotropic plate radiation parameters.
    pub plate: PlateRadiationSpec,
    /// Deterministic PRNG seed for statistical modes and plate shapes.
    pub seed: u32,
    /// How much the player holding it damps it.
    pub body_hold_damp: f64,
}

impl BodySpec {
    /// Stradivarius violin corpus specification (RFC §4.1; Bissinger 2008, Jansson 2004,
    /// Woodhouse 2005): A0 275 Hz, CBR 400 Hz, B1- 460 Hz, B1+ 530 Hz, twin f-holes,
    /// soundpost bass/treble asymmetry `0.48` (`~6.4 dB`).
    pub fn violin_strad() -> Self {
        BodySpec {
            geo: BodyGeometry {
                bridge: [0.160, 0.0, 0.0],
                top: [0.155, 0.0, 0.0],
                back: [0.175, 0.0, -0.031],
                holes: [[0.162, -0.042, 0.0], [0.162, 0.042, 0.0]],
                hole_r: 0.014,
                bouts: [(0.105, 0.104), (0.265, 0.084)],
            },
            low: LowModel {
                // Published Stradivarius signature modes (Bissinger 2008 / Curtin / Schleske):
                // warm f-hole A0 (~275 Hz, Q~10) + broad singing main-wood B1-/B1+ (460/530 Hz, Q~14-16).
                target: [275.0, 460.0, 530.0],
                q: [10.0, 14.0, 15.5],
                m_top: 0.017,
                m_back: 0.020,
                back_area: 0.72,
                a_hole: 0.0014, // 14.0 cm^2 total twin f-holes
                vol: 0.0020,    // 2.0 L cavity
                f_helm: 285.0,
            },
            cbr: Cbr { hz: 400.0, q: 20.0, peak_db: -31.0, rad_scale: 0.16 },
            // 690-970 Hz corpus modes (C3/C4 breathing + tilted modes) give smooth
            // E5-B5 singing projection without placing a wolf resonance directly on E5 (659 Hz).
            published: vec![
                (705.0, 15.0, Shape::Even, (0, 1)),
                (815.0, 18.0, Shape::Even, (0, 1)),
                (945.0, 20.0, Shape::Tilted, (1, 1)),
            ],
            stat_from_hz: 1050.0,
            stat_gap_hz: 65.0,
            stat_knee_hz: 3_000.0,
            stat_gap_growth: 0.6,
            // Dunnwald (1991) / Bissinger (2008) Stradivarius conductance envelope
            // calibrated against omega * sqrt(sigma_ortho(f)) and passive StandingBridge hill:
            // warm 600-900 Hz, clean Dunnwald transition dip (1.2-1.7 kHz),
            // balanced vocal bridge hill (2.0-3.0 kHz), and silky >4 kHz rolloff.
            mean_conductance: vec![
                (550.0, -37.0),
                (850.0, -39.0),
                (1_250.0, -54.0),
                (1_750.0, -61.5),
                (2_400.0, -64.5),
                (3_500.0, -68.0),
                (5_000.0, -72.0),
                (8_000.0, -78.0),
                (12_000.0, -85.0),
            ],
            top_peak_db: -24.5,
            soundpost_treble_gain: 0.48,
            plate: PlateRadiationSpec {
                plate_area: 0.046,
                plate_perim: 0.90,
                m_top: 0.085,
                m_struct: 0.14,
                f_loc: 2_200.0,
                coinc_hz: 4_500.0,
                orthotropy_ratio: 1.0 / 12.0,
                t11_bout_frac: 0.55,
            },
            seed: 0x57ad_1715,
            body_hold_damp: 0.12,
        }
    }

    /// Darker, fuller Guarneri del Gesu violin corpus preset.
    pub fn violin_guarneri() -> Self {
        let mut s = Self::violin_strad();
        s.low.target = [268.0, 445.0, 515.0];
        s.mean_conductance = vec![
            (550.0, -36.0),
            (850.0, -39.0),
            (1_250.0, -55.0),
            (1_750.0, -63.0),
            (2_400.0, -66.5),
            (3_500.0, -70.0),
            (5_000.0, -74.0),
            (8_000.0, -81.0),
            (12_000.0, -88.0),
        ];
        s.seed = 0x60a4_1742;
        s
    }

    /// Intimate chamber violin corpus preset (warm, velvety, softer bridge hill).
    pub fn violin_chamber() -> Self {
        let mut s = Self::violin_strad();
        s.body_hold_damp = 0.22;
        s.mean_conductance = vec![
            (550.0, -37.0),
            (850.0, -39.5),
            (1_250.0, -56.0),
            (1_750.0, -64.0),
            (2_400.0, -67.5),
            (3_500.0, -71.5),
            (5_000.0, -75.0),
            (8_000.0, -82.0),
            (12_000.0, -89.0),
        ];
        s.seed = 0xc4a8_1730;
        s
    }
}

/// Two microphones, and how late each hears every place that sounds.
pub struct MicArray {
    ring: usize,
    pos: usize,
    hist: Vec<f64>,
    n_src: usize,
    /// Pressure per volume acceleration, per mic per source: `rho / (4 pi r)`.
    gain: [Vec<f64>; 2],
    /// Whole samples of delay and the four Lagrange weights of its fraction.
    tap: [Vec<(usize, [f64; 4])>; 2],
}

impl MicArray {
    pub fn new(sources: &[[f64; 3]], mics: Mics, sr: f64) -> Result<Self, String> {
        let mut gain = [Vec::with_capacity(sources.len()), Vec::with_capacity(sources.len())];
        let mut delay = gain.clone();
        for (i, m) in mics.iter().enumerate() {
            for p in sources {
                let (dx, dy, dz) = (p[0] - m[0], p[1] - m[1], p[2] - m[2]);
                let r = (dx * dx + dy * dy + dz * dz).sqrt();
                if !(0.02..=MAX_MIC_M).contains(&r) {
                    return Err(format!(
                        "mics=: microphone {} at {:?} m is {r:.3} m from body source at {:?} (keep 0.02-{MAX_MIC_M} m)",
                        i + 1,
                        m,
                        p
                    ));
                }
                gain[i].push(RHO_AIR / (4.0 * PI * r));
                delay[i].push(r / C_AIR * sr);
            }
        }

        // Subtract common travel time so nearest source arrives at 1-sample delay
        let nearest = delay.iter().flatten().fold(f64::INFINITY, |a, &d| a.min(d));
        let tap = delay.map(|of| {
            let one = |d: f64| {
                let d = d + (1.0 - nearest);
                let n = d.floor();
                let f = d - n;
                let c0 = -f * (f - 1.0) * (f - 2.0) / 6.0;
                let c1 = (f + 1.0) * (f - 1.0) * (f - 2.0) / 2.0;
                let c2 = -(f + 1.0) * f * (f - 2.0) / 2.0;
                let c3 = (f + 1.0) * f * (f - 1.0) / 6.0;
                (n as usize, [c0, c1, c2, c3])
            };
            of.into_iter().map(one).collect()
        });

        let ring = ((MAX_MIC_M / C_AIR * sr) as usize + 8).next_power_of_two();
        Ok(MicArray { ring, pos: 0, hist: vec![0.0; sources.len() * ring], n_src: sources.len(), gain, tap })
    }

    /// Push each source's volume acceleration `vacc` and return stereo mic pressure `(L, R)`, Pa.
    #[inline]
    fn step(&mut self, vacc: &[f64]) -> (f64, f64) {
        let mask = self.ring - 1;
        self.pos = (self.pos + 1) & mask;
        let ring = self.ring;
        for (k, &v) in vacc.iter().enumerate().take(self.n_src) {
            self.hist[k * ring + self.pos] = v;
        }

        let mut out = [0.0; 2];
        for i in 0..2 {
            let mut pi = 0.0;
            for (k, (&(n, [c0, c1, c2, c3]), &gain)) in self.tap[i].iter().zip(&self.gain[i]).enumerate() {
                let row = k * ring;
                let base = self.pos + ring * 2 - n + 1;
                let ym1 = self.hist[row + (base & mask)];
                let y0 = self.hist[row + ((base - 1) & mask)];
                let y1 = self.hist[row + ((base - 2) & mask)];
                let y2 = self.hist[row + ((base - 3) & mask)];
                pi += gain * (c0 * ym1 + c1 * y0 + c2 * y1 + c3 * y2);
            }
            out[i] = pi;
        }
        (out[0], out[1])
    }
}

/// What a step reads of four modes. Where the last four aren't full, silent modes
/// make them up: all zeros.
#[derive(Clone, Copy, Debug, Default)]
struct Four {
    a1: [f64; LANES],
    a2: [f64; LANES],
    b0: [f64; LANES],
    b1: [f64; LANES],
    /// What the bridge's push, and its tilt across the strings, push them with.
    push: [[f64; LANES]; 2],
    /// Their shapes under the rocking feet, the feet's push on them, and that times `b0`.
    phi: [f64; LANES],
    u: [f64; LANES],
    b0_u: [f64; LANES],
    /// Mode by mode: how far it carries the bridge's middle, and how far it tilts it.
    moments: [[f64; 2]; LANES],
}

/// Four modes' values, each worked out by itself.
#[inline(always)]
fn each(f: impl Fn(usize) -> f64) -> [f64; LANES] {
    let mut r = [0.0; LANES];
    for (l, r) in r.iter_mut().enumerate() {
        *r = f(l);
    }
    r
}

/// The violin's body, stepped mode by mode, exactly for a force held over a sample.
pub struct AcousticBody {
    dt: f64,
    fours: Vec<Four>,
    /// The bridge's feet, bass and treble: the share of its rocking each takes.
    feet: (f64, f64),
    /// How far a rocking force of 1 N moves the feet within one step, m.
    compliance: f64,

    // Each mode's place, the one before, its last push and its acceleration
    // (as many as there are in whole fours)
    q: Vec<f64>,
    q1: Vec<f64>,
    u1: Vec<f64>,
    qdd: Vec<f64>,

    // Each source's modes and volumes
    by_src: SparseSums,
    vacc: Vec<f64>,
    mics: MicArray,

    // How high the bridge stands at each string at n+1, n, n-1
    w: [f64; N],
    w1: [f64; N],
    w2: [f64; N],
}

impl AcousticBody {
    /// The body of `spec` made `size` times as big, `mics` before it (or the default
    /// pair), and a bridge on it whose feet take `feet` of its rocking, bass first.
    pub fn new(spec: &BodySpec, sr: f64, size: f64, mics: Option<Mics>, feet: (f64, f64)) -> Self {
        assert!(
            (BODY_SIZE.0..=BODY_SIZE.1).contains(&size),
            "body_size={size}: {}-{}",
            BODY_SIZE.0,
            BODY_SIZE.1
        );
        let modes = build_modes(spec, sr, size);
        let dt = 1.0 / sr;
        let geo = spec.geo.scaled(size);
        let sources = geo.sources();
        let mics = MicArray::new(&sources, mics.unwrap_or_else(|| geo.default_mics()), sr).unwrap_or_else(|e| panic!("{e}"));

        // Every shape is a line across the bridge, `a + b * saddle(s)`: two numbers
        // a mode for the push on it and two for where it takes the bridge
        let sxx: f64 = (0..N).map(|s| saddle(s) * saddle(s)).sum();
        let across = (feet.0 - feet.1, feet.0 * saddle(N - 1) - feet.1 * saddle(0));
        let mut fours = vec![Four::default(); modes.len().div_ceil(LANES)];
        let mut compliance = 0.0;
        for (j, m) in modes.iter().enumerate() {
            let (mut sp, mut sxp) = (0.0, 0.0);
            for s in 0..N {
                sp += m.phi[s];
                sxp += saddle(s) * m.phi[s];
            }
            let (a, b, im) = (sp / N as f64, sxp / sxx, 1.0 / m.mass);
            let (f, l) = (&mut fours[j / LANES], j % LANES);
            (f.a1[l], f.a2[l], f.b0[l], f.b1[l]) = zoh_coefficients(m.hz, m.q, dt);
            (f.push[0][l], f.push[1][l]) = (a * im, b * im);
            f.phi[l] = a * across.0 + b * across.1;
            f.u[l] = f.push[0][l] * across.0 + f.push[1][l] * across.1;
            f.b0_u[l] = f.b0[l] * f.u[l];
            f.moments[l] = [a, b];
            compliance += f.b0[l] * f.phi[l] * f.u[l];
        }

        let (mut by_src, mut by_src_at) = (Vec::new(), vec![0usize]);
        for k in 0..sources.len() {
            for (j, m) in modes.iter().enumerate() {
                by_src.extend(m.src.iter().filter(|e| e.0 == k && e.1 != 0.0).map(|e| (j as u32, e.1)));
            }
            by_src_at.push(by_src.len());
        }

        let silent = vec![0.0; fours.len() * LANES];
        AcousticBody {
            dt,
            fours,
            feet,
            compliance: compliance.max(0.0),
            q: silent.clone(),
            q1: silent.clone(),
            u1: silent.clone(),
            qdd: silent,
            by_src: SparseSums::new(&by_src_at, &by_src),
            vacc: vec![0.0; sources.len()],
            mics,
            w: [0.0; N],
            w1: [0.0; N],
            w2: [0.0; N],
        }
    }

    /// How high the bridge stands at string `s`, m.
    #[inline]
    pub fn bridge(&self, s: usize) -> f64 {
        self.w[s]
    }

    /// Its acceleration there in the sample just stepped, m/s^2.
    #[inline]
    pub fn accel(&self, s: usize) -> f64 {
        let k = 1.0 / (self.dt * self.dt);
        (self.w[s] - 2.0 * self.w1[s] + self.w2[s]) * k
    }

    /// One sample on: `share` newtons down at every string's place on the bridge, and
    /// its feet rocking with what `rock` answers. That is asked with where the feet
    /// would go without it, where they were, and how far each newton moves them
    /// (`bass * w[N-1] - treble * w[0]`, m), so bridge and body meet in one step.
    /// Returns the sound pressure at the two microphones, Pa.
    pub fn step(&mut self, share: f64, rock: impl FnOnce(f64, f64, f64) -> f64) -> (f64, f64) {
        let inv_dt2 = 1.0 / (self.dt * self.dt);
        let before = self.feet.0 * self.w[N - 1] - self.feet.1 * self.w[0];
        let mut f = [0.0; 2];
        for s in 0..N {
            f[0] += share;
            f[1] += saddle(s) * share;
        }

        // Four modes are read whole before any of them is written, so they
        // go through at once. The sums over the modes ride along, one mode
        // after the other as ever, so songs keep their bits
        // (docs/performance.md has what reordering them costs and gives).
        let fours = &self.fours[..];
        let m = fours.len();
        let (q, q1, u1, qdd) = (
            &mut self.q.as_chunks_mut::<LANES>().0[..m],
            &mut self.q1.as_chunks_mut::<LANES>().0[..m],
            &mut self.u1.as_chunks_mut::<LANES>().0[..m],
            &mut self.qdd.as_chunks_mut::<LANES>().0[..m],
        );

        // Pass 1: every mode as if the feet didn't rock, into qdd, its push into u1
        let mut free = 0.0;
        for i in 0..m {
            let (c, qi, q1i, u1i) = (&fours[i], q[i], q1[i], u1[i]);
            let u = each(|l| c.push[0][l] * f[0] + c.push[1][l] * f[1]);
            let to = each(|l| c.a1[l] * qi[l] - c.a2[l] * q1i[l] + c.b0[l] * u[l] + c.b1[l] * u1i[l]);
            (qdd[i], u1[i]) = (to, u);
            for l in 0..LANES {
                free += c.phi[l] * to[l];
            }
        }

        let rock = rock(free, before, self.compliance);

        // Pass 2: the feet's push too, and where all of them take the bridge
        let mut moments = [0.0; 2];
        for i in 0..m {
            let (c, qi, q1i, to, u) = (&fours[i], q[i], q1[i], qdd[i], u1[i]);
            let qn = each(|l| to[l] + c.b0_u[l] * rock);
            qdd[i] = each(|l| (qn[l] - 2.0 * qi[l] + q1i[l]) * inv_dt2);
            u1[i] = each(|l| u[l] + c.u[l] * rock);
            (q1[i], q[i]) = (qi, qn);
            for l in 0..LANES {
                for k in 0..2 {
                    moments[k] += c.moments[l][k] * qn[l];
                }
            }
        }
        (self.w2, self.w1) = (self.w1, self.w);
        for s in 0..N {
            self.w[s] = moments[0] + saddle(s) * moments[1];
        }

        self.by_src.run(&self.qdd, &mut self.vacc);
        self.mics.step(&self.vacc)
    }
}

/// Exact zero-order-hold recursion coefficients `(a1, a2, b0, b1)` of
/// `q'' + (w0/Q) q' + w0^2 q = u`.
pub fn zoh_coefficients(hz: f64, q: f64, dt: f64) -> (f64, f64, f64, f64) {
    let w0 = 2.0 * PI * hz;
    let sigma = w0 / (2.0 * q);
    let wd = w0 * (1.0 - 1.0 / (4.0 * q * q)).max(1e-12).sqrt();
    let r = (-sigma * dt).exp();
    let a1 = 2.0 * r * (wd * dt).cos();
    let a2 = r * r;
    let step = |t: f64| {
        let e = (-sigma * t).exp();
        let sn = (wd * t).sin();
        let one_minus_c = 2.0 * (0.5 * wd * t).sin().powi(2);
        let one_minus_e = -(-sigma * t).exp_m1();
        (one_minus_e + e * one_minus_c - e * sigma / wd * sn) / (w0 * w0)
    };
    let s1 = step(dt);
    let s2 = step(2.0 * dt);
    (a1, a2, s1, s2 - (1.0 + a1) * s1)
}

/// How far mode `m` goes per newton at `w` rad/s, `(re, im)`.
#[inline]
fn receptance(m: &BodyMode, w: f64) -> (f64, f64) {
    let wj = 2.0 * PI * m.hz;
    let dr = wj * wj - w * w;
    let di = w * wj / m.q;
    let d = m.mass * (dr * dr + di * di);
    (dr / d, -di / d)
}

fn mean_conductance(table: &[(f64, f64)], hz: f64) -> f64 {
    let db = if hz <= table[0].0 {
        table[0].1
    } else if hz >= table[table.len() - 1].0 {
        table[table.len() - 1].1
    } else {
        let i = table.iter().position(|p| p.0 > hz).unwrap();
        let (f0, d0) = table[i - 1];
        let (f1, d1) = table[i];
        d0 + (d1 - d0) * (hz / f0).ln() / (f1 / f0).ln()
    };
    10f64.powf(db / 20.0)
}

fn uni(r: &mut Rng) -> f64 {
    r.unipolar() as f64
}

fn modal_angle(r: &mut Rng) -> f64 {
    const SCALE: f64 = 18.0;
    const LIMIT: f64 = 80.0;
    let u = uni(r);
    let sign = if uni(r) < 0.5 { -1.0 } else { 1.0 };
    let deg = -SCALE * (1.0 - u * (1.0 - (-LIMIT / SCALE).exp())).ln();
    (sign * deg).to_radians()
}

/// Baffled finite-plate radiation efficiency `sigma(f)` (Maidanik 1962 / Fahy eq. 2.54).
fn maidanik_sigma(f: f64, fc: f64, a_p: f64, p_p: f64) -> f64 {
    let alpha = f / fc;
    let lam_c = C_AIR / fc;
    if alpha < 0.95 {
        let rt = alpha.sqrt();
        let g2 = (1.0 / (4.0 * PI * PI))
            * ((1.0 - alpha) * ((1.0 + rt) / (1.0 - rt)).ln() + 2.0 * rt)
            / (1.0 - alpha).powf(1.5);
        let g1 = if alpha < 0.5 {
            (4.0 / PI.powi(4)) * (1.0 - 2.0 * alpha) / (alpha * (1.0 - alpha)).sqrt()
        } else {
            0.0
        };
        ((lam_c * lam_c / a_p) * g1 + (p_p * lam_c / a_p) * g2).min(1.5)
    } else if alpha <= 1.05 {
        (0.45 * (p_p / lam_c).sqrt()).min(1.8)
    } else {
        (1.0 / (1.0 - 1.0 / alpha).sqrt()).min(1.8)
    }
}

/// Angle-averaged orthotropic spruce radiation efficiency `sigma_ortho(f)`.
fn ortho_maidanik_sigma(f: f64, fc_l: f64, a_p: f64, p_p: f64, d_ratio: f64) -> f64 {
    const N_ANG: usize = 16;
    let mut sum = 0.0;
    for i in 0..N_ANG {
        let th = 0.04 + (0.5 * PI - 0.08) * (i as f64 + 0.5) / N_ANG as f64;
        let (sn, cs) = th.sin_cos();
        let d_rel = cs.powi(4) + 0.32 * cs * cs * sn * sn + d_ratio * sn.powi(4);
        let fc_th = fc_l / d_rel.sqrt();
        sum += maidanik_sigma(f, fc_th, a_p, p_p);
    }
    sum / N_ANG as f64
}

/// Finite-baffle orthotropic radiation efficiency (RFC §1.2):
///
/// `sigma_eff(f) = sigma_ortho(f) * (k * a_eff)^2 / (1 + (k * a_eff)^2)`
///
/// Eliminates Maidanik's unphysical sub-coincidence `sigma(f)/f` low-frequency
/// divergence while remaining strictly invariant under Schelleng `body_size=s` scaling.
fn finite_baffle_ortho_sigma(f: f64, fc_l: f64, a_p: f64, p_p: f64, d_ratio: f64) -> f64 {
    let a_eff = (a_p / PI).sqrt();
    let ka = 2.0 * PI * f * a_eff / C_AIR;
    let ka2 = ka * ka;
    let baffle_factor = ka2 / (1.0 + ka2);
    ortho_maidanik_sigma(f, fc_l, a_p, p_p, d_ratio) * baffle_factor
}

/// Schelleng-invariant structural mass partition `M_eff(f)` (RFC §1.2):
///
/// `M_eff(f) = M_top + M_struct / (1 + (f / f_loc)^2)`
#[inline]
fn effective_plate_mass(f: f64, m_top: f64, m_struct: f64, f_loc: f64) -> f64 {
    let r = f / f_loc.max(1.0);
    m_top + m_struct / (1.0 + r * r)
}

/// Air, top and back joined: each coupled mode's frequency and mass, what volume the
/// top, the back and the air move in it, and the top's effective area.
fn solve_low(lm: &LowModel) -> ([(f64, f64); 3], [[f64; 3]; 3], f64) {
    let ka = RHO_AIR * C_AIR * C_AIR / lm.vol;
    let wh = 2.0 * PI * lm.f_helm;
    let m_air = ka * lm.a_hole * lm.a_hole / (wh * wh);
    let masses = [lm.m_top, lm.m_back, m_air];

    let eig = |p: &[f64; 3]| {
        let (kt, kb, at) = (p[0].exp(), p[1].exp(), p[2].exp());
        let a = [at, lm.back_area * at, lm.a_hole];
        let mut k = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                k[i][j] = ka * a[i] * a[j];
            }
        }
        k[0][0] += kt;
        k[1][1] += kb;
        (sym_gen_eig3(&k, &masses), a)
    };

    let (fl, fhi) = (lm.target[0], lm.target[1]);
    let fp = fl * fhi / lm.f_helm;
    let fpp2 = fl * fl + fhi * fhi - lm.f_helm * lm.f_helm;
    let tp = 2.0 * PI;
    let at0 = (tp * tp * (fpp2 - fp * fp).max(1.0) * lm.m_top / ka).sqrt();
    let mut p = [
        (lm.m_top * (tp * fp).powi(2)).ln(),
        (lm.m_back * (tp * lm.target[2]).powi(2)).ln(),
        at0.ln(),
    ];

    let resid = |p: &[f64; 3]| {
        let ((w2, _), _) = eig(p);
        let mut r = [0.0; 3];
        for i in 0..3 {
            r[i] = (w2[i].sqrt() / (tp * lm.target[i])).ln();
        }
        r
    };

    let mut ok = false;
    for _ in 0..120 {
        let r = resid(&p);
        if r.iter().all(|x| x.abs() < 1e-12) {
            ok = true;
            break;
        }
        let mut jac = [[0.0; 3]; 3];
        for k in 0..3 {
            let mut pk = p;
            pk[k] += 1e-7;
            let rk = resid(&pk);
            for i in 0..3 {
                jac[i][k] = (rk[i] - r[i]) / 1e-7;
            }
        }
        let d = solve3(&jac, &r);
        for k in 0..3 {
            p[k] -= d[k].clamp(-0.2, 0.2);
        }
    }
    assert!(ok, "acoustic body: low three-piston model failed to converge");

    let ((w2, vecs), a) = eig(&p);
    let mut out = [(0.0, 0.0); 3];
    let mut parts = [[0.0; 3]; 3];
    for i in 0..3 {
        let v = vecs[i];
        let x = [1.0, v[1] / v[0], v[2] / v[0]];
        let m: f64 = (0..3).map(|k| masses[k] * x[k] * x[k]).sum();
        out[i] = (w2[i].sqrt() / tp, m);
        parts[i] = [a[0] * x[0], a[1] * x[1], a[2] * x[2]];
    }
    (out, parts, a[0])
}

/// The highest admittance under the bass string up to `f_hi`, m/s/N.
fn low_peak(modes: &[BodyMode], f_hi: f64) -> f64 {
    let mut best = 0.0f64;
    let bass_idx = N - 1;
    let mut hz = 40.0;
    let df = f_hi / 20_000.0;
    while hz < f_hi {
        let w = 2.0 * PI * hz;
        let (mut re, mut im) = (0.0, 0.0);
        for m in modes {
            let (hr, hi) = receptance(m, w);
            let k = m.phi[bass_idx] * m.phi[bass_idx];
            re += -w * hi * k;
            im += w * hr * k;
        }
        best = best.max(re.hypot(im));
        hz += df;
    }
    best
}

fn sym_gen_eig3(k: &[[f64; 3]; 3], m: &[f64; 3]) -> ([f64; 3], [[f64; 3]; 3]) {
    let s = [1.0 / m[0].sqrt(), 1.0 / m[1].sqrt(), 1.0 / m[2].sqrt()];
    let mut a = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            a[i][j] = s[i] * k[i][j] * s[j];
        }
    }
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..50 {
        let off = a[0][1].powi(2) + a[0][2].powi(2) + a[1][2].powi(2);
        let diag = a[0][0].powi(2) + a[1][1].powi(2) + a[2][2].powi(2);
        if off <= 1e-30 * diag {
            break;
        }
        for (p, q) in [(0usize, 1usize), (0, 2), (1, 2)] {
            if a[p][q] == 0.0 {
                continue;
            }
            let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = if theta == 0.0 {
                1.0
            } else {
                theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt())
            };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let sn = t * c;
            for kk in 0..3 {
                let (akp, akq) = (a[kk][p], a[kk][q]);
                a[kk][p] = c * akp - sn * akq;
                a[kk][q] = sn * akp + c * akq;
            }
            for kk in 0..3 {
                let (apk, aqk) = (a[p][kk], a[q][kk]);
                a[p][kk] = c * apk - sn * aqk;
                a[q][kk] = sn * apk + c * aqk;
            }
            for kk in 0..3 {
                let (vkp, vkq) = (v[kk][p], v[kk][q]);
                v[kk][p] = c * vkp - sn * vkq;
                v[kk][q] = sn * vkp + c * vkq;
            }
        }
    }
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&x, &y| a[x][x].partial_cmp(&a[y][y]).unwrap());
    let mut vals = [0.0; 3];
    let mut vecs = [[0.0; 3]; 3];
    for (o, &i) in idx.iter().enumerate() {
        vals[o] = a[i][i];
        for kk in 0..3 {
            vecs[o][kk] = s[kk] * v[kk][i];
        }
    }
    (vals, vecs)
}

fn solve3(a: &[[f64; 3]; 3], b: &[f64; 3]) -> [f64; 3] {
    let det = |m: &[[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(a);
    let mut x = [0.0; 3];
    for c in 0..3 {
        let mut m = *a;
        for r in 0..3 {
            m[r][c] = b[r];
        }
        x[c] = det(&m) / d;
    }
    x
}

fn build_modes(spec: &BodySpec, sr: f64, s: f64) -> Vec<BodyMode> {
    let top = TOP_HZ.min(0.45 * sr);
    let mut rng = Rng::new(crate::rng::seed(spec.seed));

    // Soundpost breathing participation profile across saddles: 1 at the bass,
    // sqrt(soundpost_treble_gain) at the treble => admittance ratio = soundpost_treble_gain.
    let phi_treb = spec.soundpost_treble_gain.clamp(0.05, 1.0).sqrt();
    let breathing: [f64; N] = std::array::from_fn(|i| phi_treb + (1.0 - phi_treb) * (0.5 * (saddle(i) + 1.0)));

    // 1. Coupled 3-piston low modes (Schelleng scaled)
    let l = &spec.low;
    let hold_scale = 1.0 / (1.0 + spec.body_hold_damp.max(0.0));
    let lm = LowModel {
        target: [l.target[0] / s, l.target[1] / s, l.target[2] / s],
        q: [l.q[0] * hold_scale, l.q[1] * hold_scale, l.q[2] * hold_scale],
        m_top: l.m_top * s * s * s,
        m_back: l.m_back * s * s * s,
        back_area: l.back_area,
        a_hole: l.a_hole * s * s,
        vol: l.vol * s * s * s,
        f_helm: l.f_helm / s,
    };
    let (low, parts, a_top) = solve_low(&lm);

    let geo = spec.geo.scaled(s);
    let sources = geo.sources();
    let cells = &sources[FIXED..];
    let n_cells = cells.len();

    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut rb = Vec::with_capacity(n_cells);
    let mut b_cell = 0usize;
    let mut b_best = f64::INFINITY;
    for (ci, c) in cells.iter().enumerate() {
        x_min = x_min.min(c[0]);
        x_max = x_max.max(c[0]);
        y_min = y_min.min(c[1]);
        y_max = y_max.max(c[1]);
        let d = (c[0] - geo.bridge[0]).hypot(c[1] - geo.bridge[1]);
        if d < b_best {
            b_best = d;
            b_cell = ci;
        }
        rb.push(d);
    }
    let cell_pad = 0.22 * geo.bouts[0].1;
    let x0 = x_min - cell_pad;
    let lx = (x_max + cell_pad) - x0;
    let ly = (y_max + cell_pad) - (y_min - cell_pad);

    // Compact lower-bout breathing bell for top piston (RFC §1.2: 0.55 * R_bout avoids 2 kHz comb notch)
    let r_bell = spec.plate.t11_bout_frac * geo.bouts[0].1;
    let mut t11_w: Vec<f64> = cells
        .iter()
        .map(|c| {
            let rho = ((c[0] - geo.top[0]) / r_bell).hypot((c[1] - geo.top[1]) / r_bell).min(1.0);
            (0.5 * PI * rho).cos().max(0.0).powf(1.5)
        })
        .collect();
    let t11_sum: f64 = t11_w.iter().sum();
    for w in &mut t11_w {
        *w /= t11_sum;
    }

    let mut cell_rng = Rng::new(crate::rng::seed(spec.seed ^ 0x5eed_ce11));
    let mut modes: Vec<BodyMode> = Vec::new();
    for i in 0..3 {
        // (a draw for how it leans, which nothing hears: every later one keeps its place)
        uni(&mut rng);
        let [top, back, air] = parts[i];
        let mut src = vec![(1, back), (2, 0.5 * air), (3, 0.5 * air)];
        src.extend(t11_w.iter().enumerate().filter(|(_, w)| **w > 1e-6).map(|(ci, w)| (FIXED + ci, top * w)));
        modes.push(BodyMode { hz: low[i].0, q: lm.q[i], mass: low[i].1, phi: breathing, src });
    }

    let strongest = low_peak(&modes, 1.5 * low[2].0);
    let heavier = strongest / 10f64.powf((spec.top_peak_db - 40.0 * s.log10()) / 20.0);
    for m in modes.iter_mut() {
        m.mass *= heavier;
    }

    // 1b. CBR: a dipole of the outermost cells on either side
    let ex = &spec.cbr;
    let (hz, q) = (ex.hz / s, ex.q * hold_scale);
    let peak_y = 10f64.powf((ex.peak_db - 40.0 * s.log10()) / 20.0);
    uni(&mut rng); // (as above)
    let s_rad = a_top * ex.rad_scale;
    let (mut bass_ci, mut treb_ci) = (0usize, 0usize);
    for (ci, c) in cells.iter().enumerate() {
        if c[1] > cells[bass_ci][1] {
            bass_ci = ci;
        }
        if c[1] < cells[treb_ci][1] {
            treb_ci = ci;
        }
    }
    modes.push(BodyMode {
        hz,
        q,
        mass: q / (2.0 * PI * hz * peak_y),
        phi: std::array::from_fn(saddle),
        src: vec![(FIXED + bass_ci, 0.5 * s_rad), (FIXED + treb_ci, -0.5 * s_rad)],
    });

    // 2. + 3. Published and Rayleigh statistical upper modes
    // (only the published ones have their nodal lines given)
    let mut upper: Vec<(f64, f64, Shape, Option<(u8, u8)>)> = spec
        .published
        .iter()
        .filter(|m| m.0 / s < top)
        .map(|&(f, q, sh, mn)| (f / s, q, sh, Some(mn)))
        .collect();

    let rayleigh_sigma = (2.0 / PI).sqrt();
    let stat_gap = |f_unscaled: f64| -> f64 {
        if f_unscaled <= spec.stat_knee_hz {
            spec.stat_gap_hz
        } else {
            spec.stat_gap_hz * (f_unscaled / spec.stat_knee_hz).powf(spec.stat_gap_growth)
        }
    };
    let gap_at = |f: f64| stat_gap(f * s) / s;

    let mut f = spec.stat_from_hz / s;
    loop {
        let u = (1.0 - uni(&mut rng)).max(1e-12);
        f += gap_at(f) * rayleigh_sigma * (-2.0 * u.ln()).sqrt();
        if f >= top {
            break;
        }
        let q = (30.0 + 50.0 * uni(&mut rng)) * (0.60 * hold_scale);
        upper.push((f, q, Shape::Tilted, None));
    }
    upper.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());

    // Scaled orthotropic plate parameters
    let a_plate = spec.plate.plate_area * s * s;
    let p_plate = spec.plate.plate_perim * s;
    let m_top_s = spec.plate.m_top * s * s * s;
    let m_struct_s = spec.plate.m_struct * s * s * s;
    let f_loc_s = spec.plate.f_loc / s;
    let fc_s = spec.plate.coinc_hz / s;
    let d_ratio = spec.plate.orthotropy_ratio;
    let offs = [-0.15 * geo.bouts[0].1, 0.0, 0.15 * geo.bouts[0].1];
    let ell_b = 0.45 * geo.bouts[0].1;

    let mut shape_rng = Rng::new(crate::rng::seed(spec.seed ^ 0x54a9_e001));
    let n = upper.len();
    for j in 0..n {
        let (hz, q, shape, mn) = upper[j];
        let gap = if mn.is_none() {
            gap_at(hz)
        } else {
            let below = if j > 0 { upper[j - 1].0 } else { hz - gap_at(hz) };
            let above = if j + 1 < n { upper[j + 1].0 } else { hz + gap_at(hz) };
            0.5 * (above - below)
        };

        let mut kappa = 0.0;
        let mut phi = match shape {
            Shape::Even => breathing,
            Shape::Tilted => {
                kappa = 1.5 * (2.0 * uni(&mut shape_rng) - 1.0);
                std::array::from_fn(|i| 1.0 + kappa * saddle(i))
            }
        };

        let phi2 = phi.iter().map(|x| x * x).sum::<f64>() / N as f64;
        let g_target = mean_conductance(&spec.mean_conductance, hz * s) / (s * s);

        // What of its motion is up and down, not in the top's own plane
        const MEAN_COS2: f64 = 0.805;
        let mass = (phi2 * MEAN_COS2) / (4.0 * g_target * gap);
        let ct = modal_angle(&mut shape_rng).sin_cos().1;
        phi = phi.map(|p| ct * p);
        let sign0 = if uni(&mut shape_rng) < 0.5 { -1.0 } else { 1.0 };
        let _ = uni(&mut shape_rng);

        // RFC §1.2 upgraded finite-baffle orthotropic Maidanik + Schelleng-invariant M_eff(f)
        let w0 = 2.0 * PI * hz;
        let sig = finite_baffle_ortho_sigma(hz, fc_s, a_plate, p_plate, d_ratio);
        let m_eff = effective_plate_mass(hz, m_top_s, m_struct_s, f_loc_s);
        let eta_rad = (RHO_AIR * C_AIR * a_plate * sig) / (w0 * m_eff);
        let rad_factor = 1.0 / (1.0 + q * eta_rad);
        let s_eff = (C_AIR / (PI.sqrt() * hz))
            * (a_plate * sig * rad_factor * (mass / m_eff)).sqrt();

        // Signed 2D plate mode shape over top cells, 3x3 sub-cell averaged
        let (nx, ny, phx) = if let Some((my, mx)) = mn {
            ((mx + 1) as f64, (my + 1) as f64, 0.0)
        } else {
            let kr = (hz * s / 160.0).max(1.5).sqrt().min(4.0);
            let ang = 0.15 + (1.42 - 0.15) * uni(&mut cell_rng);
            let nx = (kr * ang.cos() * 1.2).round().max(1.0);
            let ny = (kr * ang.sin() * 1.4).round().max(1.0);
            let phx = PI * uni(&mut cell_rng);
            (nx, ny, phx)
        };

        let mut psi_c = vec![0.0; n_cells];
        for (ci, c) in cells.iter().enumerate() {
            let mut sum = 0.0;
            for &dx in &offs {
                for &dy in &offs {
                    let px = c[0] + dx;
                    let py = c[1] + dy;
                    let fx = (nx * PI * (px - x0) / lx + phx).sin();
                    let fy = match shape {
                        Shape::Even => ((ny - 1.0) * PI * py / (0.5 * ly)).cos(),
                        Shape::Tilted => {
                            ((ny - 1.0) * PI * py / (0.5 * ly)).cos()
                                + 0.35 * kappa * (ny * PI * py / (0.5 * ly)).sin()
                        }
                    };
                    sum += fx * fy;
                }
            }
            psi_c[ci] = sum / 9.0;
        }

        if psi_c[b_cell] < 0.0 {
            for v in &mut psi_c {
                *v = -*v;
            }
        }
        let rms = (psi_c.iter().map(|v| v * v).sum::<f64>() / n_cells as f64 + 1e-12).sqrt();
        let alpha_dir = 0.70 * (hz * s / 1000.0).sqrt();
        for (ci, v) in psi_c.iter_mut().enumerate() {
            *v = *v / rms + alpha_dir * (-0.5 * (rb[ci] / ell_b).powi(2)).exp();
        }

        // Keep top 6 cells by |psi_c| and normalize by exact spherical sinc(k_j d_ab)
        let mut order: Vec<usize> = (0..n_cells).collect();
        order.sort_by(|&a, &b| psi_c[b].abs().partial_cmp(&psi_c[a].abs()).unwrap());
        let k_keep = 6.min(n_cells);
        let top_idx = &order[..k_keep];
        let w_sub: Vec<f64> = top_idx.iter().map(|&ci| psi_c[ci]).collect();
        let k_j = w0 / C_AIR;
        let mut rad2 = 0.0;
        for a in 0..k_keep {
            let pa = cells[top_idx[a]];
            for b in 0..k_keep {
                let pb = cells[top_idx[b]];
                let d = ((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2)).sqrt();
                let x = k_j * d;
                let sinc = if x < 1e-9 { 1.0 } else { x.sin() / x };
                rad2 += w_sub[a] * w_sub[b] * sinc;
            }
        }
        let rad_norm = rad2.max(1e-18).sqrt();
        let l2_norm = w_sub.iter().map(|w| w * w).sum::<f64>().max(1e-18).sqrt();
        let scale_w = (s_eff / rad_norm.max(l2_norm)) * sign0;
        let src: Vec<(usize, f64)> = top_idx
            .iter()
            .zip(&w_sub)
            .map(|(&ci, &w)| (FIXED + ci, w * scale_w))
            .collect();

        modes.push(BodyMode { hz, q, mass, phi, src });
    }

    modes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::metrics::heterodyne;

    const FEET: (f64, f64) = (1.0, 0.48);

    /// Per newton pushing at the strings in `at`: string `s`'s velocity, m/s, and how
    /// loud it is 1 m away, Pa, where that is far.
    fn answer(modes: &[BodyMode], hz: f64, at: [f64; N], s: usize) -> (f64, f64) {
        let w = 2.0 * PI * hz;
        let (mut v, mut p) = ([0.0; 2], [0.0; 2]);
        for m in modes {
            let (re, im) = receptance(m, w);
            let push: f64 = (0..N).map(|s| at[s] * m.phi[s]).sum();
            let volume: f64 = m.src.iter().map(|e| e.1).sum();
            for (i, x) in [re, im].into_iter().enumerate() {
                v[i] += w * push * m.phi[s] * x;
                p[i] += w * w * RHO_AIR / (4.0 * PI) * push * volume * x;
            }
        }
        (v[0].hypot(v[1]), p[0].hypot(p[1]))
    }

    /// Only string `s` pushes.
    fn only(s: usize) -> [f64; N] {
        std::array::from_fn(|i| if i == s { 1.0 } else { 0.0 })
    }

    #[test]
    fn the_bridge_moves_as_the_modes_say() {
        let sr = 48_000.0;
        let spec = BodySpec::violin_strad();
        let modes = build_modes(&spec, sr, 1.0);
        for hz in [275.0, 460.0, 705.0] {
            let mut b = AcousticBody::new(&spec, sr, 1.0, None, FEET);
            let n = (1.2 * sr) as usize;
            let mut vz = Vec::with_capacity(n);
            for i in 0..n {
                let before = b.bridge(2);
                b.step((2.0 * PI * hz / sr * i as f64).sin(), |_, _, _| 0.0);
                vz.push((b.bridge(2) - before) * sr);
            }
            let win = (0.40 * sr) as usize;
            let (got, want) = (heterodyne(&vz, sr, hz, n - win, win).1, answer(&modes, hz, [1.0; N], 2).0);
            assert!((got / want - 1.0).abs() < 0.01, "{hz} Hz: {got:.6} m/s per N, by the modes {want:.6}");
        }
    }

    #[test]
    fn every_shape_is_a_line_across_the_bridge() {
        for spec in [BodySpec::violin_strad(), BodySpec::violin_guarneri(), BodySpec::violin_chamber()] {
            for m in build_modes(&spec, 48_000.0, 1.0) {
                let step = [1, 2, 3].map(|s| m.phi[s] - m.phi[s - 1]);
                assert!(step.iter().all(|d| (d - step[0]).abs() < 1e-12 * m.phi[0].abs().max(m.phi[3].abs())), "{m:?}");
            }
        }
    }

    #[test]
    fn schelleng_body_size_invariance_holds_for_ortho_radiation() {
        let sr = 48_000.0;
        let spec = BodySpec::violin_strad();
        let s = 1.15;
        let (b1, mut bs) = (build_modes(&spec, sr, 1.0), build_modes(&spec, sr, s));
        // The bigger body has more modes under the ceiling, as it should: 138 against 124. Their
        // tails would move |p/F| at 3200 Hz by 1%, so each body is heard through the same ones
        let top = TOP_HZ.min(0.45 * sr);
        assert!(bs.len() > b1.len());
        bs.retain(|m| m.hz * s < top);
        assert_eq!(bs.len(), b1.len());

        // Every mode frequency scales as 1/s, |Y(f/s)| scales as s^-2, |p/F(f/s)| scales as s^-1.
        for (a, b) in b1.iter().zip(&bs) {
            assert!((b.hz * s / a.hz - 1.0).abs() < 1e-12, "{} Hz is {} Hz in the bigger body", a.hz, b.hz);
        }
        for f in [275.0, 460.0, 530.0, 1200.0, 3200.0] {
            let ((y1, p1), (ys, ps)) = (answer(&b1, f, only(3), 3), answer(&bs, f / s, only(3), 3));
            let (y, p) = (ys / (y1 / (s * s)), ps / (p1 / s));
            assert!((y - 1.0).abs() < 0.01, "Y({f}/s) Schelleng ratio {y:.5} deviated from 1.0");
            assert!((p - 1.0).abs() < 0.01, "|p/F|({f}/s) Schelleng ratio {p:.5} deviated from 1.0");
        }

        // Direct formula check for finite_baffle_ortho_sigma & effective_plate_mass
        let sig1 = finite_baffle_ortho_sigma(1000.0, 3400.0, 0.125, 1.45, 1.0 / 12.0);
        let sigs = finite_baffle_ortho_sigma(1000.0 / s, 3400.0 / s, 0.125 * s * s, 1.45 * s, 1.0 / 12.0);
        assert!((sig1 - sigs).abs() < 1e-12, "sigma_eff not Schelleng invariant: {sig1} vs {sigs}");

        let m1 = effective_plate_mass(1000.0, 0.34, 0.85, 1400.0);
        let ms = effective_plate_mass(1000.0 / s, 0.34 * s.powi(3), 0.85 * s.powi(3), 1400.0 / s);
        assert!((ms / (m1 * s.powi(3)) - 1.0).abs() < 1e-12, "M_eff not Schelleng invariant");
    }

    #[test]
    fn a_plate_in_a_box_gets_louder_towards_its_coincidence() {
        // (in an endless baffle it wouldn't: Maidanik's sigma(f)/f climbs again below)
        let s500 = finite_baffle_ortho_sigma(500.0, 3400.0, 0.125, 1.45, 1.0 / 12.0) / 500.0;
        let m500 = effective_plate_mass(500.0, 0.34, 0.85, 1400.0);
        let m2000 = effective_plate_mass(2000.0, 0.34, 0.85, 1400.0);
        // Combined radiation efficiency per mass (sigma_eff / (f * M_eff)) should rise
        // monotonically from 500 Hz to 2000 Hz rather than peaking at 500-1000 Hz!
        let s2000 = finite_baffle_ortho_sigma(2000.0, 3400.0, 0.125, 1.45, 1.0 / 12.0) / 2000.0;
        assert!(
            s2000 / m2000 > s500 / m500,
            "finite-baffle + M_eff should rise smoothly from 500 Hz ({:.3e}) to 2000 Hz ({:.3e})",
            s500 / m500,
            s2000 / m2000
        );
    }

    #[test]
    fn default_pair_is_mono_low_and_wide_high() {
        let sr = 48_000.0;
        let mut body = AcousticBody::new(&BodySpec::violin_strad(), sr, 1.0, None, FEET);

        // Impulse at bridge -> measure side/mid ratio low and high
        let n = (0.50 * sr) as usize;
        let mut mid = Vec::with_capacity(n);
        let mut side = Vec::with_capacity(n);
        for i in 0..n {
            let (l, r) = body.step(if i == 0 { 100.0 } else { 0.0 }, |_, _, _| 0.0);
            mid.push(0.5 * (l + r));
            side.push(0.5 * (l - r));
        }

        let sm_db = |hz: f64| {
            let m = heterodyne(&mid, sr, hz, 0, n).1;
            let s = heterodyne(&side, sr, hz, 0, n).1;
            20.0 * (s / m.max(1e-18)).max(1e-9).log10()
        };
        let low_sm = sm_db(275.0).max(sm_db(460.0));
        let hi_sm = sm_db(2200.0).max(sm_db(3200.0)).max(sm_db(4500.0));
        eprintln!("Stereo default pair: low side/mid={low_sm:.1}dB, high side/mid={hi_sm:.1}dB");
        assert!(low_sm < -25.0, "low bass should be mono (got {low_sm:.1} dB)");
        assert!(hi_sm > -20.0, "high plate modes should open stereo image (got {hi_sm:.1} dB)");
    }

    #[test]
    fn violin_strad_corpus_modes_asymmetry_and_bass_rolloff() {
        let sr = 48_000.0;
        let modes = build_modes(&BodySpec::violin_strad(), sr, 1.0);

        // Check coupled low modes & CBR exist within 2% of published Strad frequencies
        let find_mode = |target: f64| {
            modes
                .iter()
                .map(|m| m.hz)
                .min_by(|a, b| (a - target).abs().partial_cmp(&(b - target).abs()).unwrap())
                .unwrap()
        };
        for &(name, target) in &[("A0", 275.0), ("CBR", 400.0), ("B1-", 460.0), ("B1+", 530.0)] {
            let got = find_mode(target);
            let err_pct = 100.0 * (got - target).abs() / target;
            assert!(err_pct < 2.0, "Strad {name}: expected {target} Hz, got {got:.2} Hz");
        }

        // Soundpost bass/treble driving-point admittance asymmetry (4..8 dB at B1- / B1+)
        let (yb, yt) = (answer(&modes, 460.0, only(3), 3).0, answer(&modes, 460.0, only(0), 0).0);
        let asym_db = 20.0 * (yb / yt).log10();
        eprintln!("Violin Strad B1- soundpost asymmetry: {asym_db:.2} dB");
        assert!((4.0..=8.0).contains(&asym_db), "Strad soundpost asymmetry {asym_db:.2} dB outside 4..8 dB");

        // Below A0 (100 Hz vs 200 Hz): > 18 dB/oct rolloff from top/f-hole cancellation
        let [p100, p200] = [100.0, 200.0].map(|hz| answer(&modes, hz, [0.0, 0.5, 0.5, 0.0], 1).1);
        let rolloff = 20.0 * (p200 / p100).log10();
        eprintln!("Violin Strad sub-A0 rolloff (100->200 Hz): {rolloff:.1} dB/oct");
        assert!(rolloff > 18.0, "sub-A0 rolloff {rolloff:.1} dB/oct should exceed 18 dB/oct");
    }

    /// A step as it is written down, one mode after the other: what it rocks with, and
    /// what is heard.
    fn one_by_one(b: &mut AcousticBody, share: f64, solve: impl FnOnce(f64, f64, f64) -> f64) -> (f64, (f64, f64)) {
        let k = 1.0 / (b.dt * b.dt);
        let before = b.feet.0 * b.w[3] - b.feet.1 * b.w[0];
        let (mut push, mut tilt) = (0.0, 0.0);
        for s in 0..N {
            (push, tilt) = (push + share, tilt + saddle(s) * share);
        }
        let (mut free, mut compliance) = (0.0, 0.0);
        for j in 0..b.q.len() {
            let (c, l) = (&b.fours[j / LANES], j % LANES);
            let u = c.push[0][l] * push + c.push[1][l] * tilt;
            b.qdd[j] = c.a1[l] * b.q[j] - c.a2[l] * b.q1[j] + c.b0[l] * u + c.b1[l] * b.u1[j];
            b.u1[j] = u;
            free += c.phi[l] * b.qdd[j];
            compliance += c.b0[l] * c.phi[l] * c.u[l];
        }
        let rock = solve(free, before, compliance);
        let mut w = [0.0; 2];
        for j in 0..b.q.len() {
            let (c, l) = (&b.fours[j / LANES], j % LANES);
            let q = b.qdd[j] + c.b0[l] * c.u[l] * rock;
            b.qdd[j] = (q - 2.0 * b.q[j] + b.q1[j]) * k;
            (b.q1[j], b.q[j]) = (b.q[j], q);
            b.u1[j] += c.u[l] * rock;
            (w[0], w[1]) = (w[0] + c.moments[l][0] * q, w[1] + c.moments[l][1] * q);
        }
        (b.w2, b.w1) = (b.w1, b.w);
        b.w = std::array::from_fn(|s| w[0] + saddle(s) * w[1]);
        b.by_src.run(&b.qdd, &mut b.vacc);
        (rock, b.mics.step(&b.vacc))
    }

    /// Four modes at once give every bit that one after the other gives, also
    /// when the last four aren't full.
    #[test]
    fn four_modes_at_once_are_four_modes() {
        let spec = BodySpec::violin_strad();
        let mut left_over = Vec::new();
        // (a low rate has fewer modes: they end below its Nyquist frequency)
        for (sr, size) in [(48_000.0, 1.0), (44_100.0, 0.9), (24_000.0, 1.0), (22_050.0, 1.0), (20_000.0, 1.1), (16_000.0, 1.0)] {
            let new = || AcousticBody::new(&spec, sr, size, None, (0.9, 0.35));
            let (mut body, mut slow) = (new(), new());
            left_over.push(build_modes(&spec, sr, size).len() % LANES);
            let mut rng = crate::rng::Rng::new(11);
            for n in 0..3_000 {
                let share = rng.bipolar() as f64;
                let solve = |free: f64, before: f64, c: f64| -(free - 0.5 * before) / (c + 1e-6);
                let mut got = 0.0;
                let heard = body.step(share, |a, b, c| {
                    got = solve(a, b, c);
                    got
                });
                let (want, by_one) = one_by_one(&mut slow, share, solve);
                let all = |b: &AcousticBody, p: (f64, f64)| (b.w.map(f64::to_bits), p.0.to_bits(), p.1.to_bits());
                assert!(got.is_finite() && got != 0.0, "step {n}: {got}");
                assert_eq!(
                    (got.to_bits(), all(&body, heard)),
                    (want.to_bits(), all(&slow, by_one)),
                    "step {n}, {sr} Hz, size {size}"
                );
            }
            assert!(body.q.iter().zip(&slow.q).all(|(a, b)| a.to_bits() == b.to_bits()));
        }
        assert!(left_over.iter().any(|n| *n != 0), "every body here has whole fours: {left_over:?}");
    }
}
