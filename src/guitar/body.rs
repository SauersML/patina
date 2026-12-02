// src/guitar/body.rs
//
// The guitar's body as the strings and the listener feel it: a bank of
// modes, each with a frequency, a loss, an effective mass at the bridge,
// a participation at each of the six saddle positions (vertical and in
// the plane of the top), and a volume-displacement weight for the sound.
// Three layers, from the bottom up:
//
// 1. The low coupled modes. The top plate's breathing mode T(1,1), the
//    back's, and the air plug in the soundhole are three pistons coupled
//    through the cavity's air spring rho c^2 / V (the two-oscillator model
//    of Christensen & Vistisen 1980, JASA 68 758, with the back added as
//    in Fletcher & Rossing 1998 sec 9.6 / Caldersmith 1978). Let every
//    piston move outward positive; the cavity's air then changes volume by
//    dV = A_top x_top + A_back x_back + A_hole x_air, and the potential
//    energy is k_top x_top^2/2 + k_back x_back^2/2 + (rho c^2/V) dV^2/2.
//    The air plug has no spring of its own, so at a standstill it moves to
//    cancel dV: below the A0 resonance the plug and the top move in
//    opposite senses and the radiated volume flow nearly cancels (the
//    guitar's 24 dB/octave bass roll-off comes out of this, not a filter).
//    The masses, areas, the volume and the Helmholtz frequency are taken
//    from the published data below; the top and back stiffnesses and the
//    top's effective area are then SOLVED (a 3x3 Newton iteration on the
//    generalized eigenproblem) so the three coupled modes land exactly on
//    the published A0, T(1,1)2, T(1,1)3. The solved uncoupled top
//    frequency comes out at 165 Hz for the D-28, against the 163 Hz
//    Fletcher & Rossing measured on its top alone: a check, not a target.
//
// 2. The published plate modes above those, as plain modes.
//
// 3. A statistical set up to 12 kHz (Woodhouse 2004b, Acta Acust 90 945;
//    Elie, Gautier & David 2012, JASA 132 4013): Rayleigh-distributed
//    gaps with a 38 Hz mean to 2.5 kHz, Q uniform in 30-80, effective
//    masses set by a target mean conductance. Above 2.5 kHz the modal
//    overlap already exceeds one, so the gaps widen as (f/2.5 kHz)^0.6 and
//    the masses grow in step, keeping the mean conductance (each mode
//    adds pi/(2M) of integrated conductance, so the mean is n/(4M) with n
//    modes per Hz; this is Elie's G = pi n(omega)/(2M) in Hz).
//
// Every mode's masses are set by one target curve of mean bridge
// conductance (dB re 1 m/s/N, see `MEAN_CONDUCTANCE`), read off Woodhouse
// et al. 2012 (Acta Acust 98 475, Fig 2): a dip at 400-500 Hz, then about
// -47 dB mean conductance (|Y| about -43), a few dB under Elie's
// bare-plate value.
//
// In-plane motion: a mode's bridge motion is tilted from the top's normal
// by its modal angle theta (Woodhouse 2004b fitted -80..+80 deg, most
// within +-30), so its horizontal participation is tan(theta) times its
// vertical one. That gives the string's horizontal polarization its own,
// weaker coupling, and couples the two polarizations through the body.
//
// Time stepping: every mode is integrated exactly for a force held
// constant over each sample (zero-order hold), in the two-step form
// q[n+1] = a1 q[n] - a2 q[n-1] + b0 u[n] + b1 u[n-1], u = force / mass,
// b0 = s(D), b1 = s(2D) - (1 + a1) s(D), s the mode's unit step response.
// No mode can go unstable at any sample rate (modes above 0.45 sr are
// left out).
//
// Sound: two microphones 1 m away, each the monopole pressure
// p = rho/(4 pi r) d^2(volume)/dt^2 of the body. The low coupled modes
// carry their exact volume weights; the higher modes get random-sign
// weights (shared by both microphones below 400 Hz, independent above
// 700 Hz, so the bass is mono and the top end is wide). Their size is an
// ASSUMPTION, not a measurement: chosen so the mean radiated pressure per
// unit bridge force continues the low model's own high-frequency level
// (the top piston's mass line, rho/(4 pi r) A/M) flat to 4 kHz and falls
// 6 dB/octave above (a plate radiating below / near coincidence).

use super::presets::Preset;
use super::STRINGS;
use crate::rng::Rng;
use std::f64::consts::PI;

/// Air density, kg/m^3, and speed of sound, m/s (Hess 2013's values).
const RHO_AIR: f64 = 1.205;
const C_AIR: f64 = 343.0;
/// Microphone distance, m.
const MIC_R: f64 = 1.0;
/// The highest body mode, Hz.
const TOP_HZ: f64 = 12_000.0;
/// Statistical modes: mean gap below `STAT_KNEE_HZ`, Hz (Woodhouse 2004b).
const STAT_GAP_HZ: f64 = 38.0;
const STAT_KNEE_HZ: f64 = 2_500.0;
/// Above the knee the mean gap grows as (f / knee)^this (fewer, broader
/// modes where they overlap anyway; keeps the bank under ~250 modes).
const STAT_GAP_GROWTH: f64 = 0.6;
/// Radiated level is flat to here, then falls 6 dB/octave (assumption).
const RAD_FLAT_TO_HZ: f64 = 4_000.0;
/// The two microphones' higher-mode weights are identical below the first
/// frequency and independent above the second.
const MONO_BELOW_HZ: f64 = 400.0;
const WIDE_ABOVE_HZ: f64 = 700.0;

/// Target mean bridge conductance Re(Y), dB re 1 m/s/N, against Hz,
/// interpolated in log frequency (read off Woodhouse et al. 2012 Fig 2:
/// coupled-mode cluster 150-250 Hz, dip 400-500, then |Y| in -40..-50 dB;
/// the mean of Re(Y) sits ~4 dB under the rms of |Y|, so -47 here; above
/// 3 kHz the bridge's own mass pulls it down, an assumption).
const MEAN_CONDUCTANCE: [(f64, f64); 7] = [
    (200.0, -34.0),
    (330.0, -44.0),
    (400.0, -52.0),
    (500.0, -52.0),
    (650.0, -47.0),
    (3_000.0, -47.0),
    (12_000.0, -56.0),
];

/// How a mode's vertical participation varies across the six saddles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// the same at every string (the low breathing modes)
    Even,
    /// odd across the bridge's width (see-saw and other (odd, n) modes):
    /// +1 at the bass E, -1 at the high e, linear between
    Odd,
    /// 1 + kappa * xi, xi the saddle's place across the bridge in -1..1
    /// and kappa random in -1.5..1.5 (an unlabelled mode)
    Tilted,
}

/// What kind of mode it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModeKind {
    /// one of the three low coupled top/back/air modes
    Coupled,
    /// a published plate mode
    Published,
    /// the statistical set
    Statistical,
}

/// One body mode, as the strings and the microphones see it.
#[derive(Clone, Copy, Debug)]
pub struct BodyMode {
    pub hz: f64,
    pub q: f64,
    /// effective mass at unit participation, kg
    pub mass: f64,
    /// vertical participation at each string's saddle (0 = string 1)
    pub phi: [f64; STRINGS],
    /// in-plane (horizontal, across the top) participation: tan(theta) phi
    pub psi: [f64; STRINGS],
    /// pressure at each microphone per unit modal acceleration, Pa s^2/m
    /// (rho/(4 pi r) times the mode's volume displacement per unit q)
    pub rad: [f64; 2],
    pub kind: ModeKind,
}

/// The low three-piston model's inputs (SI units).
struct LowModel {
    /// published coupled frequencies A0, T(1,1)2, T(1,1)3, Hz
    target: [f64; 3],
    /// their Q
    q: [f64; 3],
    /// top piston mass (bridge effective mass of T(1,1) in vacuo), kg
    m_top: f64,
    /// back piston mass, kg
    m_back: f64,
    /// back's effective area as a fraction of the top's
    back_area: f64,
    /// soundhole area, m^2
    a_hole: f64,
    /// cavity volume, m^3
    vol: f64,
    /// the cavity's Helmholtz frequency with the walls held rigid, Hz
    /// (sets the air plug's mass: m_air = rho c^2 A_hole^2 / (V w_h^2))
    f_helm: f64,
}

/// One instrument's body data.
struct BodyData {
    low: LowModel,
    /// published higher modes: Hz, Q, shape
    published: &'static [(f64, f64, Shape)],
    /// frequency bands the statistical modes fill, Hz
    stat_bands: &'static [(f64, f64)],
    /// saddle spacing, m
    spacing: f64,
    seed: u32,
    /// the bridge admittance's strongest low peak, dB re 1 m/s/N, measured
    /// with the Qs in `low` (they go together: mass = Q / (peak omega))
    top_peak_db: f64,
}

// Martin D-28, steel strings.
//   Coupled modes A0 102, T(1,1)2 193, T(1,1)3 204 Hz: Fletcher & Rossing
//   1998 sec 9.7 (Figs 9.14-9.21). Q: not published for the D-28. The one
//   published steel-string fit, Hess 2013 Table 1 (R_p 8.99 N s/m on m_p
//   66.5 g, R_a 0.038 N s/m), gives coupled modes 116 Hz Q 17 and 219 Hz
//   Q 11 with a bridge peak of -19.3 dB re 1 m/s/N (his Fig. 1b: 15 g/N at
//   219 Hz): A0 and T(1,1)2 take those. His two-mass model has no back,
//   so T(1,1)3 keeps the classical guitar's measured 49 (Woodhouse 2004b).
//   Masses and areas: Hess 2013 (Savart J art. 19, Table 1) measured a
//   small steel-string guitar (m_p 66.5 g, A 0.0375 m^2, V 11.8 L, hole
//   0.00811 m^2). The dreadnought top is about 1.4x that area, so m_top =
//   1.4 x 66.5 g = 92 g (an estimate); its cavity ~18 L (estimate); the
//   D-28's 4 in hole is Hess's 0.0081 m^2; the back (rosewood) 110 g is an
//   estimate. Helmholtz 121 Hz: F&R Table 9.1 (cavity, rigid walls).
//   The back couples to the cavity with 0.2 of the top's area: with it
//   the solved uncoupled top lands on F&R's 163 Hz top-alone mode (165).
//   Higher modes: 376 see-saw (1,0) and 436 (0,1)-type (F&R); then the
//   subsystem modes of F&R Table 9.1 not already in those: top (1,1) 643,
//   (0,3) 733, (2,0) 756; back (0,3) 480, (1,1) 509, (2,0) 678, (1,2) 693.
//   Their Q is not published: 50, the middle of Woodhouse's 30-80.
//   The 55 Hz bar-bending mode is a free-free mode of the unheld guitar,
//   left out (the player's body clamps it).
const STEEL: BodyData = BodyData {
    low: LowModel {
        target: [102.0, 193.0, 204.0],
        q: [17.0, 11.0, 49.0],
        m_top: 0.092,
        m_back: 0.110,
        back_area: 0.2,
        a_hole: 0.00811,
        vol: 0.018,
        f_helm: 121.0,
    },
    published: &[
        (376.0, 50.0, Shape::Odd),
        (436.0, 50.0, Shape::Even),
        (480.0, 50.0, Shape::Even),
        (509.0, 50.0, Shape::Odd),
        (643.0, 50.0, Shape::Odd),
        (678.0, 50.0, Shape::Even),
        (693.0, 50.0, Shape::Odd),
        (733.0, 50.0, Shape::Even),
        (756.0, 50.0, Shape::Even),
    ],
    stat_bands: &[(800.0, TOP_HZ)],
    // Martin service data: 54.8 mm saddle spacing
    spacing: 0.0548,
    seed: 0x0d28,
    top_peak_db: -19.3,
};

// Classical guitar, nylon strings.
//   Coupled modes 91, 205, 225 Hz with Q 20, 33, 49: Woodhouse 2004b's
//   classical guitar measured with its strings in place and damped, peak
//   about -17 dB re 1 m/s/N at 205 Hz (his Fig. 8, dashed). His
//   compensated body-only values (25/47/59, peak about -15) remove the
//   strings' resistance as if every wave left for good, a bound he calls
//   the worst case ("the actual influence ... rather less"); and the
//   player's holding adds damping to these modes (his sec. 3.1), so the
//   measured pair is the one that belongs to a guitar being played. We use his three modes rather than
//   Christensen & Vistisen's two (100/214) because his Qs come with them.
//   Masses, volume, hole: Christensen & Vistisen 1980 (m_p 80 g, V 13 L,
//   88 mm hole, f_h 123 Hz); back 100 g an estimate; back area ratio as
//   for the steel body. Their effective area 550 cm^2: the solved value
//   is 607 cm^2.
//   Higher modes: Richardson & Roberts 1985 (via F&R Fig 9.16): 873 (Q 75),
//   980 (48), 1010 (80), 1174 (58), 1194 (39); shapes not given (Tilted).
//   The 260-840 Hz gap between those and the coupled modes is filled by
//   the statistical set (Woodhouse fitted 51 modes below 1.4 kHz).
const NYLON: BodyData = BodyData {
    low: LowModel {
        target: [91.0, 205.0, 225.0],
        q: [20.0, 33.0, 49.0],
        m_top: 0.080,
        m_back: 0.100,
        back_area: 0.2,
        a_hole: PI * 0.044 * 0.044,
        vol: 0.013,
        f_helm: 123.0,
    },
    published: &[
        (873.0, 75.0, Shape::Tilted),
        (980.0, 48.0, Shape::Tilted),
        (1010.0, 80.0, Shape::Tilted),
        (1174.0, 58.0, Shape::Tilted),
        (1194.0, 39.0, Shape::Tilted),
    ],
    stat_bands: &[(260.0, 840.0), (1230.0, TOP_HZ)],
    // classical saddle spacing ~58 mm
    spacing: 0.058,
    seed: 0x0c1a,
    top_peak_db: -17.0,
};

/// The low model as solved: everything a caller may want to print.
#[derive(Clone, Copy, Debug)]
pub struct LowSolved {
    pub k_top: f64,
    pub k_back: f64,
    pub a_top: f64,
    pub a_back: f64,
    pub m_air: f64,
    /// uncoupled top / back frequencies (in vacuo), Hz
    pub f_top: f64,
    pub f_back: f64,
}

pub struct GuitarBody {
    modes: Vec<BodyMode>,
    low: LowSolved,
    dt: f64,
    // per-mode stepping state and coefficients, contiguous
    a1: Vec<f64>,
    a2: Vec<f64>,
    b0: Vec<f64>,
    b1: Vec<f64>,
    inv_m: Vec<f64>,
    phi: Vec<[f64; STRINGS]>,
    psi: Vec<[f64; STRINGS]>,
    rad: Vec<[f64; 2]>,
    q: Vec<f64>,
    q1: Vec<f64>,
    u1: Vec<f64>,
    /// bridge displacement (z, y) per string at n+1, n, n-1
    w: [[f64; 2]; STRINGS],
    w1: [[f64; 2]; STRINGS],
    w2: [[f64; 2]; STRINGS],
    p: (f64, f64),
}

impl GuitarBody {
    pub fn new(preset: Preset, sr: f64) -> Self {
        let data = match preset {
            Preset::Steel => &STEEL,
            Preset::Nylon => &NYLON,
        };
        let (modes, low) = build_modes(data, sr);
        let n = modes.len();
        let dt = 1.0 / sr;
        let mut b = GuitarBody {
            modes,
            low,
            dt,
            a1: Vec::with_capacity(n),
            a2: Vec::with_capacity(n),
            b0: Vec::with_capacity(n),
            b1: Vec::with_capacity(n),
            inv_m: Vec::with_capacity(n),
            phi: Vec::with_capacity(n),
            psi: Vec::with_capacity(n),
            rad: Vec::with_capacity(n),
            q: vec![0.0; n],
            q1: vec![0.0; n],
            u1: vec![0.0; n],
            w: [[0.0; 2]; STRINGS],
            w1: [[0.0; 2]; STRINGS],
            w2: [[0.0; 2]; STRINGS],
            p: (0.0, 0.0),
        };
        for m in &b.modes {
            let (a1, a2, b0, b1) = zoh_coefficients(m.hz, m.q, dt);
            b.a1.push(a1);
            b.a2.push(a2);
            b.b0.push(b0);
            b.b1.push(b1);
            b.inv_m.push(1.0 / m.mass);
            b.phi.push(m.phi);
            b.psi.push(m.psi);
            b.rad.push(m.rad);
        }
        b
    }

    /// The bridge's displacement at string s (vertical z, horizontal y), m, now (sample n).
    /// Diagnosis: scale every mode's in-plane participation by `inplane`
    /// and the bridge mass of the modes below `below_hz` by `mass`.
    pub fn diag_scale(&mut self, inplane: f64, below_hz: f64, mass: f64) {
        for j in 0..self.psi.len() {
            for s in 0..STRINGS {
                self.psi[j][s] *= inplane;
            }
            if self.modes[j].hz < below_hz {
                self.inv_m[j] /= mass;
            }
        }
    }

    pub fn bridge(&self, s: usize) -> (f64, f64) {
        (self.w[s][0], self.w[s][1])
    }

    /// Step the body under the strings' bridge forces (Fz, Fy) at sample n.
    /// Afterwards `bridge` reads n+1 and `accel` the acceleration at n.
    /// Fz pushes the bridge outward (away from the cavity), the same sense
    /// as positive z displacement.
    pub fn step(&mut self, f: &[(f64, f64); STRINGS]) {
        let inv_dt2 = 1.0 / (self.dt * self.dt);
        let mut wn = [[0.0f64; 2]; STRINGS];
        let (mut p0, mut p1) = (0.0, 0.0);
        for j in 0..self.q.len() {
            let phi = &self.phi[j];
            let psi = &self.psi[j];
            let mut g = 0.0;
            for s in 0..STRINGS {
                g += phi[s] * f[s].0 + psi[s] * f[s].1;
            }
            let u = g * self.inv_m[j];
            let q = self.q[j];
            let q1 = self.q1[j];
            let qn = self.a1[j] * q - self.a2[j] * q1 + self.b0[j] * u + self.b1[j] * self.u1[j];
            let qdd = (qn - 2.0 * q + q1) * inv_dt2;
            p0 += self.rad[j][0] * qdd;
            p1 += self.rad[j][1] * qdd;
            self.q1[j] = q;
            self.q[j] = qn;
            self.u1[j] = u;
            for s in 0..STRINGS {
                wn[s][0] += phi[s] * qn;
                wn[s][1] += psi[s] * qn;
            }
        }
        self.w2 = self.w1;
        self.w1 = self.w;
        self.w = wn;
        self.p = (p0, p1);
    }

    /// Bridge acceleration (z, y) at string s for the sample just stepped, m/s^2.
    pub fn accel(&self, s: usize) -> (f64, f64) {
        let k = 1.0 / (self.dt * self.dt);
        (
            (self.w[s][0] - 2.0 * self.w1[s][0] + self.w2[s][0]) * k,
            (self.w[s][1] - 2.0 * self.w1[s][1] + self.w2[s][1]) * k,
        )
    }

    /// Sound pressure at the two microphones for the sample just stepped, Pa at 1 m.
    pub fn out(&self) -> (f64, f64) {
        self.p
    }

    /// Every mode, low to high.
    pub fn modes(&self) -> &[BodyMode] {
        &self.modes
    }

    /// The solved low three-piston model.
    pub fn low_model(&self) -> LowSolved {
        self.low
    }

    /// Vertical driving-point admittance at string s's saddle, (re, im),
    /// m/s per N, from the modal sum (continuous time).
    pub fn admittance(&self, hz: f64, s: usize) -> (f64, f64) {
        let w = 2.0 * PI * hz;
        let (mut re, mut im) = (0.0, 0.0);
        for m in &self.modes {
            let (hr, hi) = receptance(m, w);
            let k = m.phi[s] * m.phi[s];
            // velocity = i w x
            re += -w * hi * k;
            im += w * hr * k;
        }
        (re, im)
    }

    /// Pressure at microphone 1 (1 m) per newton of vertical bridge force
    /// applied midway between strings 3 and 4, (re, im), Pa/N.
    pub fn pressure_response(&self, hz: f64) -> (f64, f64) {
        let w = 2.0 * PI * hz;
        let (mut re, mut im) = (0.0, 0.0);
        for m in &self.modes {
            let (hr, hi) = receptance(m, w);
            let k = 0.5 * (m.phi[2] + m.phi[3]) * m.rad[0] * (-w * w);
            re += hr * k;
            im += hi * k;
        }
        (re, im)
    }
}

/// One mode's displacement per unit generalized force, (re, im).
fn receptance(m: &BodyMode, w: f64) -> (f64, f64) {
    let wj = 2.0 * PI * m.hz;
    let dr = wj * wj - w * w;
    let di = w * wj / m.q;
    let d = m.mass * (dr * dr + di * di);
    (dr / d, -di / d)
}

/// Exact zero-order-hold recursion of q'' + (w/Q) q' + w^2 q = u.
fn zoh_coefficients(hz: f64, q: f64, dt: f64) -> (f64, f64, f64, f64) {
    let w0 = 2.0 * PI * hz;
    let sigma = w0 / (2.0 * q);
    let wd = w0 * (1.0 - 1.0 / (4.0 * q * q)).sqrt();
    let r = (-sigma * dt).exp();
    let a1 = 2.0 * r * (wd * dt).cos();
    let a2 = r * r;
    // unit step response; 1 - e(...) written to keep precision when w0 dt is small
    let step = |t: f64| {
        let e = (-sigma * t).exp();
        let sn = (wd * t).sin();
        // 1 - e (c + sigma/wd sn) = (1 - e) + e (1 - c) - e sigma/wd sn
        let one_minus_c = 2.0 * (0.5 * wd * t).sin().powi(2);
        let one_minus_e = -(-sigma * t).exp_m1();
        (one_minus_e + e * one_minus_c - e * sigma / wd * sn) / (w0 * w0)
    };
    let s1 = step(dt);
    let s2 = step(2.0 * dt);
    (a1, a2, s1, s2 - (1.0 + a1) * s1)
}

/// Mean conductance target at hz, m/s/N.
fn mean_conductance(hz: f64) -> f64 {
    let t = &MEAN_CONDUCTANCE;
    let db = if hz <= t[0].0 {
        t[0].1
    } else if hz >= t[t.len() - 1].0 {
        t[t.len() - 1].1
    } else {
        let i = t.iter().position(|p| p.0 > hz).unwrap();
        let (f0, d0) = t[i - 1];
        let (f1, d1) = t[i];
        d0 + (d1 - d0) * (hz / f0).ln() / (f1 / f0).ln()
    };
    10f64.powf(db / 20.0)
}

/// Mean statistical-mode gap at hz.
fn stat_gap(hz: f64) -> f64 {
    if hz <= STAT_KNEE_HZ {
        STAT_GAP_HZ
    } else {
        STAT_GAP_HZ * (hz / STAT_KNEE_HZ).powf(STAT_GAP_GROWTH)
    }
}

fn uni(r: &mut Rng) -> f64 {
    r.unipolar() as f64
}

/// A modal angle, rad: Laplace-distributed with an 18 degree scale,
/// truncated to Woodhouse 2004b's fitted range of +-80 deg (81 % within
/// +-30 deg). Drawn by the truncated distribution's inverse, so no angle
/// piles up at the edge of the range.
fn modal_angle(r: &mut Rng) -> f64 {
    const SCALE: f64 = 18.0;
    const LIMIT: f64 = 80.0;
    let u = uni(r);
    let sign = if uni(r) < 0.5 { -1.0 } else { 1.0 };
    let deg = -SCALE * (1.0 - u * (1.0 - (-LIMIT / SCALE).exp())).ln();
    (sign * deg).to_radians()
}

/// Solve the three low coupled modes. Returns (Hz, bridge mass, volume
/// displacement per unit bridge displacement) per mode, low to high, and
/// the solved parameters.
fn solve_low(lm: &LowModel) -> ([(f64, f64, f64); 3], LowSolved) {
    let ka = RHO_AIR * C_AIR * C_AIR / lm.vol;
    let wh = 2.0 * PI * lm.f_helm;
    let m_air = ka * lm.a_hole * lm.a_hole / (wh * wh);
    let masses = [lm.m_top, lm.m_back, m_air];
    // unknowns p = ln(k_top, k_back, A_top)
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
    // starting point: the top and the air as Christensen & Vistisen's two
    // oscillators carrying A0 and T(1,1)2 (f- f+ = f_p f_h; f-^2 + f+^2 =
    // f_h^2 + f_p^2 + the air spring on the top), the back on T(1,1)3
    let (fl, fhi) = (lm.target[0], lm.target[1]);
    let fp = fl * fhi / lm.f_helm;
    let fpp2 = fl * fl + fhi * fhi - lm.f_helm * lm.f_helm;
    let tp = 2.0 * PI;
    let at0 = (tp * tp * (fpp2 - fp * fp) * lm.m_top / ka).sqrt();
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
    for _ in 0..100 {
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
    assert!(ok, "guitar body: the low three-piston model did not reach its published modes");
    let ((w2, vecs), a) = eig(&p);
    let mut out = [(0.0, 0.0, 0.0); 3];
    for i in 0..3 {
        let v = vecs[i];
        let x = [1.0, v[1] / v[0], v[2] / v[0]];
        let m: f64 = (0..3).map(|k| masses[k] * x[k] * x[k]).sum();
        let s: f64 = (0..3).map(|k| a[k] * x[k]).sum();
        out[i] = (w2[i].sqrt() / tp, m, s);
    }
    let (kt, kb) = (p[0].exp(), p[1].exp());
    let solved = LowSolved {
        k_top: kt,
        k_back: kb,
        a_top: a[0],
        a_back: a[1],
        m_air,
        f_top: (kt / lm.m_top).sqrt() / tp,
        f_back: (kb / lm.m_back).sqrt() / tp,
    };
    (out, solved)
}

/// The peak magnitude of the coupled modes' summed vertical driving-point
/// admittance, m/s per N, scanned 0.02 Hz apart over 40-400 Hz.
fn low_peak(modes: &[BodyMode]) -> f64 {
    let mut best: f64 = 0.0;
    let mut hz = 40.0;
    while hz < 400.0 {
        let w = 2.0 * PI * hz;
        let (mut re, mut im) = (0.0, 0.0);
        for m in modes {
            // i w / (m (w0^2 - w^2 + i w w0 / Q))
            let w0 = 2.0 * PI * m.hz;
            let (a, b) = (w0 * w0 - w * w, w * w0 / m.q);
            let d = m.mass * (a * a + b * b);
            re += w * b / d;
            im += w * a / d;
        }
        best = best.max((re * re + im * im).sqrt());
        hz += 0.02;
    }
    best
}

/// K x = w^2 M x for symmetric K and diagonal M: eigenvalues ascending
/// and their eigenvectors (in x).
fn sym_gen_eig3(k: &[[f64; 3]; 3], m: &[f64; 3]) -> ([f64; 3], [[f64; 3]; 3]) {
    // A = M^-1/2 K M^-1/2, then cyclic Jacobi rotations
    let s = [1.0 / m[0].sqrt(), 1.0 / m[1].sqrt(), 1.0 / m[2].sqrt()];
    let mut a = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            a[i][j] = s[i] * k[i][j] * s[j];
        }
    }
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _sweep in 0..50 {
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
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let sn = t * c;
            for kk in 0..3 {
                let akp = a[kk][p];
                let akq = a[kk][q];
                a[kk][p] = c * akp - sn * akq;
                a[kk][q] = sn * akp + c * akq;
            }
            for kk in 0..3 {
                let apk = a[p][kk];
                let aqk = a[q][kk];
                a[p][kk] = c * apk - sn * aqk;
                a[q][kk] = sn * apk + c * aqk;
            }
            for kk in 0..3 {
                let vkp = v[kk][p];
                let vkq = v[kk][q];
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

/// Solve a 3x3 linear system (Cramer's rule).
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

fn build_modes(data: &BodyData, sr: f64) -> (Vec<BodyMode>, LowSolved) {
    let top = TOP_HZ.min(0.45 * sr);
    let mut rng = Rng::new(crate::rng::seed(data.seed));
    // saddle positions across the bridge, -1 (high e) .. +1 (low E)
    let mut xi = [0.0; STRINGS];
    for s in 0..STRINGS {
        xi[s] = (s as f64 - 2.5) / 2.5;
    }
    let _ = data.spacing; // shapes are linear in xi, so the width cancels
    let c0 = RHO_AIR / (4.0 * PI * MIC_R);

    // 1. the coupled modes
    let (low, solved) = solve_low(&data.low);
    let mut modes = Vec::new();
    for i in 0..3 {
        let (hz, mass, vol) = low[i];
        let mut phi = [1.0; STRINGS];
        let mut psi = [0.0; STRINGS];
        // low breathing modes move the bridge almost straight up and down
        let tilt = (5.0 * (2.0 * uni(&mut rng) - 1.0)).to_radians().tan();
        for s in 0..STRINGS {
            phi[s] = 1.0;
            psi[s] = tilt;
        }
        modes.push(BodyMode {
            hz,
            q: data.low.q[i],
            mass,
            phi,
            psi,
            rad: [c0 * vol, c0 * vol],
            kind: ModeKind::Coupled,
        });
    }
    // the low model's mass-line level per unit bridge force above its modes
    let piston_level: f64 = modes.iter().map(|m| m.rad[0] / m.mass).sum::<f64>().abs();
    // The piston masses are the plates', estimated; the saddle feels the
    // measured admittance. Every coupled mode's bridge mass is scaled by
    // one factor so the low modes' admittance together (the sum, as the
    // published curves are measured, not one mode's peak alone) peaks at
    // the published level; frequencies, Qs and the radiation per unit
    // volume are kept. Steel: the factor comes out near 1 (the estimated
    // masses already give Hess's peak).
    let strongest = low_peak(&modes);
    let heavier = strongest / 10f64.powf(data.top_peak_db / 20.0);
    for m in modes.iter_mut() {
        m.mass *= heavier;
    }

    // 2. + 3. published and statistical modes: frequency, Q, shape, kind
    let mut upper: Vec<(f64, f64, Shape, ModeKind)> = data
        .published
        .iter()
        .filter(|m| m.0 < top)
        .map(|&(f, q, sh)| (f, q, sh, ModeKind::Published))
        .collect();
    // Rayleigh gaps with unit mean: sigma sqrt(-2 ln u), sigma = sqrt(2/pi)
    let rayleigh_sigma = (2.0 / PI).sqrt();
    for &(lo, hi) in data.stat_bands {
        let mut f = lo;
        loop {
            let u = (1.0 - uni(&mut rng)).max(1e-12);
            f += stat_gap(f) * rayleigh_sigma * (-2.0 * u.ln()).sqrt();
            if f >= hi.min(top) {
                break;
            }
            let q = 30.0 + 50.0 * uni(&mut rng);
            upper.push((f, q, Shape::Tilted, ModeKind::Statistical));
        }
    }
    upper.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let n = upper.len();
    for j in 0..n {
        let (hz, q, shape, kind) = upper[j];
        // local spacing: half the distance between the neighbours
        // (the statistical modes use their mean gap: the density is what
        // sets the mean, the random gaps only scatter the peaks)
        let gap = if kind == ModeKind::Statistical {
            stat_gap(hz)
        } else {
            let below = if j > 0 { upper[j - 1].0 } else { hz - stat_gap(hz) };
            let above = if j + 1 < n { upper[j + 1].0 } else { hz + stat_gap(hz) };
            0.5 * (above - below)
        };
        let mut phi = [0.0; STRINGS];
        match shape {
            Shape::Even => phi = [1.0; STRINGS],
            Shape::Odd => {
                for s in 0..STRINGS {
                    phi[s] = xi[s];
                }
            }
            Shape::Tilted => {
                let kappa = 1.5 * (2.0 * uni(&mut rng) - 1.0);
                for s in 0..STRINGS {
                    phi[s] = 1.0 + kappa * xi[s];
                }
            }
        }
        // mean Re Y = n / (4 M) with n = 1/gap modes per Hz, averaged over
        // the six saddles (M is the mass at unit participation)
        let phi2 = phi.iter().map(|x| x * x).sum::<f64>() / STRINGS as f64;
        let mass = phi2 / (4.0 * mean_conductance(hz) * gap);
        let tilt = modal_angle(&mut rng).tan();
        let mut psi = [0.0; STRINGS];
        for s in 0..STRINGS {
            psi[s] = tilt * phi[s];
        }
        // radiation: mean |p|^2 per unit force from a mode is
        // c0^2 S^2 w_j pi Q / (2 M^2) times its density 1/(2 pi gap), so
        // S = 2 L g M sqrt(gap / (w_j Q)) gives mean |p| = c0 L g
        let g = if hz <= RAD_FLAT_TO_HZ { 1.0 } else { RAD_FLAT_TO_HZ / hz };
        let size = 2.0 * piston_level * g * mass * (gap / (2.0 * PI * hz * q)).sqrt();
        let sign0 = if uni(&mut rng) < 0.5 { -1.0 } else { 1.0 };
        let sign1 = if uni(&mut rng) < 0.5 { -1.0 } else { 1.0 };
        let same = ((WIDE_ABOVE_HZ - hz) / (WIDE_ABOVE_HZ - MONO_BELOW_HZ)).clamp(0.0, 1.0);
        let s1 = same * sign0 + (1.0 - same * same).sqrt() * sign1;
        modes.push(BodyMode {
            hz,
            q,
            mass,
            phi,
            psi,
            rad: [c0 * size * sign0, c0 * size * s1],
            kind,
        });
    }
    (modes, solved)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn bodies() -> [(Preset, GuitarBody, [f64; 3], [f64; 3]); 2] {
        [
            (Preset::Steel, GuitarBody::new(Preset::Steel, SR), STEEL.low.target, STEEL.low.q),
            (Preset::Nylon, GuitarBody::new(Preset::Nylon, SR), NYLON.low.target, NYLON.low.q),
        ]
    }

    fn mag((a, b): (f64, f64)) -> f64 {
        (a * a + b * b).sqrt()
    }

    #[test]
    fn low_model_solves_and_mode_count() {
        for (p, b, _, _) in bodies() {
            let l = b.low_model();
            eprintln!("{p:?}: {} modes; low {:?}", b.modes().len(), l);
            for m in b.modes().iter().take(3) {
                eprintln!("  coupled {:.2} Hz Q {} mass {:.4} kg rad {:.4e}", m.hz, m.q, m.mass, m.rad[0]);
            }
            let mass_of = |k: ModeKind| {
                let v: Vec<f64> = b.modes().iter().filter(|m| m.kind == k).map(|m| m.mass).collect();
                (v.len(), v.iter().cloned().fold(f64::MAX, f64::min), v.iter().cloned().fold(0.0, f64::max))
            };
            eprintln!(
                "  published (n, min, max mass) {:?}, statistical {:?}",
                mass_of(ModeKind::Published),
                mass_of(ModeKind::Statistical)
            );
            assert!(b.modes().len() <= 260);
        }
    }

    #[test]
    fn admittance_peaks_at_published_modes() {
        for (p, b, target, _) in bodies() {
            // local maxima of the conductance at string 3, 50-300 Hz
            let mut peaks = Vec::new();
            let (mut g0, mut g1) = (0.0, 0.0);
            let mut hz = 50.0;
            while hz < 300.0 {
                let g = b.admittance(hz, 2).0;
                if g1 > g0 && g1 >= g {
                    peaks.push((hz - 0.02, g1));
                }
                g0 = g1;
                g1 = g;
                hz += 0.02;
            }
            for &f in &target {
                let best = peaks
                    .iter()
                    .min_by(|a, b| (a.0 - f).abs().partial_cmp(&(b.0 - f).abs()).unwrap())
                    .copied()
                    .unwrap();
                let err = (best.0 / f - 1.0).abs();
                eprintln!("{p:?}: peak {:.2} Hz for {f} ({:.2} %), G {:.4}", best.0, 100.0 * err, best.1);
                assert!(err < 0.02);
            }
        }
    }

    #[test]
    fn admittance_level_1_to_4_khz() {
        for (p, b, _, _) in bodies() {
            for s in [0, 2, 5] {
                let (mut sum, mut sumg, mut n) = (0.0, 0.0, 0.0);
                let mut hz: f64 = 1000.0;
                while hz <= 4000.0 {
                    let y = b.admittance(hz, s);
                    sum += y.0 * y.0 + y.1 * y.1;
                    sumg += y.0;
                    n += 1.0;
                    hz *= 1.0005;
                }
                let db = 10.0 * (sum / n).log10();
                let gdb = 20.0 * (sumg / n).log10();
                eprintln!("{p:?} string {}: |Y| rms 1-4 kHz {db:.1} dB, mean G {gdb:.1} dB", s + 1);
                assert!(db > -50.0 && db < -40.0);
            }
            // and the dip at 400-500 Hz: the mean conductance (the power the
            // strings can lose there) under the 1-4 kHz level; |Y| itself
            // there also carries the low modes' mass line, printed too
            let avg = |lo: f64, hi: f64| {
                let (mut g, mut y2, mut n) = (0.0, 0.0, 0.0);
                for s in 0..STRINGS {
                    let mut hz = lo;
                    while hz <= hi {
                        let y = b.admittance(hz, s);
                        g += y.0;
                        y2 += y.0 * y.0 + y.1 * y.1;
                        n += 1.0;
                        hz *= 1.001;
                    }
                }
                (20.0 * (g / n).log10(), 10.0 * (y2 / n).log10())
            };
            let (dip, flat) = (avg(400.0, 500.0), avg(1000.0, 4000.0));
            eprintln!(
                "{p:?}, all strings: mean G 400-500 Hz {:.1} dB vs 1-4 kHz {:.1} dB (|Y| rms {:.1} vs {:.1})",
                dip.0, flat.0, dip.1, flat.1
            );
            assert!(dip.0 < flat.0 - 2.0);
        }
    }

    #[test]
    fn a0_rings_down_with_its_q() {
        for (p, mut b, target, qs) in bodies() {
            let f = b.modes()[0].hz;
            let w = 2.0 * PI * f;
            let n_drive = (2.0 * SR) as usize;
            let mut forces = [(0.0, 0.0); STRINGS];
            for n in 0..n_drive {
                forces[2].0 = (w * n as f64 / SR).sin();
                b.step(&forces);
            }
            forces[2].0 = 0.0;
            // complex amplitude over whole periods at 40 ms and 160 ms
            let period = (SR / f).round() as usize;
            let mut xs = Vec::new();
            for _ in 0..(0.3 * SR) as usize {
                b.step(&forces);
                xs.push(b.bridge(2).0);
            }
            let amp = |t0: f64| {
                let n0 = (t0 * SR) as usize;
                let len = period * 3;
                let (mut c, mut s) = (0.0, 0.0);
                for k in n0..n0 + len {
                    let ph = w * k as f64 / SR;
                    c += xs[k] * ph.cos();
                    s += xs[k] * ph.sin();
                }
                (c * c + s * s).sqrt()
            };
            let (t1, t2) = (0.04, 0.16);
            let sigma = (amp(t1) / amp(t2)).ln() / (t2 - t1);
            let q = w / (2.0 * sigma);
            eprintln!("{p:?}: A0 {:.1} Hz (pub {}) ring-down Q {q:.1} (spec {})", f, target[0], qs[0]);
            assert!((q / qs[0] - 1.0).abs() < 0.1);
        }
    }

    #[test]
    fn radiation_rolls_off_below_a0() {
        for (p, b, target, _) in bodies() {
            let mut peak: f64 = 0.0;
            let mut hz = 0.8 * target[0];
            while hz < 1.2 * target[0] {
                peak = peak.max(mag(b.pressure_response(hz)));
                hz += 0.1;
            }
            let p50 = mag(b.pressure_response(50.0));
            let p25 = mag(b.pressure_response(25.0));
            let lvl = |lo: f64, hi: f64| {
                let (mut sum, mut n) = (0.0, 0.0);
                let mut hz = lo;
                while hz <= hi {
                    sum += mag(b.pressure_response(hz)).powi(2);
                    n += 1.0;
                    hz *= 1.001;
                }
                10.0 * (sum / n).log10()
            };
            eprintln!(
                "{p:?}: p/F A0 peak {:.1} dB, 50 Hz {:.1} dB, 25 Hz {:.1} dB, slope {:.1} dB/oct; 0.4-1k {:.1}, 1-4k {:.1}, 6-10k {:.1} dB re 1 Pa/N",
                20.0 * peak.log10(),
                20.0 * p50.log10(),
                20.0 * p25.log10(),
                20.0 * (p50 / p25).log10(),
                lvl(400.0, 1000.0),
                lvl(1000.0, 4000.0),
                lvl(6000.0, 10000.0)
            );
            assert!(p50 < peak / 30.0);
            // close to the fourth-order (24 dB/octave) bass reflex slope
            assert!(p50 / p25 > 10.0);
        }
    }

    #[test]
    fn stable_under_random_forcing() {
        for (p, mut b, _, _) in bodies() {
            let mut r = Rng::new(7);
            let mut peak: f64 = 0.0;
            let mut forces = [(0.0, 0.0); STRINGS];
            for _ in 0..(10.0 * SR) as usize {
                for s in 0..STRINGS {
                    forces[s] = (r.bipolar() as f64, r.bipolar() as f64);
                }
                b.step(&forces);
                for s in 0..STRINGS {
                    let (z, y) = b.bridge(s);
                    let (az, ay) = b.accel(s);
                    assert!(z.is_finite() && y.is_finite() && az.is_finite() && ay.is_finite());
                    peak = peak.max(z.abs()).max(y.abs());
                }
                let (p0, p1) = b.out();
                assert!(p0.is_finite() && p1.is_finite());
            }
            eprintln!("{p:?}: 10 s of +-1 N noise, peak bridge displacement {peak:.3e} m");
            assert!(peak < 1e-3);
        }
    }

    #[test]
    fn stepping_matches_admittance() {
        for (p, _, _, _) in bodies() {
            for hz in [150.0, 300.0, 1500.0] {
                let mut b = GuitarBody::new(p, SR);
                let w = 2.0 * PI * hz;
                let mut forces = [(0.0, 0.0); STRINGS];
                // one whole second: a whole number of periods
                let total = (3.0 * SR) as usize;
                let start = (2.0 * SR) as usize;
                let (mut c, mut s) = (0.0, 0.0);
                let mut cnt = 0;
                for n in 0..total {
                    forces[1].0 = (w * n as f64 / SR).cos();
                    b.step(&forces);
                    // bridge reads n+1
                    if n >= start {
                        let t = (n + 1) as f64 / SR;
                        let x = b.bridge(1).0;
                        c += x * (w * t).cos();
                        s += x * (w * t).sin();
                        cnt += 1;
                    }
                }
                // x(t) = Re(X e^{iwt}): c = N Re X / 2, s = -N Im X / 2
                let xr = 2.0 * c / cnt as f64;
                let xi = -2.0 * s / cnt as f64;
                // Y = i w X
                let ysim = (-w * xi, w * xr);
                let y = b.admittance(hz, 1);
                let ratio = mag(ysim) / mag(y);
                let dphase = (ysim.1.atan2(ysim.0) - y.1.atan2(y.0)).to_degrees();
                let dphase = (dphase + 540.0) % 360.0 - 180.0;
                // the hold delays the force by half a sample
                let hold = -(w / (2.0 * SR)).to_degrees();
                eprintln!(
                    "{p:?} {hz} Hz: |Y| sim/analytic {ratio:.4}, phase diff {dphase:.2} deg (hold {hold:.2})"
                );
                assert!((ratio - 1.0).abs() < 0.02);
                assert!((dphase - hold).abs() < 1.0);
            }
        }
    }
}
